//! Runtime ownership checks for explicit native Box moves and takes.
use super::support::{Compiler, Ctx, read_stage2_sidecar_notes, remove_stage2_sidecars, repo};
use std::path::Path;
use std::process::Command;

const PACKAGE: &str = "native-box";
const OBJECT: &str = "native-box.o";
const ALLOCATION_FAILURE: i32 = 72;

const OWNERSHIP_CHECK: &str = r#"
#include <stddef.h>
#include <stdint.h>
#include <stdlib.h>

uint64_t sorted_digest(void);
void *__real_calloc(size_t count, size_t size);
void __real_free(void *ptr);

enum { OWNER_SLOTS = 8, RUNS = 200 };
static const uint64_t sorted_result = 12152021;
static void *owners[OWNER_SLOTS];
static size_t live, allocations, releases;
static int fail_allocation;

void *__wrap_calloc(size_t count, size_t size) {
    if (fail_allocation) return NULL;
    void *ptr = __real_calloc(count, size);
    if (!ptr) return NULL;
    for (size_t i = 0; i < OWNER_SLOTS; ++i) {
        if (owners[i]) continue;
        owners[i] = ptr;
        ++live;
        ++allocations;
        return ptr;
    }
    abort();
}

void __wrap_free(void *ptr) {
    for (size_t i = 0; i < OWNER_SLOTS; ++i) {
        if (!ptr || owners[i] != ptr) continue;
        owners[i] = NULL;
        --live;
        ++releases;
        __real_free(ptr);
        return;
    }
    abort();
}

int main(int argc, char **argv) {
    (void)argv;
    fail_allocation = argc > 1;
    for (size_t i = 0; i < RUNS; ++i) {
        if (sorted_digest() != sorted_result || live || !allocations || allocations != releases)
            return EXIT_FAILURE;
    }
    return EXIT_SUCCESS;
}
"#;

pub(super) fn check_native_boxes(native: &Compiler, dir: &Path) {
    let package = dir.join(PACKAGE);
    let source = package.join("src/lib.ves");
    let object = dir.join(OBJECT);
    std::fs::create_dir_all(source.parent().unwrap()).unwrap();
    std::fs::write(
        package.join("Loom.toml"),
        "[package]\nname = \"@vesper-test/native-box\"\nversion = \"0.1.0\"\nedition = \"2026\"\n",
    )
    .unwrap();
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
    let sorted =
        std::fs::read_to_string(repo().join("tests/fixtures/bounded_generics/sorted.ves")).unwrap();
    std::fs::write(
        &source,
        sorted.replacen("fn main()", "pub fn sorted_digest()", 1),
    )
    .unwrap();
    assert_eq!(
        compile("sorted_digest"),
        0,
        "{}",
        read_stage2_sidecar_notes(&object)
    );
    let harness = dir.join("box-ownership.c");
    let executable = dir.join("box-ownership");
    std::fs::write(&harness, OWNERSHIP_CHECK).unwrap();
    let link = Command::new("cc")
        .args(["-Wl,--wrap=calloc", "-Wl,--wrap=free"])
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
    assert!(Command::new(&executable).status().unwrap().success());
    assert_eq!(
        Command::new(&executable)
            .arg("oom")
            .status()
            .unwrap()
            .code(),
        Some(ALLOCATION_FAILURE)
    );

    std::fs::write(
        &source,
        "fn discard(x: u64) -> u64 { let b = Box::new(x); x }\n\
         pub fn entry() -> u64 { 42 }\n",
    )
    .unwrap();
    assert_eq!(compile("entry"), 0, "unused Box helper blocked entry");
    assert_ne!(compile("discard"), 0, "discarded owner needs a drop");

    for (label, source_code) in [
        (
            "path-specific drop",
            "pub fn entry(x: u64) -> u64 {\n\
                let b = Box::new(x);\n\
                if x == 5 { match b { Box(v) => v } } else { 7 }\n\
             }",
        ),
        (
            "double move",
            "pub fn entry(x: u64) -> u64 {\n\
                let b = Box::new(x);\n\
                let first = match b { Box(v) => v };\n\
                let second = match b { Box(v) => v };\n\
                wrapping_add(first, second)\n\
             }",
        ),
        (
            "wrong nominal constructor",
            "enum List[T] { Nil, Cons { head: T, tail: Box[List[T]] } }\n\
             enum Wrong { Nil }\n\
             fn read[T: mod copy](sink l: List[T], x: T) -> T {\n\
                 match l { List::Nil => x, List::Cons { head, tail } => match tail {\n\
                     Box(rest) => read(sink rest, head),\n\
                 } }\n\
             }\n\
             pub fn entry(x: u64) -> u64 { read(Wrong::Nil, x) }",
        ),
        (
            "unresolved generic constructor",
            "enum List[T] { Nil, Cons { head: T, tail: Box[List[T]] } }\n\
             fn count[T: mod copy](sink l: List[T]) -> u64 {\n\
                 match l { List::Nil => 0, List::Cons { head, tail } => match tail {\n\
                     Box(rest) => wrapping_add(1, count(sink rest)),\n\
                 } }\n\
             }\n\
             pub fn entry() -> u64 { count(List::Nil) }",
        ),
    ] {
        std::fs::write(&source, source_code).unwrap();
        assert_ne!(compile("entry"), 0, "accepted {label}");
        assert!(!object.exists(), "{label} left an object");
    }
}
