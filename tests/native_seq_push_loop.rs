//! A push loop carries its sequence handle once (#4088).
//!
//! `r.push(i)` writes a grown handle back to `r`, and the lowering also
//! holds the handle the push read. Both are loop-carried with the same value
//! on every edge, which Cranelift keeps as two phis: every push then shuffles
//! the handle between registers. `merge_congruent_params` merges them.
use std::{
    fs,
    path::PathBuf,
    process::Command,
    sync::atomic::{AtomicU64, Ordering},
};

static NEXT: AtomicU64 = AtomicU64::new(0);

/// The loop header carries the counter and the handle.
const MAX_LOOP_PARAMS: usize = 2;
/// The sum of `0..GROW_PUSHES`, which starts from a one-element capacity
/// and so grows many times.
const GROW_PUSHES: u64 = 1000;
const GROW_SUM: &str = "499500";

const SOURCE: &str = "pub fn grow(n: u64) -> u64 {
    let mut r: ChunkSeq[u64] = ChunkSeq::with_capacity(1);
    let mut i: u64 = 0;
    while i < n {
        r.push(i);
        i = i +% 1;
    }
    let mut s: u64 = 0;
    let mut j: u64 = 0;
    while j < r.len() {
        s = s +% r.try_get(j).unwrap_or(0);
        j = j +% 1;
    }
    s
}
pub fn main() -> u64 {
    grow(1000)
}
";

struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!(
            "vesper-push-loop-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn vesper(temp: &Temp, args: &[&str]) -> String {
    let file = temp.0.join("push.ves");
    fs::write(&file, SOURCE).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_vesper"))
        .arg(args[0])
        .arg(&file)
        .args(&args[1..])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// The parameter count of every block header in `clif`.
fn block_param_counts(clif: &str) -> Vec<usize> {
    clif.lines()
        .filter_map(|line| {
            let line = line.trim_start_matches(|c: char| c != 'b');
            let params = line.strip_prefix("block")?.split_once('(')?.1;
            let params = params.split_once(')')?.0;
            Some(params.split(',').filter(|p| !p.trim().is_empty()).count())
        })
        .collect()
}

#[test]
fn push_loop_carries_the_handle_once() {
    let temp = Temp::new();
    let clif = vesper(&temp, &["emit", "--emit", "clif", "--entry", "grow"]);
    let counts = block_param_counts(&clif);
    // Block 0 holds the function's own parameters.
    let widest = counts.iter().skip(1).copied().max().unwrap_or(0);
    assert!(
        widest <= MAX_LOOP_PARAMS,
        "a loop carries {widest} values:\n{clif}"
    );
}

#[test]
fn push_loop_still_grows_and_sums() {
    let temp = Temp::new();
    let out = vesper(&temp, &["jit", "--entry", "main"]);
    assert_eq!(out.trim(), GROW_SUM, "{GROW_PUSHES} pushes");
}
