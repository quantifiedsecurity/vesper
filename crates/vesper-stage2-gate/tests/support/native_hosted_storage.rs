//! Check the independently built objects for the hosted sequence ABI.

use super::native_corpus::TARGETS;
use super::support::{Compiler, Ctx, read_stage2_sidecar_notes, remove_stage2_sidecars, repo};
use object::{Architecture, BinaryFormat, Object, ObjectKind, ObjectSymbol};
use std::path::{Path, PathBuf};
use std::process::Command;

const RUNTIME_ROOT: &str = "VESPER_NATIVE_STORAGE_ROOT";
const RUNTIME_OBJECT: &str = "vesper_seq_runtime.o";
const WORKER_FIXTURE: &str = "tests/fixtures/scoped_workers/parallel_sum.ves";
const WORKER_RESULT: u64 = 7_998_000;
const TEXT_FIXTURE: &str = "tests/fixtures/strings/text.ves";
const TEXT_RESULT: u64 = 2_897_490_260_376_405_825;
const FIXTURE_PACKAGE: &str = "hosted-fixture";
const FIXTURE_ENTRY: &str = "hosted_fixture_result";
const FIXTURE_OBJECT: &str = "hosted-fixture.o";
const FIXTURE_MAIN: &str = "main";
const EXPECTED_RESULT_LABEL: &str = "EXPECTED_RESULT";
const LIBC_IMPORTS: &[&str] = &["exit", "free", "malloc", "memcpy", "realloc", "write"];
const ABI_EXPORTS: &[&str] = &[
    "vesper_seq_empty",
    "vesper_seq_fault",
    "vesper_seq_free",
    "vesper_seq_grow",
    "vesper_seq_live",
    "vesper_seq_make",
    "vesper_seq_new",
    "vesper_str_push_char",
    "vesper_str_push_str",
    "vesper_str_release",
];

fn undecorated(format: BinaryFormat, name: &str) -> &str {
    if format == BinaryFormat::MachO {
        name.strip_prefix('_').unwrap_or(name)
    } else {
        name
    }
}

pub(super) fn runtime_object(target: &str) -> Option<PathBuf> {
    let root = PathBuf::from(std::env::var_os(RUNTIME_ROOT)?);
    Some(root.join(target).join(RUNTIME_OBJECT))
}

pub(super) fn check_hosted_storage(dir: &Path) {
    let root = PathBuf::from(std::env::var_os(RUNTIME_ROOT).expect(RUNTIME_ROOT));
    for &(target, arch, format) in TARGETS {
        let path = root.join(target).join(RUNTIME_OBJECT);
        let bytes =
            std::fs::read(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
        let file = object::File::parse(bytes.as_slice()).unwrap();
        assert_eq!(file.kind(), ObjectKind::Relocatable, "{target}");
        assert_eq!(file.architecture(), arch, "{target}");
        assert_eq!(file.format(), format, "{target}");
        for required in ABI_EXPORTS {
            assert!(
                file.symbols().any(|symbol| {
                    symbol.is_global()
                        && symbol.is_definition()
                        && symbol
                            .name()
                            .is_ok_and(|name| undecorated(format, name) == *required)
                }),
                "{target} does not export {required}"
            );
        }
        for symbol in file.symbols().filter(|symbol| symbol.is_undefined()) {
            let name = undecorated(format, symbol.name().unwrap());
            assert!(LIBC_IMPORTS.contains(&name), "{target} imports {name}");
        }
        if format == BinaryFormat::Elf && arch == Architecture::X86_64 {
            run_linked_probe(dir, "hosted-sequence", DRIVER, &[&path]);
        }
    }
}

pub(super) fn check_hosted_fixtures(native: &Compiler, dir: &Path) {
    let &(target, _, _) = TARGETS
        .iter()
        .find(|&&(_, arch, format)| arch == Architecture::X86_64 && format == BinaryFormat::Elf)
        .unwrap();
    if let Some(runtime) = runtime_object(target) {
        check_hosted_result(native, dir, target, &runtime, WORKER_FIXTURE, WORKER_RESULT);
        check_hosted_result(native, dir, target, &runtime, TEXT_FIXTURE, TEXT_RESULT);
    }
}

fn check_hosted_result(
    native: &Compiler,
    dir: &Path,
    target: &'static str,
    runtime: &Path,
    fixture: &str,
    expected: u64,
) {
    let package = dir.join(FIXTURE_PACKAGE);
    let source_path = package.join("src/lib.ves");
    std::fs::create_dir_all(source_path.parent().unwrap()).unwrap();
    let source = std::fs::read_to_string(repo().join(fixture)).unwrap();
    let entry = "fn main()";
    assert!(source.contains(entry), "{fixture} has no entry declaration");
    std::fs::write(
        package.join("Loom.toml"),
        "[package]\nname = \"@vesper-test/hosted-fixture\"\nversion = \"0.1.0\"\nedition = \"2026\"\n",
    ).unwrap();

    let program = dir.join(FIXTURE_OBJECT);
    let compile = |entry| {
        remove_stage2_sidecars(&program);
        let status = native
            .prepared
            .run(&Ctx {
                args: vec![
                    "stage2-native",
                    FIXTURE_PACKAGE,
                    FIXTURE_OBJECT,
                    entry,
                    "--target",
                    target,
                ],
                dirs: vec![(dir.into(), ".".into())],
                fuel: Some(u64::MAX),
                diag_base: Some(program.clone()),
                ..Ctx::default()
            })
            .unwrap();
        assert_eq!(
            status,
            0,
            "{fixture}: {}",
            read_stage2_sidecar_notes(&program)
        );
    };
    std::fs::write(&source_path, &source).unwrap();
    compile(FIXTURE_MAIN);
    let executable = link_probe(dir, "hosted-original", &[&program, runtime]);
    assert_eq!(
        Command::new(executable).status().unwrap().code(),
        Some(i32::from(expected as u8)),
        "{fixture}"
    );

    std::fs::write(
        source_path,
        source.replacen(entry, &format!("pub fn {FIXTURE_ENTRY}()"), 1),
    )
    .unwrap();
    compile(FIXTURE_ENTRY);
    run_linked_probe(
        dir,
        "hosted-allocation",
        &FIXTURE_DRIVER.replace(EXPECTED_RESULT_LABEL, &expected.to_string()),
        &[&program, runtime],
    );
}

fn run_linked_probe(dir: &Path, name: &str, driver: &str, objects: &[&Path]) {
    let source = dir.join(format!("{name}.c"));
    std::fs::write(&source, driver).unwrap();
    let mut inputs = vec![source.as_path()];
    inputs.extend_from_slice(objects);
    let executable = link_probe(dir, name, &inputs);
    assert!(Command::new(executable).status().unwrap().success());
}

fn link_probe(dir: &Path, name: &str, inputs: &[&Path]) -> PathBuf {
    let executable = dir.join(name);
    let link = Command::new("cc")
        .arg("-std=c11")
        .args(inputs)
        .arg("-o")
        .arg(&executable)
        .output()
        .unwrap();
    assert!(
        link.status.success(),
        "{}",
        String::from_utf8_lossy(&link.stderr)
    );
    executable
}

const FIXTURE_DRIVER: &str = r#"
#include <assert.h>
#include <stdatomic.h>
#include <stdint.h>

extern uint64_t hosted_fixture_result(void);
extern _Atomic uint64_t vesper_seq_live;

int main(void) {
    const int repetitions = 100;
    for (int i = 0; i < repetitions; ++i) {
        assert(hosted_fixture_result() == UINT64_C(EXPECTED_RESULT));
        assert(vesper_seq_live == 0);
    }
    return 0;
}
"#;

const DRIVER: &str = r#"
#include <assert.h>
#include <stdatomic.h>
#include <stdint.h>
#include <string.h>

struct Header { uint64_t len, cap; void *data; };
extern _Atomic uint64_t vesper_seq_live;
extern uint64_t vesper_seq_make(uint64_t cap, uint64_t stride);
extern uint64_t vesper_seq_grow(uint64_t handle, uint64_t stride, uint64_t needed);
extern uint64_t vesper_seq_free(uint64_t handle);
extern uint64_t vesper_str_push_char(uint64_t owner, uint64_t scalar);
extern uint64_t vesper_str_release(uint64_t owner);

int main(void) {
    const uint64_t stride = sizeof(uint64_t);
    uint64_t handle = vesper_seq_make(1, stride);
    struct Header *sequence = (struct Header *)(uintptr_t)handle;
    assert(sequence->len == 0 && sequence->cap >= 1);
    ((uint64_t *)sequence->data)[0] = 42;
    sequence->len = 1;
    const uint64_t needed = sequence->cap + 1;
    assert(vesper_seq_grow(handle, stride, needed) == handle);
    assert(sequence->len == 1 && sequence->cap >= needed);
    assert(((uint64_t *)sequence->data)[0] == 42);
    assert(vesper_seq_free(handle) == 0 && vesper_seq_live == 0);

    struct Header text = {0};
    uint64_t owner = (uint64_t)(uintptr_t)&text;
    assert(vesper_str_push_char(owner, 0x20ac) == 1);
    static const unsigned char euro[] = {0xe2, 0x82, 0xac};
    assert(text.len == sizeof(euro) && memcmp(text.data, euro, sizeof(euro)) == 0);
    assert(vesper_str_release(owner) == 0 && vesper_seq_live == 0);
    return 0;
}
"#;
