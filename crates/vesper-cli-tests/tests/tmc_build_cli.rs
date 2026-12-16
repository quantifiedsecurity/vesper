//! `vesper build` turns a direct recursive list constructor into a loop
//! (tail-modulo-cons, manuscript §4.4), so a million-deep `build` runs on the
//! default stack and the shapes it must leave alone still compute the same
//! values (#8208).
mod support;
use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
};

static NEXT: AtomicU64 = AtomicU64::new(0);

const MANIFEST: &str = "[package]
name = \"@vesper-test/tmc-build\"
version = \"0.1.0\"
edition = \"2026\"
capability_ceiling = [\"Fail\", \"Alloc\"]
";

/// Exit codes are one byte wide.
const EXIT_MASK: u64 = 255;

/// Nodes in the deep list: far beyond what an eight megabyte stack holds when
/// every level of `build` keeps a frame.
const DEEP_NODES: u64 = 1_000_000;

/// The list type and its iterative consumer, shared by every program here.
const PRELUDE: &str = "enum List { Nil, Cons(u64, Box[List]) }
fn count(sink xs: List) -> u64 {
    let mut cur = xs;
    let mut acc: u64 = 0;
    loop {
        match cur {
            List::Nil => break,
            List::Cons(n, tail) => match tail {
                Box(rest) => {
                    acc = wrapping_add(acc, wrapping_sub(n, n));
                    acc = wrapping_add(acc, 1);
                    cur = rest;
                },
            },
        }
    }
    acc
}
fn sum_list(sink xs: List, acc: u64) -> u64 {
    match xs {
        List::Nil => acc,
        List::Cons(n, tail) => match tail {
            Box(rest) => sum_list(sink rest, wrapping_add(acc, n)),
        },
    }
}
";

/// One self call under a `Cons`: the shape the pass rewrites.
const SPINE: &str = "fn build(n: u64) -> List {
    if n == 0 { List::Nil } else {
        List::Cons(n, Box::new(build(wrapping_sub(n, 1))))
    }
}
";

/// The same shape with an early return and two parameters.
const TWO_PARAMETERS: &str = "fn build(n: u64, step: u64) -> List {
    if n == 0 { return List::Nil; };
    let next = wrapping_sub(n, 1);
    List::Cons(wrapping_mul(n, step), Box::new(build(next, wrapping_add(step, 1))))
}
";

/// A scratch package holding `source` as its `main`, removed on drop.
struct Package {
    dir: PathBuf,
}

impl Package {
    fn new(source: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "vesper-tmc-build-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(dir.join("src")).unwrap();
        fs::write(dir.join("Loom.toml"), MANIFEST).unwrap();
        fs::write(dir.join("src/main.ves"), source).unwrap();
        Self { dir }
    }

    /// Builds the package and returns the exit code of the executable.
    fn exit_code(&self) -> u64 {
        let executable = self.dir.join("out");
        let output = support::vesper()
            .arg("build")
            .arg(&self.dir)
            .arg("-o")
            .arg(&executable)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        let status = std::process::Command::new(&executable).status().unwrap();
        u64::try_from(status.code().expect("the program exited by a signal")).unwrap()
    }
}

impl Drop for Package {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn program(builder: &str, main: &str) -> String {
    format!("{PRELUDE}{builder}fn main() -> u64 {{ {main} }}\n")
}

#[test]
fn a_million_deep_constructor_builds_without_overflowing_the_stack() {
    let source = program(SPINE, &format!("count(build({DEEP_NODES}))"));
    assert_eq!(Package::new(&source).exit_code(), DEEP_NODES & EXIT_MASK);
}

#[test]
fn a_constructor_spine_keeps_its_values() {
    let source = program(SPINE, "sum_list(sink build(12), 0)");
    assert_eq!(Package::new(&source).exit_code(), 78);
}

#[test]
fn a_two_parameter_spine_with_an_early_return_keeps_its_values() {
    let source = program(TWO_PARAMETERS, "sum_list(sink build(4, 1), 0)");
    assert_eq!(Package::new(&source).exit_code(), 20);
}
