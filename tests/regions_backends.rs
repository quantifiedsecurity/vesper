//! Source Strata regions on every backend (design §15, wave eight lane 8):
//! the evaluator, the native JIT and AOT executables built with `vesper
//! build` agree on region programs with aggregate payloads, on the bytes a
//! region charges (`vesper.region.accounting/1`) and on run-time faults;
//! escape attempts are rejected with the existing diagnostics; and the Lean
//! model of the region rules (`lean/StrataRegions.lean`) checks.
//!
//! The Lean theorems are about the model of the rules, not about the Rust
//! checker or the backends; the backend agreement here is tested on these
//! programs only.
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use vesper::{check, native, parser, runtime::Runtime};

const REGION_FAULT_STATUS: i32 = 70;

/// Accepted programs and the value of `main` (below 256, so that an
/// executable's exit status carries it).
const PROGRAMS: &[(&str, &str, &str)] = &[
    (
        "aggregates",
        include_str!("fixtures/regions/aggregates.ves"),
        "39",
    ),
    (
        "accounting",
        include_str!("fixtures/regions/accounting.ves"),
        "56",
    ),
    (
        "linear_take",
        include_str!("fixtures/regions/linear_take.ves"),
        "8",
    ),
    (
        "commit_reclaim",
        include_str!("fixtures/regions/commit_reclaim.ves"),
        "17",
    ),
    (
        "recursion",
        include_str!("fixtures/regions/recursion.ves"),
        "165",
    ),
    (
        "nested_functions",
        include_str!("fixtures/regions/nested_functions.ves"),
        "32",
    ),
    (
        "scalars",
        "fn main() -> i64 {
    region outer {
        let x = outer.box(2.5);
        let flag = outer.box(true);
        let small: RegionBox[outer, u8] = outer.box(200);
        region inner(512) {
            let y = inner.box(10);
            if outer.get(flag) && outer.get(x) > 2.0 && outer.get(small) == 200 {
                inner.get(y)
            } else {
                0
            }
        }
    }
}
",
        "10",
    ),
    (
        "generic",
        "fn count[T: mod copy](x: T) -> u64 {
    region r {
        let _ = r.box(x);
        r.used()
    }
}

fn main() -> u64 {
    let a: Option[(i64, i64)] = Option::Some((1, 2));
    let b: Option[i64] = Option::None;
    wrapping_add(count(a), count(b))
}
",
        "40",
    ),
    (
        // Region parameters with region arguments at the calls: each
        // renaming is a specialized clone, so every backend sees ordinary
        // region rows.
        "region_arguments",
        "copy struct Pair {
    left: i64,
    right: i64,
}

fn make[r: Region](l: i64, k: i64) -> RegionBox[r, Pair] {
    r.box(Pair { left: l, right: k })
}

fn sum[r: Region](bx: RegionBox[r, Pair]) -> i64 {
    let p = r.get(bx);
    p.left +% p.right
}

fn twice[r: Region](l: i64) -> i64 {
    let made = make(l, l);
    sum(made)
}

fn swap[r: Region, s: Region](cell: RegionBox[r, i64]) -> RegionBox[s, i64] {
    s.box(r.get(cell))
}

fn main() -> i64 {
    region a(4096) {
        let x = make[a: Region](20, 1);
        region b(64) {
            let y = make[b: Region](10, 11);
            let z = swap[a: Region, b: Region](a.box(7));
            sum[a: Region](x) +% sum[b: Region](y) +% twice[b: Region](1) +% b.get(z)
        }
    }
}
",
        "51",
    ),
    ("region_storage", include_str!("regions/storage.ves"), "42"),
    (
        "unique_collections",
        include_str!("regions/unique.ves"),
        "42",
    ),
    ("slot_reuse", include_str!("regions/slots.ves"), "42"),
    ("cycle", include_str!("regions/cycle.ves"), "42"),
    ("partial", include_str!("regions/partial.ves"), "42"),
    ("first", include_str!("regions/first.ves"), "42"),
    ("nested", include_str!("regions/nested.ves"), "42"),
    ("captured", include_str!("regions/captured.ves"), "42"),
    ("explicit", include_str!("regions/explicit.ves"), "42"),
    ("growth", include_str!("regions/growth.ves"), "42"),
    ("consumed", include_str!("regions/consumed.ves"), "42"),
    ("nested_take", include_str!("regions/nested_take.ves"), "42"),
    ("reuse", include_str!("regions/reuse.ves"), "42"),
    ("wide", include_str!("regions/wide.ves"), "42"),
    ("churn", include_str!("regions/churn.ves"), "42"),
    ("weighted", include_str!("regions/weighted.ves"), "42"),
    ("repeated", include_str!("regions/repeated.ves"), "42"),
    ("balanced", include_str!("regions/balanced.ves"), "42"),
    ("identity", include_str!("regions/identity.ves"), "42"),
    (
        "generic_copy",
        include_str!("regions/generic_copy.ves"),
        "42",
    ),
];

/// Programs the checker accepts that fault at run time, with the fault text
/// every backend reports.
const STALE: &str = "region handle is stale";
const BOUND_EXHAUSTED: &str = "region bound exhausted";
const FAULTS: [(&str, &str, &str); 11] = [
    (
        "loop_bound",
        include_str!("regions/loop_bound.ves"),
        BOUND_EXHAUSTED,
    ),
    (
        "stale_growth",
        include_str!("regions/stale_growth.ves"),
        STALE,
    ),
    (
        "stale_capture",
        include_str!("regions/stale_capture.ves"),
        STALE,
    ),
    ("stale_key", include_str!("regions/stale_key.ves"), STALE),
    (
        "retired_alias",
        "fn main() -> i64 { region r { let s = r.slots(1, 2); let old = r.at(s, 0u64);
         let _ = r.remove(s, r.key(s, 0u64)); let _ = r.insert(s, 0u64, 3); r.get(old) } }",
        STALE,
    ),
    (
        "retired_key",
        "fn main() -> i64 { region r { let s = r.slots(1, 2); let old = r.key(s, 0u64);
         let _ = r.remove(s, old); let _ = r.insert(s, 0u64, 3); r.get(r.lookup(s, old)) } }",
        STALE,
    ),
    (
        "other_arena",
        "fn main() -> i64 { region r { let s = r.slots(1, 2); let other = r.slots(3, 4);
         r.remove(other, r.key(s, 1u64)) } }",
        STALE,
    ),
    (
        "occupied",
        "fn main() -> i64 { region r { let s = r.slots(1); let _ = r.insert(s, 0u64, 3); 0 } }",
        STALE,
    ),
    (
        "vacant",
        "fn main() -> i64 { region r { let s = r.slots(1); let _ = r.remove(s, r.key(s, 0u64)); let _ = r.at(s, 0u64); 0 } }",
        STALE,
    ),
    (
        "fault_bound",
        include_str!("fixtures/regions/fault_bound.ves"),
        BOUND_EXHAUSTED,
    ),
    (
        "bounds",
        "fn main() -> i64 { region r { let c = r.slice(1, 2); r.get(r.at(c, 2u64)) } }",
        "region handle does not belong to this region",
    ),
];

/// Escape and branding attempts and the diagnostic each one gets.
const REJECTED: [(&str, &str); 10] = [
    (include_str!("regions/reject_live.ves"), "E0795"),
    (include_str!("regions/reject_capture.ves"), "E0799"),
    (include_str!("regions/reject_repeated.ves"), "E0799"),
    (include_str!("fixtures/regions/fault_stale.ves"), "E0796"),
    (
        // The same rejection inside a clone specialized by a region argument.
        "fn stale[r: Region]() -> i64 {
    let m = r.checkpoint();
    let (b, _) = (r.box(2), 0);
    r.rewind(sink m);
    r.get(b)
}

fn main() -> i64 {
    region a(256) {
        stale[a: Region]()
    }
}
",
        "E0796",
    ),
    (
        include_str!("fixtures/regions/reject_escape_struct.ves"),
        "E0791",
    ),
    (
        include_str!("fixtures/regions/reject_escape_closure.ves"),
        "E0791",
    ),
    (
        include_str!("fixtures/regions/reject_cross_region.ves"),
        "E0792",
    ),
    (
        include_str!("fixtures/regions/reject_use_after_rewind.ves"),
        "E0796",
    ),
    (
        include_str!("fixtures/regions/reject_signature.ves"),
        "E0797",
    ),
];

fn checked(source: &str) -> check::Checked {
    let p = parser::parse(source);
    assert!(p.diagnostics.is_empty(), "parse: {:?}", p.diagnostics);
    check::check(&p.module)
}

fn accepted(name: &str, source: &str) -> check::World {
    let c = checked(source);
    assert!(c.diagnostics.is_empty(), "{name}: {:#?}", c.diagnostics);
    c.world
}

struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "vesper-regions-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Whether this host links executables the way `vesper build` does (a C
/// compiler driver named `cc` on a Unix host).
fn links_executables() -> bool {
    cfg!(unix)
        && Command::new("cc")
            .arg("--version")
            .output()
            .is_ok_and(|o| o.status.success())
}

/// Builds `source` with the CLI and runs it: `(exit status, stderr)`.
fn executable(name: &str, source: &str) -> (Option<i32>, String) {
    let temp = Temp::new();
    let file = temp.0.join(format!("{name}.ves"));
    std::fs::write(&file, source).unwrap();
    let exe = temp.0.join(name);
    let built = Command::new(env!("CARGO_BIN_EXE_vesper"))
        .arg("build")
        .arg(&file)
        .arg("-o")
        .arg(&exe)
        .output()
        .unwrap();
    assert!(
        built.status.success(),
        "{name}: vesper build failed\n{}{}",
        String::from_utf8_lossy(&built.stdout),
        String::from_utf8_lossy(&built.stderr)
    );
    let run = Command::new(&exe).output().unwrap();
    (
        run.status.code(),
        String::from_utf8_lossy(&run.stderr).into_owned(),
    )
}

#[test]
fn evaluator_jit_and_executables_agree() {
    let link = links_executables();
    if !link {
        eprintln!("no Unix C compiler driver: executables skipped");
    }
    for &(name, source, expected) in PROGRAMS {
        let world = accepted(name, source);
        for optimize in [false, true] {
            let mut runtime = Runtime::new(&world);
            runtime.optimize = optimize;
            let evaluated = runtime
                .run("main", vec![])
                .unwrap_or_else(|e| panic!("{name} (optimize={optimize}): {e}"))
                .to_string();
            let (opened, closed, open) = runtime.region_counts();
            assert_eq!(
                (opened, open),
                (closed, 0),
                "{name}: evaluator regions closed (optimize={optimize})"
            );
            assert_eq!(
                evaluated, expected,
                "{name}: evaluator (optimize={optimize})"
            );
        }
        let jit = native::jit(&world, "main")
            .unwrap_or_else(|e| panic!("{name}: {e}"))
            .to_string();
        assert_eq!(jit, expected, "{name}: JIT");
        let unoptimized = native::jit_with_options(&world, "main", false)
            .unwrap_or_else(|e| panic!("{name}: {e}"))
            .to_string();
        assert_eq!(unoptimized, expected, "{name}: unoptimized JIT");
        if link {
            let (status, stderr) = executable(name, source);
            assert_eq!(
                status.map(|s| s.to_string()).as_deref(),
                Some(expected),
                "{name}: executable ({stderr})"
            );
        }
    }
}

#[test]
fn non_resuming_exit_checks_suspended_regions() {
    // The front end rejects this program. Exercise the independent runtime
    // backstop by sending the typed world directly to all three backends.
    let c = checked(include_str!("regions/abandoned.ves"));
    assert!(c.diagnostics.iter().any(|d| d.code == "E0402"));
    const LIVE: &str = "linear region payload";
    let mut runtime = Runtime::new(&c.world);
    runtime.optimize = false;
    let eval = runtime.run("main", vec![]).unwrap_err();
    assert!(eval.contains(LIVE), "{eval}");
    // Optimized IR independently rejects the live linear place (E0410).
    assert!(native::jit(&c.world, "main").unwrap_err().contains("E0410"));
    let jit = native::jit_with_options(&c.world, "main", false).unwrap_err();
    assert!(jit.contains(LIVE), "{jit}");
    if links_executables() {
        let (bytes, _) = native::object_with_options(&c.world, "main", None, false).unwrap();
        let temp = Temp::new();
        let obj = temp.0.join("aborted.o");
        let exe = temp.0.join("aborted");
        std::fs::write(&obj, bytes).unwrap();
        assert!(
            Command::new("cc")
                .arg(obj)
                .arg("-o")
                .arg(&exe)
                .status()
                .unwrap()
                .success()
        );
        let run = Command::new(exe).output().unwrap();
        assert_eq!(run.status.code(), Some(REGION_FAULT_STATUS));
        assert!(String::from_utf8_lossy(&run.stderr).contains(LIVE));
    }
}

#[test]
fn run_time_faults_agree() {
    let link = links_executables();
    for (name, source, fault) in FAULTS {
        let world = accepted(name, source);
        let e = Runtime::new(&world).run("main", vec![]).unwrap_err();
        assert!(e.contains(fault), "{name}: evaluator: {e}");
        let n = native::jit(&world, "main").unwrap_err();
        assert!(
            n.contains(&format!("native region fault: {fault}")),
            "{name}: JIT: {n}"
        );
        if link {
            let (status, stderr) = executable(name, source);
            assert_eq!(
                status,
                Some(REGION_FAULT_STATUS),
                "{name}: executable status"
            );
            assert!(
                stderr.contains(&format!("vesper: native region fault: {fault}")),
                "{name}: executable stderr: {stderr}"
            );
        }
    }
}

#[test]
fn escape_attempts_keep_their_diagnostics() {
    for (source, code) in REJECTED {
        let c = checked(source);
        assert!(
            c.diagnostics.iter().any(|d| d.code == code),
            "expected {code} for\n{source}\ngot {:#?}",
            c.diagnostics
        );
    }
}

#[test]
fn object_output_defines_the_runtime_once_and_imports_only_libc() {
    let world = accepted("aggregates", PROGRAMS[0].1);
    let (bytes, clif) = native::object(&world, "main").unwrap();
    let text = String::from_utf8_lossy(&bytes);
    for name in [
        "vesper_region_open",
        "vesper_region_alloc",
        "vesper_region_rewind",
        "malloc",
        "memset",
        "exit",
    ] {
        assert!(text.contains(name), "object names {name}");
    }
    // The Rust JIT runtime is not part of the object.
    assert!(!text.contains("native_runtime"));
    assert!(clif.contains("call "), "lowered through runtime calls");
}

#[test]
fn freestanding_targets_reject_the_hosted_runtime() {
    let world = accepted("aggregates", PROGRAMS[0].1);
    if let Err(e) = native::object_for_target(&world, "main", Some("aarch64-unknown-none-elf")) {
        assert!(e.contains("freestanding"), "typed error: {e}");
    } else {
        panic!("a freestanding object with the hosted region runtime was produced");
    }
}

#[test]
fn rewind_drops_the_evaluator_values_it_discards() {
    use std::rc::Rc;
    use vesper::regions::store::Regions;
    let payload = Rc::new(());
    let mut regions: Regions<Rc<()>> = Regions::default();
    regions.open(1, 1024).unwrap();
    let keep = regions.alloc(1, 8, Some(payload.clone())).unwrap();
    let mark = regions.checkpoint(1).unwrap();
    for _ in 0..4 {
        regions.alloc(1, 8, Some(payload.clone())).unwrap();
    }
    assert_eq!(Rc::strong_count(&payload), 6);
    regions.rewind(1, mark).unwrap();
    assert_eq!(Rc::strong_count(&payload), 2, "discarded values dropped");
    assert_eq!(regions.used(1).unwrap(), 8);
    assert!(regions.get(1, keep).is_ok());
    regions.close(1).unwrap();
    assert_eq!(Rc::strong_count(&payload), 1);
}

#[test]
fn failed_linear_rewind_is_atomic_and_close_detects_abandonment() {
    use vesper::regions::store::{RegionFault, Regions};
    let mut storage = Regions::default();
    storage.open(1, 64).unwrap();
    let m = storage.checkpoint(1).unwrap();
    let item = storage.alloc_payload(1, 8, Some(42), true).unwrap();
    assert_eq!(storage.rewind(1, m), Err(RegionFault::LinearLive(1)));
    assert_eq!(storage.used(1), Ok(8));
    assert_eq!(storage.take(1, item), Ok(Some(42)));
    storage.rewind(1, m).unwrap();
    assert_eq!(storage.used(1), Ok(0));
    storage.alloc_payload(1, 8, Some(1), true).unwrap();
    assert_eq!(storage.close(1), Err(RegionFault::LinearLive(1)));
    use vesper::regions::native_runtime as jit;
    let id = jit::vesper_region_open(64);
    jit::vesper_region_alloc_linear(id, 8);
    assert_eq!(jit::finish(), Err(RegionFault::LinearLive(1)));
    assert_eq!(jit::finish(), Ok(()));
}
