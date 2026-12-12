//! Closures lent to collections (SH3 lane 3, #1242), converted from
//! tests/closure_modes_collections.rs: `with_ref`, `with_mut` and `put_with`
//! on `FlatTable`, `CacheBTree` and `IdxMap` give the same answer as the
//! element views they replace, through a package that depends on the
//! `@vesper-std/collections` and `@vesper-std/arena` sources. `main` returns
//! 42 when the two shapes agree and 1 when they differ.

mod support;
use std::{fs, process::Command};

/// The driver package's `src/main.ves`.
const DRIVER: &str = r#"use @vesper-std/collections::btree::{CacheBTree, btree_new};
use @vesper-std/collections::flat_table::{FlatTable, flat_table_new};
use @vesper-std/arena::{IdxMap, idx_from_raw, idx_map_owning};

struct State {
    slots: ChunkSeq[u32],
    n: u64
}

fn state(n: u64) -> State {
    let mut s = State { slots: ChunkSeq::new[u32](), n: n };
    let mut i: u64 = 0;
    loop {
        if i >= n % 5 {
            break;
        }
        s.slots.push(wrapping_u32(i));
        i = wrapping_add(i, 1);
    }
    s
}

fn weight(in s: State) -> u64 {
    wrapping_add(wrapping_mul(s.n, 31), s.slots.len())
}

fn grow(inout s: State, by: u64) {
    s.slots.push(7);
    s.n = wrapping_add(s.n, by);
}

fn mix(acc: u64, v: u64) -> u64 {
    wrapping_add(wrapping_mul(acc, 1000003), v)
}

fn scramble(i: u64, n: u64) -> u64 {
    if n == 0 { 0 } else { wrapping_mul(i, 7919) % n }
}

fn or5(x: Option[u64]) -> u64 {
    match x {
        Option::Some(v) => v,
        Option::None => 5,
    }
}

fn flat_table(n: u64) -> FlatTable[u64, State] {
    let mut t: FlatTable[u64, State] = flat_table_new[u64, State]();
    for i in 0..n {
        let k = scramble(i, n);
        t.insert(k, state(k));
    }
    t
}

fn btree(n: u64) -> CacheBTree[u64, State] {
    let mut t: CacheBTree[u64, State] = btree_new[u64, State]();
    for i in 0..n {
        let k = scramble(i, n);
        t.insert(k, state(k));
    }
    t
}

// Hand-written element views: the lookups before lent closures.
pub fn flat_views(in t: FlatTable[u64, State], in probe: State, n: u64) -> u64 {
    let mut acc: u64 = 0;
    for k in 0..wrapping_add(n, 3) {
        match t.vals.try_get(t.position(k)) {
            Option::Some(v) => { acc = mix(acc, wrapping_add(weight(in v), probe.n)); },
            Option::None => { acc = mix(acc, 5); },
        }
    }
    acc
}

pub fn flat_callbacks(in t: FlatTable[u64, State], in probe: State, n: u64) -> u64 {
    let mut acc: u64 = 0;
    for k in 0..wrapping_add(n, 3) {
        acc = mix(acc, or5(t.with_ref(k, |in v| wrapping_add(weight(in v), probe.n))));
    }
    acc
}

pub fn btree_views(in t: CacheBTree[u64, State], in probe: State, n: u64) -> u64 {
    let mut acc: u64 = 0;
    for k in 0..wrapping_add(n, 3) {
        match t.vals.try_get(t.position(k)) {
            Option::Some(v) => { acc = mix(acc, wrapping_add(weight(in v), probe.n)); },
            Option::None => { acc = mix(acc, 5); },
        }
    }
    acc
}

pub fn btree_callbacks(in t: CacheBTree[u64, State], in probe: State, n: u64) -> u64 {
    let mut acc: u64 = 0;
    for k in 0..wrapping_add(n, 3) {
        acc = mix(acc, or5(t.with_ref(k, |in v| wrapping_add(weight(in v), probe.n))));
    }
    acc
}

fn flat_updates(n: u64, callbacks: bool) -> u64 {
    let mut t = flat_table(n);
    let probe = state(3);
    let by: u64 = 1000;
    for k in 0..n {
        if k % 4 == 0 {
            if callbacks {
                t.with_mut(k, |inout v| grow(inout v, by));
            } else {
                match t.vals.try_get_mut(t.position(k)) {
                    Option::Some(v) => grow(inout v, by),
                    Option::None => {},
                }
            }
        }
    }
    if callbacks { flat_callbacks(in t, in probe, n) } else { flat_views(in t, in probe, n) }
}

fn btree_updates(n: u64, callbacks: bool) -> u64 {
    let mut t = btree(n);
    let probe = state(3);
    let by: u64 = 1000;
    for k in 0..n {
        if k % 4 == 0 {
            if callbacks {
                t.with_mut(k, |inout v| grow(inout v, by));
            } else {
                match t.vals.try_get_mut(t.position(k)) {
                    Option::Some(v) => grow(inout v, by),
                    Option::None => {},
                }
            }
        }
    }
    if callbacks { btree_callbacks(in t, in probe, n) } else { btree_views(in t, in probe, n) }
}

// `put_with` fills the gap below an index with a constructor closure; the
// written-out form pushes the same values first.
fn side_table(n: u64, callbacks: bool) -> u64 {
    let mut m: IdxMap[State, State] = idx_map_owning[State, State](state(4));
    let base: u64 = 300;
    let mut acc: u64 = 0;
    for i in 0..n {
        let at = idx_from_raw[State](wrapping_u32(wrapping_mul(i, 3)));
        if callbacks {
            match m.put_with(at, state(i), |j: u64| state(wrapping_add(j, base))) {
                Option::Some(_) => { acc = mix(acc, 95); },
                Option::None => {},
            }
        } else {
            loop {
                let len = m.len();
                if len >= wrapping_mul(i, 3) {
                    break;
                }
                m.vals.push(state(wrapping_add(len, base)));
            }
            match m.put(at, state(i)) {
                Option::Some(_) => { acc = mix(acc, 95); },
                Option::None => {},
            }
        }
    }
    let probe = state(2);
    for i in 0..wrapping_add(m.len(), 2) {
        let at = idx_from_raw[State](wrapping_u32(i));
        if callbacks {
            m.with_mut(at, |inout v| grow(inout v, probe.n));
            acc = mix(acc, m.with_ref(at, |in v| wrapping_add(weight(in v), probe.slots.len())));
        } else {
            match m.vals.try_get_mut(i) {
                Option::Some(v) => grow(inout v, probe.n),
                Option::None => {},
            }
            match m.vals.try_get(i) {
                Option::Some(v) => { acc = mix(acc, wrapping_add(weight(in v), probe.slots.len())); },
                Option::None => { acc = mix(acc, wrapping_add(weight(in m.dflt), probe.slots.len())); },
            }
        }
    }
    mix(acc, m.len())
}

fn all(n: u64, callbacks: bool) -> u64 {
    mix(mix(flat_updates(n, callbacks), btree_updates(n, callbacks)), side_table(n, callbacks))
}

pub fn views() -> u64 {
    all(60, false)
}

pub fn callbacks() -> u64 {
    all(60, true)
}

fn main() -> u64 {
    if views() == callbacks() { 42 } else { 1 }
}
"#;

/// The value `main` returns when the callbacks agree with the element views.
const AGREE: u64 = 42;

/// A package that depends on the std collections and arena by path.
fn driver() -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "vesper-closure-modes-collections-{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("src")).unwrap();
    let path = |p: &str| {
        support::repo_root()
            .join(p)
            .canonicalize()
            .unwrap()
            .display()
            .to_string()
            .replace('\\', "/")
    };
    let manifest = format!(
        "[package]\nname = \"@local/closure-modes-driver\"\nversion = \"0.1.0\"\nedition = \"2026\"\ncapability_ceiling = [\"Fail\", \"Alloc\"]\n\n[dependencies]\n\"@vesper-std/collections\" = {{ version = \"^0.1\", path = \"{}\" }}\n\"@vesper-std/arena\" = {{ version = \"^0.1\", path = \"{}\" }}\n",
        path("packages/vesper-std/collections"),
        path("packages/vesper-std/arena"),
    );
    fs::write(dir.join("Loom.toml"), manifest).unwrap();
    fs::write(dir.join("src/main.ves"), DRIVER).unwrap();
    dir
}

#[test]
// Declined by the Rust-free vesper until the engine lands (#2922); remove this mark then.
#[should_panic(expected = "not yet in the Rust-free vesper (#2922)")]
fn callbacks_agree_with_element_views_and_do_not_leak() {
    let dir = driver();
    let run = support::vesper().arg("run").arg(&dir).output().unwrap();
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&run.stdout).trim(),
        AGREE.to_string(),
        "evaluator"
    );
    if cfg!(unix) {
        let exe = dir.join("driver");
        let built = support::vesper()
            .arg("build")
            .arg(&dir)
            .arg("-o")
            .arg(&exe)
            .output()
            .unwrap();
        assert!(
            built.status.success(),
            "vesper build failed\n{}{}",
            String::from_utf8_lossy(&built.stdout),
            String::from_utf8_lossy(&built.stderr)
        );
        let status = Command::new(&exe).status().unwrap();
        assert_eq!(status.code(), Some(AGREE as i32), "executable");
    }
    let _ = fs::remove_dir_all(dir);
}
