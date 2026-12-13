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
    let compile = |entry: &'static str| {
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

    check_native_tmc(&compile, &source, &object, dir);
}

const TMC_HARNESS: &str = r#"
#include <stdint.h>
#include <stdlib.h>

uint64_t tmc_entry(void);

int main(void) {
    return tmc_entry() == EXPECTED ? EXIT_SUCCESS : EXIT_FAILURE;
}
"#;

fn check_native_tmc(
    compile: &dyn Fn(&'static str) -> u64,
    source: &Path,
    object: &Path,
    dir: &Path,
) {
    for (name, vesper_source, expected) in [
        (
            "tmc-spine",
            "enum List { Nil, Cons(u64, Box[List]) }\n\
             fn build(n: u64) -> List {\n\
                 if n == 0 { List::Nil } else {\n\
                     List::Cons(n, Box::new(build(wrapping_sub(n, 1))))\n\
                 }\n\
             }\n\
             fn sum_list(sink xs: List, acc: u64) -> u64 {\n\
                 match xs {\n\
                     List::Nil => acc,\n\
                     List::Cons(n, tail) => match tail {\n\
                         Box(rest) => sum_list(sink rest, wrapping_add(acc, n)),\n\
                     },\n\
                 }\n\
             }\n\
             pub fn tmc_entry() -> u64 { sum_list(sink build(12), 0) }\n",
            78u64,
        ),
        (
            "tmc-direct-tail",
            "enum Chain { End, More(Box[Chain]) }\n\
             fn prior(n: u64) -> u64 { wrapping_sub(n, 1) }\n\
             fn build(n: u64) -> Chain {\n\
                 if n == 0 { return Chain::End; };\n\
                 if n == 1 { return build(0); };\n\
                 return Chain::More(Box::new(build(prior(n))));\n\
             }\n\
             fn count_chain(sink xs: Chain, acc: u64) -> u64 {\n\
                 match xs {\n\
                     Chain::End => acc,\n\
                     Chain::More(tail) => match tail {\n\
                         Box(rest) => count_chain(sink rest, wrapping_add(acc, 1)),\n\
                     },\n\
                 }\n\
             }\n\
             pub fn tmc_entry() -> u64 { count_chain(sink build(3), 0) }\n",
            2u64,
        ),
        (
            "tmc-nested-trailing",
            "enum List { Nil, Cons(Box[List], u64) }\n\
             fn build(n: u64) -> List {\n\
                 if n == 0 { List::Nil } else {\n\
                     List::Cons(Box::new(List::Cons(Box::new(build(wrapping_sub(n, 1))), 7)), n)\n\
                 }\n\
             }\n\
             fn sum_list(sink xs: List, acc: u64) -> u64 {\n\
                 match xs {\n\
                     List::Nil => acc,\n\
                     List::Cons(tail, x) => match tail {\n\
                         Box(rest) => sum_list(sink rest, wrapping_add(acc, x)),\n\
                     },\n\
                 }\n\
             }\n\
             pub fn tmc_entry() -> u64 { sum_list(sink build(3), 0) }\n",
            27u64,
        ),
    ] {
        std::fs::write(source, vesper_source).unwrap();
        assert_eq!(
            compile("tmc_entry"),
            0,
            "{name}: {}",
            read_stage2_sidecar_notes(object)
        );
        let harness = dir.join(format!("{name}.c"));
        let executable = dir.join(name);
        std::fs::write(&harness, TMC_HARNESS).unwrap();
        let link = Command::new("cc")
            .arg(format!("-DEXPECTED={expected}ULL"))
            .arg(&harness)
            .arg(object)
            .arg("-o")
            .arg(&executable)
            .output()
            .unwrap();
        assert!(
            link.status.success(),
            "{name}: {}",
            String::from_utf8_lossy(&link.stderr)
        );
        assert!(
            Command::new(&executable).status().unwrap().success(),
            "{name} returned wrong value"
        );
    }
}
