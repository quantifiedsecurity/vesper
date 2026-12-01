//! Native calls through the existing Str and byte Slice pointer ABI.
use super::native_corpus::TARGETS;
use super::support::{Compiler, Ctx, read_stage2_sidecar_notes, remove_stage2_sidecars};
use object::{Architecture, BinaryFormat, Object, ObjectKind, ObjectSymbol};
use std::path::Path;
use std::process::Command;

const ENTRIES: &[&str] = &[
    "checked_str",
    "checked_slice",
    "borrowed_byte_count",
    "byte_fallback",
    "order_bits",
    "literal_text_indices",
];
const GUEST_OBJECT: &str = "borrowed.o";
const REJECTED_ENTRIES: &[&str] = &["realtime_text", "consttime_text", "signed_text_index"];

const SOURCE: &str = r#"
pub fn checked_str(in text: Str, index: u64) -> Option[u8] { text.try_byte_at(index) }
pub fn checked_slice(in bytes: Slice[u8], index: u64) -> Option[u8] { bytes.try_get(index) }
pub fn borrowed_byte_count(in text: Str, in bytes: Slice[u8]) -> u64 {
    wrapping_add(text.len(), bytes.len())
}
pub fn byte_fallback(in text: Str, index: u64) -> u8 {
    handle Fail[RuntimeError] in {
        text.byte_at(index)
    } with {
        return value => value,
        raise(error, resume) => 255,
    }
}
pub fn order_bits(in a: Str, in b: Str) -> u64 {
    let mut bits: u64 = 0;
    if a == b { bits = bits | 1; }
    if a != b { bits = bits | 2; }
    if a < b { bits = bits | 4; }
    if a <= b { bits = bits | 8; }
    if a > b { bits = bits | 16; }
    if a >= b { bits = bits | 32; }
    bits
}
pub fn realtime_text(in a: Str, in b: Str) -> bool eff [Realtime] { a == b }
pub fn consttime_text(in a: Str, in b: Str) -> bool eff [ConstTime] { a == b }
const MISSING_BYTE: u64 = 256;
const BYTE_RESULT_BASE: u64 = MISSING_BYTE + 1;
pub fn literal_text_indices(in text: Str) -> u64 {
    let prefix = match text.try_byte_at(0) {
        Option::Some(byte) => widen_u64(byte),
        Option::None => MISSING_BYTE,
    };
    let second = handle Fail[RuntimeError] in {
        widen_u64(text.byte_at(1))
    } with {
        return value => value,
        raise(error, resume) => MISSING_BYTE,
    };
    wrapping_add(wrapping_mul(prefix, BYTE_RESULT_BASE), second)
}
pub fn signed_text_index(in text: Str) -> Option[u8] { text.try_byte_at(0i64) }
"#;

pub(super) fn check_native_borrowed(native: &Compiler, dir: &Path) {
    let dir = dir.join("native-borrowed-bytes");
    let package = dir.join("source");
    let source = package.join("src/lib.ves");
    let output = dir.join(GUEST_OBJECT);
    std::fs::create_dir_all(source.parent().unwrap()).unwrap();
    std::fs::write(&source, SOURCE).unwrap();
    std::fs::write(
        package.join("Loom.toml"),
        "[package]\nname = \"@vesper-test/native-borrows\"\nversion = \"0.1.0\"\nedition = \"2026\"\n",
    ).unwrap();

    for &(target, arch, format) in TARGETS {
        let mut objects = Vec::new();
        for &entry in ENTRIES {
            let path = dir.join(format!("{entry}-{target}.o"));
            remove_stage2_sidecars(&output);
            let status = native
                .prepared
                .run(&Ctx {
                    args: vec![
                        "stage2-native",
                        "source",
                        GUEST_OBJECT,
                        entry,
                        "--target",
                        target,
                    ],
                    dirs: vec![(dir.clone(), ".".into())],
                    fuel: Some(u64::MAX),
                    diag_base: Some(output.clone()),
                    ..Ctx::default()
                })
                .unwrap_or_else(|error| panic!("emit {entry} for {target}: {error}"));
            assert_eq!(status, 0, "emit {entry} for {target}");
            std::fs::rename(&output, &path).unwrap();
            let bytes = std::fs::read(&path).unwrap();
            let file = object::File::parse(bytes.as_slice()).unwrap();
            assert_eq!(file.kind(), ObjectKind::Relocatable);
            assert_eq!(file.format(), format);
            assert_eq!(file.architecture(), arch);
            let export = if format == BinaryFormat::MachO {
                format!("_{entry}")
            } else {
                entry.to_owned()
            };
            assert!(
                file.symbols().any(|symbol| {
                    symbol.is_definition()
                        && symbol.is_global()
                        && symbol.name() == Ok(export.as_str())
                }),
                "{target} has no {export}"
            );
            objects.push(path);
        }
        if format == BinaryFormat::Elf && arch == Architecture::X86_64 {
            let driver = dir.join("borrowed-bytes.c");
            let binary = dir.join("borrowed-bytes");
            std::fs::write(&driver, DRIVER).unwrap();
            let link = Command::new("cc")
                .arg(&driver)
                .args(objects)
                .arg("-o")
                .arg(&binary)
                .output()
                .unwrap();
            assert!(
                link.status.success(),
                "{}",
                String::from_utf8_lossy(&link.stderr)
            );
            assert!(Command::new(binary).status().unwrap().success());
        }
    }
    for &entry in REJECTED_ENTRIES {
        remove_stage2_sidecars(&output);
        let status = native
            .prepared
            .run(&Ctx {
                args: vec!["stage2-native", "source", GUEST_OBJECT, entry],
                dirs: vec![(dir.clone(), ".".into())],
                fuel: Some(u64::MAX),
                diag_base: Some(output.clone()),
                ..Ctx::default()
            })
            .unwrap_or_else(|error| panic!("checking {entry}: {error}"));
        assert_ne!(status, 0, "accepted unsupported text entry {entry}");
        assert!(!output.exists());
        assert!(read_stage2_sidecar_notes(&output).contains("stage=native_backend"));
    }
}

const DRIVER: &str = r#"
#define _GNU_SOURCE
#include <assert.h>
#include <limits.h>
#include <stdint.h>
#include <string.h>
#include <sys/mman.h>
#include <unistd.h>

struct Header { uint64_t len, cap; const uint8_t *data; };
struct Slice { const struct Header *base; uint64_t start, len; };
struct OptionByte { uint64_t tag, byte; };
extern uint64_t checked_str(struct OptionByte *, const struct Header *, uint64_t);
extern uint64_t checked_slice(struct OptionByte *, const struct Slice *, uint64_t);
extern uint64_t borrowed_byte_count(const struct Header *, const struct Slice *);
extern uint8_t byte_fallback(const struct Header *, uint64_t);
extern uint64_t order_bits(const struct Header *, const struct Header *);
extern uint64_t literal_text_indices(const struct Header *);

int main(void) {
    enum { BYTE_COUNT = UCHAR_MAX + 1, PAGES = 2 };
    const size_t page = sysconf(_SC_PAGESIZE);
    uint8_t *mem = mmap(NULL, page * PAGES, PROT_NONE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
    assert(mem != MAP_FAILED && page >= BYTE_COUNT);
    assert(mprotect(mem, page, PROT_READ | PROT_WRITE) == 0);
    uint8_t *guard = mem + page;
    uint8_t *data = guard - BYTE_COUNT;
    for (uint64_t i = 0; i < BYTE_COUNT; ++i) data[i] = i;
    const struct Header base = { BYTE_COUNT, 0, data };
    const struct Slice slice = { &base, 1, BYTE_COUNT - 1 };
    const struct Slice empty_slice = { (const struct Header *)guard, 0, 0 };
    struct OptionByte out = {0};
    for (uint64_t i = 0; i < slice.len; ++i) {
        assert(checked_slice(&out, &slice, i) == 0 && out.tag == 1 && out.byte == i + 1);
    }
    assert(checked_slice(&out, &slice, slice.len) == 0 && out.tag == 0 && out.byte == 0);
    assert(checked_slice(&out, &empty_slice, 0) == 0 && out.tag == 0 && out.byte == 0);
    assert(checked_slice(&out, &slice, UINT64_MAX) == 0 && out.tag == 0 && out.byte == 0);

    static const uint8_t utf8[] = "z\xc3\xa9";
    const uint64_t utf8_len = sizeof(utf8) - 1;
    memcpy(guard - utf8_len, utf8, utf8_len);
    assert(mprotect(mem, page, PROT_READ) == 0);
    const struct Header text = { utf8_len, 0, guard - utf8_len };
    const struct Header empty = {0};
    assert(borrowed_byte_count(&text, &slice) == text.len + slice.len);
    for (uint64_t i = 0; i < text.len; ++i) {
        assert(checked_str(&out, &text, i) == 0 && out.tag == 1 && out.byte == utf8[i]);
    }
    assert(checked_str(&out, &text, text.len) == 0 && out.tag == 0 && out.byte == 0);
    assert(checked_str(&out, &empty, 0) == 0 && out.tag == 0 && out.byte == 0);
    assert(byte_fallback(&text, 1) == utf8[1]);
    assert(byte_fallback(&text, text.len) == UINT8_MAX);
    assert(byte_fallback(&text, UINT64_MAX) == UINT8_MAX);
    const struct Header copy = { utf8_len, 0, utf8 };
    const struct Header prefix = { 1, 0, text.data };
    const struct Header accent = { utf8_len - 1, 0, text.data + 1 };
    const struct Header empty_guard = { 0, 0, guard };
    enum { LESS = 14, EQUAL = 41, GREATER = 50 };
    assert(order_bits(&text, &copy) == EQUAL);
    assert(order_bits(&prefix, &text) == LESS);
    assert(order_bits(&text, &prefix) == GREATER);
    assert(order_bits(&prefix, &accent) == LESS);
    assert(order_bits(&accent, &prefix) == GREATER);
    assert(order_bits(&empty_guard, &empty) == EQUAL);
    assert(order_bits(&empty_guard, &text) == LESS);
    assert(order_bits(&text, &empty_guard) == GREATER);
    enum { MISSING_BYTE = UCHAR_MAX + 1, BYTE_RESULT_BASE = MISSING_BYTE + 1 };
    assert(literal_text_indices(&text) == (uint64_t)utf8[0] * BYTE_RESULT_BASE + utf8[1]);
    assert(literal_text_indices(&prefix) == (uint64_t)utf8[0] * BYTE_RESULT_BASE + MISSING_BYTE);
    assert(literal_text_indices(&empty_guard) == MISSING_BYTE * BYTE_RESULT_BASE + MISSING_BYTE);
    assert(munmap(mem, page * PAGES) == 0);
}
"#;
