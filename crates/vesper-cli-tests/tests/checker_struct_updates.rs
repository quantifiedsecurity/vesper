//! Struct updates (`C { a: 1, ..base }`) in `vesper check` (#7033): the
//! Rust-free checker types the update as the Rust checker did, then checks
//! the module again with the update as a destructuring `let` and a plain
//! construction, so valid updates are accepted and the rows below are the
//! Rust checker's codes.
mod support;
use serde_json::Value;
use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
};

static NEXT: AtomicU64 = AtomicU64::new(0);

/// A scratch file holding `source`, removed on drop.
struct Source {
    dir: PathBuf,
    path: PathBuf,
}

impl Source {
    fn new(source: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "vesper-checker-struct-updates-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("main.ves");
        fs::write(&path, source).unwrap();
        Self { dir, path }
    }

    /// `vesper check --json`: the diagnostics' codes.
    fn codes(&self) -> Vec<String> {
        let out = support::vesper()
            .arg("check")
            .arg(&self.path)
            .arg("--json")
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&out.stdout);
        if stdout.trim().is_empty() {
            assert!(
                out.status.success(),
                "{}",
                String::from_utf8_lossy(&out.stderr)
            );
            return vec![];
        }
        let rows: Vec<Value> = serde_json::from_str(stdout.trim()).unwrap_or_else(|e| {
            panic!(
                "{e}\nstdout: {stdout}\nstderr: {}",
                String::from_utf8_lossy(&out.stderr)
            )
        });
        rows.iter()
            .map(|row| row["code"].as_str().unwrap_or_default().to_owned())
            .collect()
    }
}

impl Drop for Source {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn accepted(source: &str) {
    assert_eq!(
        Source::new(source).codes(),
        Vec::<String>::new(),
        "{source}"
    );
}

fn rejected(source: &str, code: &str) {
    assert_eq!(Source::new(source).codes(), [code], "{source}");
}

#[test]
fn updates_of_copy_affine_and_generic_structs_are_accepted() {
    accepted(
        "copy struct Point { x: u64, y: u64, z: u64 }
fn main() -> u64 {
    let origin = Point { x: 0, y: 0, z: 0 };
    let moved = Point { y: 5, ..origin };
    moved.y +% origin.x +% moved.z
}",
    );
    accepted(
        "struct Named { label: String, size: u64 }
fn main() -> u64 {
    let base = Named { label: String::new(), size: 1 };
    let bigger = Named { size: 9, ..base };
    bigger.size
}",
    );
    accepted(
        "copy struct Pair[A: copy, B: copy] { left: A, right: B }
fn main() -> u64 {
    let base = Pair { left: 1u64, right: 2u8 };
    let next = Pair { left: 7, ..base };
    next.left
}",
    );
}

#[test]
fn updates_nest_and_take_calls_as_bases() {
    accepted(
        "copy struct Cell { value: u64, other: u64 }
fn main() -> u64 {
    let base = Cell { value: 1, other: 2 };
    let twice = Cell { value: 3, ..Cell { other: 4, ..base } };
    twice.value +% twice.other
}",
    );
    accepted(
        "copy struct Cell[T: copy] { first: T, second: T }
fn make() -> Cell[u8] { Cell { first: 1, second: 2 } }
fn main() -> u64 {
    let next = Cell { first: 5, ..make() };
    widen_u64(next.first) +% widen_u64(next.second)
}",
    );
    accepted(
        "copy struct Config { width: u64, height: u64, depth: u64 }
impl Config {
    fn wider(in self, width: u64) -> Config { Config { width, ..self } }
}
fn main() -> u64 {
    let config = Config { width: 1, height: 2, depth: 3 };
    let wide = config.wider(10);
    let again = |c: Config| Config { depth: 0, ..c };
    again(wide).width +% wide.height
}",
    );
}

#[test]
fn updates_that_do_not_type_answer_the_rust_rows() {
    // A base that is not the struct.
    rejected(
        "copy struct Cell { value: u64 }
fn main() -> Cell { Cell { ..42u64 } }",
        "E0200",
    );
    // A replacement for a field the struct lacks.
    rejected(
        "copy struct Cell { value: u64 }
fn main() -> Cell { Cell { other: 42, ..Cell { value: 0 } } }",
        "E0202",
    );
    // An enum variant is no struct to update.
    rejected(
        "enum Shape { Dot { x: u64 }, Line { x: u64, y: u64 } }
fn main() -> Shape { Shape::Line { x: 1, ..Shape::Line { x: 0, y: 0 } } }",
        "E0204",
    );
    // A replacement may not drop a linear field of the base.
    rejected(
        "linear struct Ticket { value: u64 }
linear struct Bundle { ticket: Ticket, extra: u64 }
fn consume(sink ticket: Ticket) -> u64 {
    let Ticket { value } = ticket;
    value
}
fn main() -> u64 {
    let base = Bundle { ticket: Ticket { value: 20 }, extra: 0 };
    let updated = Bundle { ticket: Ticket { value: 22 }, ..base };
    let Bundle { ticket, extra } = updated;
    consume(sink ticket) +% extra
}",
        "E0302",
    );
}

#[test]
fn an_update_moves_the_fields_it_keeps_out_of_the_base() {
    rejected(
        "struct Named { label: String, size: u64 }
fn main() -> u64 {
    let base = Named { label: String::new(), size: 1 };
    let bigger = Named { size: 9, ..base };
    let again = Named { size: 3, ..base };
    bigger.size +% again.size
}",
        "E0303",
    );
}
