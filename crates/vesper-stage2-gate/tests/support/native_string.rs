//! The native String result uses an explicit pointer to three caller-owned words.
use super::native_hosted_storage::runtime_object;
use super::support::{Compiler, Ctx, remove_stage2_sidecars, repo};
use object::{BinaryFormat, Object, ObjectSection, ObjectSymbol, RelocationTarget, SectionKind};
use std::path::Path;
use std::process::Command;

const HOSTILE: &str = "tests/fixtures/format_proof/hostile.ves";
const HOSTILE_BYTES: &[u8] = "\"; axiom injected : False\n\\ 😀".as_bytes();
const HOST: &str = "x86_64-unknown-linux-gnu";
const LITERAL_OBJECT: &str = "literal.o";
const HOST_LITERAL_OBJECT: &str = "literal-host.o";
const EMPTY_OBJECT: &str = "empty.o";
const VIEW_LITERAL_OBJECT: &str = "literal-views.o";
const VIEW_LITERAL_ENTRY: &str = "inspect_literal_views";
const VIEW_LITERAL_BYTES: &[u8] = "é😀z\n".as_bytes();
const VIEW_LITERAL_SYMBOL: &str = "$vesper.literal.";
const VIEW_BYTES_OBJECT: &str = "view-bytes.o";
const VIEW_BYTES_ENTRY: &str = "inspect_byte_views";
const MUTATE_OBJECT: &str = "string-mutate.o";
const NO_CAPACITY_OBJECT: &str = "string-no-capacity.o";
const HANDLED_OBJECT: &str = "string-handled.o";
const CONCAT_OBJECT: &str = "string-concat.o";
const OWNED_RETURN_OBJECT: &str = "string-return.o";
const MUTABLE_ENTRIES: &[(&str, &str)] = &[
    ("mutate", MUTATE_OBJECT),
    ("no_capacity", NO_CAPACITY_OBJECT),
    ("handled", HANDLED_OBJECT),
    ("nested_concat", CONCAT_OBJECT),
    ("owned_join", OWNED_RETURN_OBJECT),
];
const RANGE_OBJECT: &str = "view-range.o";
const RANGE_ENTRY: &str = "hosted_subrange";
const RANGE_FAULT: &str = "vesper_seq_fault";
const RANGE_FAILURE_STATUS: i32 = 71;
const OWNED_CHAR_OBJECT: &str = "owned-char.o";
const OWNED_CHAR_ENTRY: &str = "caught_owner";
const SHADOW_OBJECT: &str = "shadow-char-count.o";
const SHADOW_ENTRY: &str = "shadow";
const BOUNDS_DIAGNOSTIC: &str = "vesper: native ChunkSeq fault: slice interval out of bounds\n";
const BOUNDARY_DIAGNOSTIC: &str =
    "vesper: native String fault: interval is not on char boundaries\n";
const TARGETS: &[&str] = &[
    HOST,
    "aarch64-unknown-linux-gnu",
    "x86_64-apple-darwin",
    "aarch64-apple-darwin",
    "x86_64-pc-windows-msvc",
];

pub(super) fn check_native_strings(native: &Compiler, dir: &Path) {
    let dir = dir.join("native-string-result");
    let package = dir.join("source");
    let source = package.join("src/lib.ves");
    std::fs::create_dir_all(source.parent().unwrap()).unwrap();
    std::fs::write(
        package.join("Loom.toml"),
        "[package]\nname = \"@vesper-test/native-string\"\nversion = \"0.1.0\"\nedition = \"2026\"\n",
    )
    .unwrap();
    std::fs::copy(repo().join(HOSTILE), &source).unwrap();

    for &target in TARGETS {
        emit(native, &dir, "main", target, LITERAL_OBJECT);
        let artifact = dir.join(LITERAL_OBJECT);
        let bytes = std::fs::read(&artifact).unwrap();
        let file = object::File::parse(bytes.as_slice()).unwrap();
        let (data, text, symbol) = match file.format() {
            BinaryFormat::Elf => (".rodata", ".text", "main$bytes"),
            BinaryFormat::MachO => ("__const", "__text", "_main$bytes"),
            BinaryFormat::Coff => (".rdata", ".text", "main$bytes"),
            other => panic!("{target} emitted {other:?}"),
        };
        let data = file.section_by_name(data).unwrap();
        assert_eq!(data.kind(), SectionKind::ReadOnlyData, "{target}");
        assert_eq!(data.data().unwrap(), HOSTILE_BYTES, "{target}");
        let symbol = file.symbol_by_name(symbol).unwrap();
        assert!(symbol.is_local(), "{target}");
        assert_eq!(symbol.section_index(), Some(data.index()), "{target}");
        let text = file.section_by_name(text).unwrap();
        assert!(
            text.relocations().any(|(_, relocation)| {
                relocation.target() == RelocationTarget::Symbol(symbol.index())
            }),
            "{target}"
        );
        if target == HOST {
            std::fs::rename(artifact, dir.join(HOST_LITERAL_OBJECT)).unwrap();
        }
    }

    std::fs::write(&source, "pub fn empty_literal() -> String { \"\" }\n").unwrap();
    emit(native, &dir, "empty_literal", HOST, EMPTY_OBJECT);
    let empty = std::fs::read(dir.join(EMPTY_OBJECT)).unwrap();
    let empty = object::File::parse(empty.as_slice()).unwrap();
    assert!(empty.section_by_name(".rodata").is_none());
    check_live_string(&dir);
    check_literal_views(native, &dir, &source);
    check_byte_views(native, &dir, &source);
    check_text_ranges(native, &dir, &source);
    check_mutable_strings(native, &dir, &source);
    check_owned_char_exit(native, &dir, &source);
    check_wrapper_provenance(native, &dir, &source);
    if let Some(runtime) = runtime_object(HOST) {
        check_owner_cleanup(native, &dir, &source, &runtime);
    }
}

fn check_mutable_strings(native: &Compiler, dir: &Path, source: &Path) {
    let Some(runtime) = runtime_object(HOST) else {
        return;
    };
    std::fs::write(
        source,
        r#"
pub fn mutate() -> u64 {
    let mut s = "é";
    s.reserve(24);
    s.push_str("😀");
    let invalid = s.push_char(55296u32);
    let valid = s.push_char(1114111u32);
    let n = s.len();
    s.clear();
    s.push_str("世界");
    let p: u64 = match s.try_byte_at(0) {
        Option::Some(b) => widen_u64(b),
        Option::None => 0,
    };
    wrapping_add(wrapping_mul(n, 257), wrapping_add(s.len(), wrapping_add(p,
        if valid && !invalid { 1 } else { 0 })))
}

pub fn no_capacity() -> u64 {
    let mut s = "";
    s.clear();
    s.reserve(0);
    s.len()
}

fn checked(index: u64) -> u64 eff [Fail[RuntimeError]] {
    let mut s = "é";
    s.push_str("😀");
    widen_u64(s.byte_at(index))
}

pub fn handled(index: u64) -> u64 {
    handle Fail[RuntimeError] in {
        checked(index)
    } with {
        return x => x,
        raise(e, k) => 999,
    }
}

pub fn nested_concat() -> u64 {
    let text = "é".concat("😀".concat("x"));
    let copy = text.concat("");
    wrapping_add(wrapping_mul(text.len(), 100), copy.char_count())
}

pub fn owned_join(in left: Str, in right: Str) -> String { left.concat(right) }
"#,
    )
    .unwrap();
    for &target in TARGETS {
        for &(entry, object) in MUTABLE_ENTRIES {
            emit(native, dir, entry, target, object);
        }
        if target == HOST {
            check_live_mutations(dir, &runtime);
        }
    }
}

fn check_live_mutations(dir: &Path, runtime: &Path) {
    const DRIVER: &str = "mutable-strings.c";
    const EXECUTABLE: &str = "mutable-strings";
    std::fs::write(
        dir.join(DRIVER),
        r#"
#include <assert.h>
#include <stdatomic.h>
#include <stdint.h>
#include <string.h>

struct StringHeader { uint64_t len, cap; const uint8_t *data; };
extern uint64_t mutate(void);
extern uint64_t no_capacity(void);
extern uint64_t handled(uint64_t index);
extern uint64_t nested_concat(void);
extern uint64_t owned_join(struct StringHeader *, const struct StringHeader *, const struct StringHeader *);
extern uint64_t vesper_str_release(uint64_t owner);
extern _Atomic uint64_t vesper_seq_live;

int main(void) {
    const unsigned repetitions = 256;
    const uint64_t expected_mutation = 2805;
    const uint64_t first_byte = 195;
    const uint64_t text_end = 6;
    const uint64_t out_of_bounds_handler = 999;
    const uint64_t expected_concat = 703;
    static const uint8_t left_bytes[] = "\xc3\xa9";
    static const uint8_t right_bytes[] = "\xf0\x9f\x98\x80";
    const struct StringHeader left = {sizeof(left_bytes) - 1, 0, left_bytes};
    const struct StringHeader right = {sizeof(right_bytes) - 1, 0, right_bytes};
    for (unsigned i = 0; i < repetitions; ++i) {
        assert(mutate() == expected_mutation && vesper_seq_live == 0);
        assert(no_capacity() == 0 && vesper_seq_live == 0);
        assert(handled(0) == first_byte && vesper_seq_live == 0);
        assert(handled(text_end) == out_of_bounds_handler && vesper_seq_live == 0);
        assert(handled(UINT64_MAX) == out_of_bounds_handler && vesper_seq_live == 0);
        assert(nested_concat() == expected_concat && vesper_seq_live == 0);
        struct StringHeader joined = {0};
        assert(owned_join(&joined, &left, &right) == 0);
        assert(joined.len == left.len + right.len && joined.cap >= joined.len);
        assert(memcmp(joined.data, left.data, left.len) == 0);
        assert(memcmp(joined.data + left.len, right.data, right.len) == 0);
        assert(vesper_seq_live == 1);
        assert(vesper_str_release((uintptr_t)&joined) == 0 && vesper_seq_live == 0);
    }
}
"#,
    )
    .unwrap();
    let link = Command::new("cc")
        .args([
            "-std=c11",
            DRIVER,
            MUTATE_OBJECT,
            NO_CAPACITY_OBJECT,
            HANDLED_OBJECT,
            CONCAT_OBJECT,
            OWNED_RETURN_OBJECT,
        ])
        .arg(runtime)
        .args(["-o", EXECUTABLE])
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(
        link.status.success(),
        "{}",
        String::from_utf8_lossy(&link.stderr)
    );
    assert!(
        Command::new(dir.join(EXECUTABLE))
            .status()
            .unwrap()
            .success()
    );
}

fn check_byte_views(native: &Compiler, dir: &Path, source: &Path) {
    std::fs::write(
        source,
        r#"
fn slice_probe(in bytes: Slice[u8]) -> u64 {
    let prefix: u64 = match bytes.try_get(0u64) {
        Option::Some(byte) => widen_u64(byte),
        Option::None => 0,
    };
    wrapping_add(wrapping_mul(bytes.len(), 257), prefix)
}

fn from_str(in value: Str) -> u64 {
    slice_probe(in value.as_bytes())
}

pub fn inspect_byte_views() -> u64 {
    let empty = slice_probe(in "".as_bytes());
    let literal = slice_probe(in "é😀".as_bytes());
    wrapping_add(empty, wrapping_add(literal, from_str("z\n")))
}
"#,
    )
    .unwrap();
    for &target in TARGETS {
        emit(native, dir, VIEW_BYTES_ENTRY, target, VIEW_BYTES_OBJECT);
        let bytes = std::fs::read(dir.join(VIEW_BYTES_OBJECT)).unwrap();
        let file = object::File::parse(bytes.as_slice()).unwrap();
        let data = match file.format() {
            BinaryFormat::Elf => ".rodata",
            BinaryFormat::MachO => "__const",
            BinaryFormat::Coff => ".rdata",
            other => panic!("{target} emitted {other:?}"),
        };
        let data = file.section_by_name(data).unwrap();
        assert_eq!(data.kind(), SectionKind::ReadOnlyData, "{target}");
        assert_eq!(data.data().unwrap(), VIEW_LITERAL_BYTES, "{target}");
        if target == HOST {
            std::fs::write(
                dir.join("view-bytes.c"),
                "#include <stdint.h>\n\
                 extern uint64_t inspect_byte_views(void);\n\
                 int main(void) { return inspect_byte_views() != UINT64_C(2373); }\n",
            )
            .unwrap();
            cc(
                dir,
                &["view-bytes.c", VIEW_BYTES_OBJECT, "-o", "view-bytes"],
            );
            assert!(
                Command::new(dir.join("view-bytes"))
                    .status()
                    .unwrap()
                    .success()
            );
        }
    }
}

fn check_literal_views(native: &Compiler, dir: &Path, source: &Path) {
    std::fs::write(
        source,
        r#"
fn read_prefix(in value: Str) -> u64 {
    let prefix: u64 = match value.try_byte_at(0u64) {
        Option::Some(byte) => widen_u64(byte),
        Option::None => 0,
    };
    wrapping_add(wrapping_mul(value.len(), 257), prefix)
}

pub fn inspect_literal_views() -> u64 {
    let empty = read_prefix("");
    let twice = wrapping_add(read_prefix("é😀"), read_prefix("é😀"));
    wrapping_add(empty, wrapping_add(twice, read_prefix("z\n")))
}
"#,
    )
    .unwrap();

    for &target in TARGETS {
        emit(native, dir, VIEW_LITERAL_ENTRY, target, VIEW_LITERAL_OBJECT);
        let bytes = std::fs::read(dir.join(VIEW_LITERAL_OBJECT)).unwrap();
        let file = object::File::parse(bytes.as_slice()).unwrap();
        let (data, code) = match file.format() {
            BinaryFormat::Elf => (".rodata", ".text"),
            BinaryFormat::MachO => ("__const", "__text"),
            BinaryFormat::Coff => (".rdata", ".text"),
            other => panic!("{target} emitted {other:?}"),
        };
        let data = file.section_by_name(data).unwrap();
        assert_eq!(data.kind(), SectionKind::ReadOnlyData, "{target}");
        assert_eq!(data.data().unwrap(), VIEW_LITERAL_BYTES, "{target}");
        let refs = file.section_by_name(code).unwrap();
        let mut payloads = 0;
        for symbol in file.symbols() {
            let Ok(name) = symbol.name() else { continue };
            if !name
                .strip_prefix('_')
                .unwrap_or(name)
                .starts_with(VIEW_LITERAL_SYMBOL)
            {
                continue;
            }
            assert!(symbol.is_local(), "{target} {name}");
            assert_eq!(
                symbol.section_index(),
                Some(data.index()),
                "{target} {name}"
            );
            assert!(
                refs.relocations().any(|(_, relocation)| {
                    relocation.target() == RelocationTarget::Symbol(symbol.index())
                }),
                "{target} {name}"
            );
            payloads += 1;
        }
        assert_eq!(
            payloads, 2,
            "{target} should emit each nonempty payload once"
        );
        if target == HOST {
            std::fs::write(
                dir.join("literal-views.c"),
                "#include <stdint.h>\n\
                 extern uint64_t inspect_literal_views(void);\n\
                 int main(void) { return inspect_literal_views() != UINT64_C(4110); }\n",
            )
            .unwrap();
            cc(
                dir,
                &[
                    "literal-views.c",
                    VIEW_LITERAL_OBJECT,
                    "-o",
                    "literal-views",
                ],
            );
            assert!(
                Command::new(dir.join("literal-views"))
                    .status()
                    .unwrap()
                    .success()
            );
        }
    }
}

fn emit(
    native: &Compiler,
    dir: &Path,
    entry: &'static str,
    target: &'static str,
    object: &'static str,
) {
    let output = dir.join(object);
    remove_stage2_sidecars(&output);
    let status = native
        .prepared
        .run(&Ctx {
            args: vec!["stage2-native", "source", object, entry, "--target", target],
            dirs: vec![(dir.to_path_buf(), ".".into())],
            fuel: Some(u64::MAX),
            diag_base: Some(output),
            ..Ctx::default()
        })
        .unwrap_or_else(|error| panic!("emit {entry} for {target}: {error}"));
    assert_eq!(status, 0, "emit {entry} for {target}");
}

fn check_live_string(dir: &Path) {
    cc(
        dir,
        &[
            "-shared",
            HOST_LITERAL_OBJECT,
            EMPTY_OBJECT,
            "-o",
            "strings.so",
        ],
    );
    let expected = HOSTILE_BYTES
        .iter()
        .map(u8::to_string)
        .collect::<Vec<_>>()
        .join(", ");
    let source = r#"
#include <assert.h>
#include <dlfcn.h>
#include <stdint.h>
#include <string.h>
struct StringWords {
    uint64_t len;
    uint64_t cap;
    const unsigned char *data;
};
typedef uint64_t (*Entry)(struct StringWords *);
int main(void) {
    static const unsigned char expected[] = { PAYLOAD };
    void *library = dlopen("./strings.so", RTLD_NOW | RTLD_LOCAL);
    assert(library);
    Entry hostile = (Entry)dlsym(library, "main");
    Entry empty_literal = (Entry)dlsym(library, "empty_literal");
    assert(hostile && empty_literal);
    struct StringWords value = {0};
    assert(hostile(&value) == 0);
    assert(value.len == sizeof(expected) && value.cap == 0 && value.data);
    assert(memcmp(value.data, expected, value.len) == 0);
    assert(empty_literal(&value) == 0);
    assert(value.len == 0 && value.cap == 0 && !value.data);
    assert(dlclose(library) == 0);
}
"#;
    std::fs::write(
        dir.join("string-result.c"),
        source.replace("PAYLOAD", &expected),
    )
    .unwrap();
    cc(dir, &["string-result.c", "-ldl", "-o", "string-result"]);
    assert!(
        Command::new(dir.join("string-result"))
            .current_dir(dir)
            .status()
            .unwrap()
            .success()
    );
}

fn cc(dir: &Path, args: &[&str]) {
    let output = Command::new("cc")
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "link native String fixture: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn check_text_ranges(native: &Compiler, dir: &Path, source: &Path) {
    std::fs::write(
        source,
        r#"
fn size(in text: Str) -> u64 {
    text.len()
}

pub fn hosted_subrange(lo: u64, hi: u64) -> u64 {
    let literal = size("hé界"[1..6]);
    let empty = size(""[0..0]);
    let dynamic = size("hé界"[lo..hi]);
    wrapping_add(literal, wrapping_add(empty, dynamic))
}
"#,
    )
    .unwrap();
    for &target in TARGETS {
        emit(native, dir, RANGE_ENTRY, target, RANGE_OBJECT);
        let bytes = std::fs::read(dir.join(RANGE_OBJECT)).unwrap();
        let file = object::File::parse(bytes.as_slice()).unwrap();
        let fault = if file.format() == BinaryFormat::MachO {
            format!("_{RANGE_FAULT}")
        } else {
            RANGE_FAULT.to_owned()
        };
        assert!(
            file.symbol_by_name(&fault).unwrap().is_undefined(),
            "{target}"
        );
        if target == HOST
            && let Some(runtime) = runtime_object(target)
        {
            check_live_ranges(dir, &runtime);
        }
    }
}

fn check_live_ranges(dir: &Path, runtime: &Path) {
    std::fs::write(
        dir.join("view-range.c"),
        r#"
#include <stdint.h>

extern uint64_t hosted_subrange(uint64_t low, uint64_t high);
int main(int argc, char **argv) {
    if (argc > 1) {
        switch (argv[1][0]) {
        case 'b': (void)hosted_subrange(0, 7); break;
        case 'r': (void)hosted_subrange(3, 1); break;
        case 's': (void)hosted_subrange(2, 3); break;
        case 'e': (void)hosted_subrange(1, 2); break;
        case 'i': (void)hosted_subrange(4, 4); break;
        case 't': (void)hosted_subrange(0, 5); break;
        case 'x': (void)hosted_subrange(2, 7); break;
        case 'm': (void)hosted_subrange(0, UINT64_MAX); break;
        }
        return 1;
    }
    // Every pair of ordered UTF-8 boundaries of "hé界", including empty views.
    const uint64_t boundaries[] = {0, 1, 3, 6};
    const uint64_t fixed_length = 5;
    const unsigned count = sizeof boundaries / sizeof boundaries[0];
    for (unsigned i = 0; i < count; ++i) {
        for (unsigned j = i; j < count; ++j) {
            uint64_t lo = boundaries[i], hi = boundaries[j];
            if (hosted_subrange(lo, hi) != fixed_length + (hi - lo)) return 1;
        }
    }
    return 0;
}
"#,
    )
    .unwrap();
    cc(
        dir,
        &[
            "view-range.c",
            RANGE_OBJECT,
            runtime.to_str().unwrap(),
            "-o",
            "view-range",
        ],
    );
    let executable = dir.join("view-range");
    assert!(Command::new(&executable).status().unwrap().success());
    for (mode, diagnostic) in [
        ("b", BOUNDS_DIAGNOSTIC),
        ("r", BOUNDS_DIAGNOSTIC),
        ("s", BOUNDARY_DIAGNOSTIC),
        ("e", BOUNDARY_DIAGNOSTIC),
        ("i", BOUNDARY_DIAGNOSTIC),
        ("t", BOUNDARY_DIAGNOSTIC),
        ("x", BOUNDS_DIAGNOSTIC),
        ("m", BOUNDS_DIAGNOSTIC),
    ] {
        let output = Command::new(&executable).arg(mode).output().unwrap();
        assert_eq!(output.status.code(), Some(RANGE_FAILURE_STATUS));
        assert_eq!(output.stderr, diagnostic.as_bytes());
    }
}

fn check_owned_char_exit(native: &Compiler, dir: &Path, source: &Path) {
    std::fs::write(
        source,
        r#"
fn checked_owner(i: u64) -> u32 eff [Fail[RuntimeError]] {
    let mut text = String::with_capacity(2);
    text.push_str("Aé世😀");
    text.char_at(i)
}

pub fn caught_owner(i: u64) -> u32 {
    handle Fail[RuntimeError] in { checked_owner(i) } with {
        return point => point,
        raise(_, _) => 4294967295,
    }
}
"#,
    )
    .unwrap();
    emit(native, dir, OWNED_CHAR_ENTRY, HOST, OWNED_CHAR_OBJECT);
    if let Some(runtime) = runtime_object(HOST) {
        std::fs::write(
            dir.join("owned-char.c"),
            r#"
#include <stdint.h>
extern uint32_t caught_owner(uint64_t byte_index);
extern uint64_t vesper_seq_live;
enum { RUNS = 16, E_ACUTE = 233, E_ACUTE_START = 1, E_ACUTE_CONTINUATION = 2 };
int main(void) {
    uint64_t live = vesper_seq_live;
    for (unsigned i = 0; i < RUNS; ++i) {
        if (caught_owner(E_ACUTE_START) != E_ACUTE || vesper_seq_live != live) return 1;
        if (caught_owner(E_ACUTE_CONTINUATION) != UINT32_MAX || vesper_seq_live != live) return 1;
    }
    return 0;
}
"#,
        )
        .unwrap();
        cc(
            dir,
            &[
                "owned-char.c",
                OWNED_CHAR_OBJECT,
                runtime.to_str().unwrap(),
                "-o",
                "owned-char",
            ],
        );
        assert!(
            Command::new(dir.join("owned-char"))
                .status()
                .unwrap()
                .success()
        );
    }
}

fn check_wrapper_provenance(native: &Compiler, dir: &Path, source: &Path) {
    for (receiver, expected) in [("String", 73), ("Str", 79)] {
        std::fs::write(
            source,
            format!(
                "impl {receiver} {{ fn char_count(in self) -> u64 {{ {expected} }} }}\n\
                 pub fn shadow() -> u64 {{ \"Aé世😀\".char_count() }}\n"
            ),
        )
        .unwrap();
        let object = dir.join(SHADOW_OBJECT);
        remove_stage2_sidecars(&object);
        let status = native
            .prepared
            .run(&Ctx {
                args: vec![
                    "stage2-native",
                    "source",
                    SHADOW_OBJECT,
                    SHADOW_ENTRY,
                    "--target",
                    HOST,
                ],
                dirs: vec![(dir.to_path_buf(), ".".into())],
                fuel: Some(u64::MAX),
                diag_base: Some(object.clone()),
                ..Ctx::default()
            })
            .unwrap();
        assert_ne!(status, 0, "rewrote authored {receiver}::char_count");
        assert!(!object.exists(), "emitted authored {receiver}::char_count");
    }
}

fn check_owner_cleanup(native: &Compiler, dir: &Path, source: &Path, runtime: &Path) {
    std::fs::write(
        source,
        r#"
fn checked_read(index: u64) -> u64 eff [Fail[RuntimeError]] {
    let mut s = "tail";
    s.push_char(233);
    widen_u64(s.byte_at(index))
}

pub fn checked(index: u64) -> u64 {
    handle Fail[RuntimeError] in {
        checked_read(index)
    } with {
        return value => wrapping_add(value, 10),
        raise(error, resume) => 99,
    }
}

pub fn early_local(take_early: bool) -> u64 {
    let mut s = "tail";
    s.push_char(233);
    if take_early {
        return s.len();
    }
    wrapping_add(s.len(), 10)
}

effect Read { fn read() -> i64; }
effect Add { fn add() -> i64; }
pub fn nested_lexical(inout counter: i64, seen: i64, delta: i64) -> i64 {
    let value = handle Read in {
        let selected = Read::read();
        handle Add in {
            let change = Add::add();
            let mut s = "tail";
            s.push_char(233);
            counter = wrapping_add(counter, change);
            let length: i64 = if s.len() == 6 { 6 } else { -1 };
            if selected > 0 { return wrapping_add(counter, length); }
            length
        } with {
            return value => wrapping_add(value, 100),
            add(resume) => resume(delta),
        }
    } with {
        return value => wrapping_add(value, 200),
        read(resume) => resume(seen),
    };
    wrapping_add(value, 1)
}
"#,
    )
    .unwrap();
    const CHECKED: &str = "hosted-checked-string.o";
    const EARLY: &str = "hosted-early-string.o";
    const NESTED: &str = "hosted-nested-string.o";
    for (entry, object) in [
        ("checked", CHECKED),
        ("early_local", EARLY),
        ("nested_lexical", NESTED),
    ] {
        emit(native, dir, entry, HOST, object);
    }
    const HARNESS: &str = "check-owner-cleanup.c";
    const EXECUTABLE: &str = "check-owner-cleanup";
    std::fs::write(
        dir.join(HARNESS),
        r#"
#include <stdbool.h>
#include <stdint.h>
#include <stdlib.h>

uint64_t checked(uint64_t);
uint64_t early_local(bool);
int64_t nested_lexical(int64_t *, int64_t, int64_t);
void *__real_malloc(size_t);
void *__real_realloc(void *, size_t);
void __real_free(void *);

static void *live;
static uint64_t acquisitions;
static uint64_t releases;

void *__wrap_malloc(size_t size) {
    if (live) abort();
    live = __real_malloc(size);
    if (live) ++acquisitions;
    return live;
}

void *__wrap_realloc(void *pointer, size_t size) {
    if (pointer != live) abort();
    void *next = __real_realloc(pointer, size);
    if (next) {
        if (!pointer) ++acquisitions;
        live = next;
    }
    return next;
}

void __wrap_free(void *pointer) {
    if (!pointer) return;
    if (pointer != live) abort();
    live = NULL;
    ++releases;
    __real_free(pointer);
}

static void assert_clean(void) {
    if (live || acquisitions != releases) abort();
}

int main(void) {
    enum { REPEATS = 200, CASES = 6 };
    for (int i = 0; i < REPEATS; ++i) {
        if (checked(0) != 126) return 1;
        assert_clean();
        if (checked(UINT64_MAX) != 99) return 2;
        assert_clean();
        if (early_local(true) != 6) return 3;
        assert_clean();
        if (early_local(false) != 16) return 4;
        assert_clean();
        int64_t counter = 10;
        if (nested_lexical(&counter, 1, 3) != 19 || counter != 13) return 5;
        assert_clean();
        if (nested_lexical(&counter, -1, -9) != 307 || counter != 4) return 6;
        assert_clean();
    }
    return acquisitions == REPEATS * CASES ? EXIT_SUCCESS : EXIT_FAILURE;
}
"#,
    )
    .unwrap();
    cc(
        dir,
        &[
            HARNESS,
            CHECKED,
            EARLY,
            NESTED,
            runtime.to_str().unwrap(),
            "-Wl,--wrap=malloc,--wrap=realloc,--wrap=free",
            "-o",
            EXECUTABLE,
        ],
    );
    assert!(
        Command::new(dir.join(EXECUTABLE))
            .status()
            .unwrap()
            .success()
    );
}
