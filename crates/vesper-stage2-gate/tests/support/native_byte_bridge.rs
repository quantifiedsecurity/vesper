//! Exercise caller-owned byte results through a selector and a reusable loop slot.
use super::support::{Compiler, Ctx, read_stage2_sidecar_notes, remove_stage2_sidecars};
use std::path::Path;
use std::process::Command;

const PACKAGE: &str = "native-byte-bridge";
const OBJECT: &str = "native-byte-bridge.o";

const SOURCE: &str = r#"
fn bytes(n: u64, a: u8, b: u8, c: u8, d: u8, e: u8) -> ChunkSeq[u8] {
    let mut s: ChunkSeq[u8] = ChunkSeq::new[u8]();
    if n > 0 { s.push(a); }
    if n > 1 { s.push(b); }
    if n > 2 { s.push(c); }
    if n > 3 { s.push(d); }
    if n > 4 { s.push(e); }
    s
}

fn choose(k: u64, marker: u8) -> ChunkSeq[u8] {
    match k {
        0 => bytes(0, 1, 2, 3, 4, marker),
        1 => bytes(4, 1, 2, 3, 4, marker),
        _ => bytes(k, 1, 2, 3, 4, marker),
    }
}

fn observe(in b: Slice[u8]) -> u64 {
    match b.try_get(4) { Option::Some(byte) => widen_u64(byte), Option::None => 7 }
}

pub fn bridge(iterations: u64, marker: u8) -> u64 {
    let mut total: u64 = 0;
    for i in 0..iterations {
        let owner = choose(i, marker);
        total = wrapping_add(wrapping_mul(total, 257), observe(in owner.as_slice()));
    }
    total
}

pub fn cross_edge(iterations: u64) -> u64 {
    let mut total: u64 = 0;
    for i in 0..iterations {
        let owner = choose(i, 221);
        let view = owner.as_slice();
        if i > 1 {
            total = wrapping_add(total, observe(in view));
        };
    }
    total
}
"#;

const CHECK: &str = r#"
#include <stdint.h>
#include <stdlib.h>

uint64_t bridge(uint64_t iterations, uint8_t marker);

enum { MARKERS = 256, ITERATIONS = 12, FIFTH_BYTE = 4, SHORT_VALUE = 7, FACTOR = 257 };

int main(void) {
    for (unsigned value = 0; value < MARKERS; ++value) {
        uint8_t marker = (uint8_t)value;
        uint64_t expected = 0;
        for (uint64_t i = 0; i < ITERATIONS; ++i) {
            if (bridge(i, marker) != expected) return EXIT_FAILURE;
            expected = expected * FACTOR + (i > FIFTH_BYTE ? marker : SHORT_VALUE);
        }
    }
    return EXIT_SUCCESS;
}
"#;

pub(super) fn check_native_byte_bridge(native: &Compiler, dir: &Path) {
    let package = dir.join(PACKAGE);
    let source = package.join("src/lib.ves");
    let object = dir.join(OBJECT);
    std::fs::create_dir_all(source.parent().unwrap()).unwrap();
    std::fs::write(
        package.join("Loom.toml"),
        "[package]\nname = \"@vesper-test/native-byte-bridge\"\nversion = \"0.1.0\"\nedition = \"2026\"\n",
    )
    .unwrap();
    std::fs::write(&source, SOURCE).unwrap();
    let compile = |entry| {
        remove_stage2_sidecars(&object);
        native
            .prepared
            .run(&Ctx {
                args: vec!["stage2-native", PACKAGE, OBJECT, entry],
                dirs: vec![(dir.into(), ".".into())],
                fuel: Some(u64::MAX),
                diag_base: Some(object.clone()),
                ..Ctx::default()
            })
            .unwrap()
    };
    assert_eq!(
        compile("bridge"),
        0,
        "{}",
        read_stage2_sidecar_notes(&object)
    );
    let harness = dir.join("check-byte-bridge.c");
    let executable = dir.join("check-byte-bridge");
    std::fs::write(&harness, CHECK).unwrap();
    let link = Command::new("cc")
        .arg(&harness)
        .arg(&object)
        .arg("-o")
        .arg(&executable)
        .output()
        .unwrap();
    assert!(
        link.status.success(),
        "{}",
        String::from_utf8_lossy(&link.stderr)
    );
    assert!(Command::new(executable).status().unwrap().success());

    assert_ne!(compile("cross_edge"), 0);
    assert!(!object.exists());
}
