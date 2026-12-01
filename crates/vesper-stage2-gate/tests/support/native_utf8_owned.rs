//! Native ownership and boundary checks for the existing UTF-8 fixture.
use super::support::{Compiler, Ctx, read_stage2_sidecar_notes, remove_stage2_sidecars, repo};
use std::path::Path;
use std::process::Command;

const PACKAGE: &str = "native-utf8";
const PROGRAM_OBJECT: &str = "utf8-fixture.o";
const VALIDATOR_OBJECT: &str = "utf8-validate.o";
const DECLINED_OBJECT: &str = "utf8-declined.o";
const ALLOCATION_FAILURE: i32 = 71;

const ESCAPE: &str = r#"
pub fn escape(in bytes: Slice[u8]) -> Option[String] {
    String::from_utf8(in bytes)
}
"#;

const SHADOW: &str = r#"
impl String {
    fn utf8_width(in _bytes: Slice[u8], _at: u64) -> u64 { 1 }
}
pub fn validate(in bytes: Slice[u8]) -> u64 {
    match String::from_utf8(in bytes) {
        Option::Some(s) => s.len(),
        Option::None => 9,
    }
}
"#;

const NESTED_OWNER: &str = r#"
affine enum Wrapped {
    Empty,
    Owned(String),
}

pub fn discard_named(sink _owner: Wrapped) -> u64 { 23 }
"#;

const CHECK: &str = r#"
#define _GNU_SOURCE
#include <stdbool.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <unistd.h>

struct Sequence { uint64_t len, cap; const uint8_t *data; };
struct Slice { const struct Sequence *base; uint64_t start, len; };
uint64_t utf8_fixture(void);
uint64_t validate(const struct Slice *input);
void *__real_calloc(size_t count, size_t size);
void __real_free(void *pointer);

enum { RUNS = 200, VALID_FIXTURE_INPUTS = 9, GUARD_PAGES = 2, PREFIX = 1 };
static const uint64_t fixture_result = UINT64_C(11033801829638017038);
static bool fail_allocation;
static void *live;
static size_t allocations, releases;

void *__wrap_calloc(size_t count, size_t size) {
    if (fail_allocation) return NULL;
    if (live) abort();
    live = __real_calloc(count, size);
    if (live) ++allocations;
    return live;
}

void __wrap_free(void *pointer) {
    if (!pointer) return;
    if (pointer != live) abort();
    live = NULL;
    ++releases;
    __real_free(pointer);
}

static int guarded_case(uint8_t *guard, const uint8_t *bytes, size_t len, uint64_t want) {
    uint8_t *data = guard - len - PREFIX;
    data[0] = 0xff;
    memcpy(data + PREFIX, bytes, len);
    struct Sequence sequence = { len + PREFIX, 0, data };
    struct Slice slice = { &sequence, PREFIX, len };
    size_t before = allocations;
    if (validate(&slice) != want || live || allocations != releases) return EXIT_FAILURE;
    if (want == 0 && allocations != before) return EXIT_FAILURE;
    return EXIT_SUCCESS;
}

int main(int argc, char **argv) {
    (void)argv;
    fail_allocation = argc > 1;
    for (size_t i = 0; i < RUNS; ++i)
        if (utf8_fixture() != fixture_result || live || allocations != releases)
            return EXIT_FAILURE;
    if (allocations < RUNS * (VALID_FIXTURE_INPUTS - 1) ||
        allocations > RUNS * VALID_FIXTURE_INPUTS)
        return EXIT_FAILURE;

    size_t page = (size_t)sysconf(_SC_PAGESIZE);
    uint8_t *memory = mmap(NULL, GUARD_PAGES * page, PROT_READ | PROT_WRITE,
                           MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
    if (memory == MAP_FAILED) return EXIT_FAILURE;
    uint8_t *guard = memory + page;
    if (mprotect(guard, page, PROT_NONE) != 0) return EXIT_FAILURE;
    const struct {
        uint8_t bytes[4];
        size_t len;
        uint64_t result;
    } cases[] = {
        { { 0 }, 0, 7 },
        { { 0x41 }, 1, 283 },
        { { 0xc3, 0xa9 }, 2, 452 },
        { { 0xf4, 0x8f, 0xbf, 0xbf }, 4, 1114332 },
        { { 0xc0, 0x80 }, 2, 0 },
        { { 0xed, 0xa0, 0x80 }, 3, 0 },
        { { 0xe2, 0x82 }, 2, 0 },
        { { 0xf4, 0x90, 0x80, 0x80 }, 4, 0 },
        { { 0x80 }, 1, 0 },
    };
    for (size_t i = 0; i < sizeof(cases) / sizeof(cases[0]); ++i)
        if (guarded_case(guard, cases[i].bytes, cases[i].len, cases[i].result))
            return EXIT_FAILURE;
    return munmap(memory, GUARD_PAGES * page) == 0 ? EXIT_SUCCESS : EXIT_FAILURE;
}
"#;

pub(super) fn check_native_utf8(native: &Compiler, dir: &Path) {
    let package = dir.join(PACKAGE);
    let source = package.join("src/lib.ves");
    std::fs::create_dir_all(source.parent().unwrap()).unwrap();
    std::fs::write(
        package.join("Loom.toml"),
        "[package]\nname = \"@vesper-test/native-utf8\"\nversion = \"0.1.0\"\nedition = \"2026\"\n",
    )
    .unwrap();
    let fixture = std::fs::read_to_string(repo().join("tests/fixtures/strings/utf8.ves")).unwrap();
    std::fs::write(
        &source,
        fixture.replacen("fn main()", "pub fn utf8_fixture()", 1),
    )
    .unwrap();
    let compile = |entry, guest_object| {
        let object = dir.join(guest_object);
        remove_stage2_sidecars(&object);
        let status = native
            .prepared
            .run(&Ctx {
                args: vec!["stage2-native", PACKAGE, guest_object, entry],
                dirs: vec![(dir.into(), ".".into())],
                fuel: Some(u64::MAX),
                diag_base: Some(object.clone()),
                ..Ctx::default()
            })
            .unwrap();
        (status, object)
    };
    let (status, program) = compile("utf8_fixture", PROGRAM_OBJECT);
    assert_eq!(status, 0, "{}", read_stage2_sidecar_notes(&program));
    let (status, validator) = compile("validate", VALIDATOR_OBJECT);
    assert_eq!(status, 0, "{}", read_stage2_sidecar_notes(&validator));
    let harness = dir.join("check-native-utf8.c");
    let executable = dir.join("check-native-utf8");
    std::fs::write(&harness, CHECK).unwrap();
    let link = Command::new("cc")
        .args(["-Wl,--wrap=calloc", "-Wl,--wrap=free"])
        .arg(&harness)
        .arg(program)
        .arg(validator)
        .arg("-o")
        .arg(&executable)
        .output()
        .unwrap();
    assert!(
        link.status.success(),
        "{}",
        String::from_utf8_lossy(&link.stderr)
    );
    assert!(Command::new(&executable).status().unwrap().success());
    assert_eq!(
        Command::new(executable).arg("oom").status().unwrap().code(),
        Some(ALLOCATION_FAILURE)
    );

    for (entry, fixture) in [
        ("escape", ESCAPE),
        ("validate", SHADOW),
        ("discard_named", NESTED_OWNER),
    ] {
        std::fs::write(&source, fixture).unwrap();
        let (status, object) = compile(entry, DECLINED_OBJECT);
        assert_ne!(status, 0, "{entry} unexpectedly succeeded");
        assert!(!object.exists(), "{entry} unexpectedly emitted");
        assert!(read_stage2_sidecar_notes(&object).contains("unsupported x86-64 ELF entry"));
    }
}
