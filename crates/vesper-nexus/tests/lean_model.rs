//! Differential test of the Rust and Vesper WIT tables against the Lean model
//! in `lean/NexusHandles.lean`.
//!
//! Random operation sequences (inserts, lookups and borrows of issued,
//! stale, forged and cross-tenant handles, drops, transfers, teardown, with a
//! low generation ceiling so slots retire) run on both tables and are
//! replayed through Lean's `step`. Every result must match. The Lean
//! theorems apply to the model. These runs test the two implementations.

use std::io::Write as _;
use std::path::{Path, PathBuf};
#[cfg(not(target_arch = "wasm32"))]
use vesper_nexus::table as port;
use vesper_nexus::{WitHandle, WitResourceTable, WitTableError};

const MODEL_ID: &str = "vesper.nexus.wit-handles-model/1";
const MODEL_CLAIM: &str =
    "model of the generational WIT handle table; not a proof about the Rust implementation";
const STANDARD_AXIOMS: [&str; 3] = ["propext", "Classical.choice", "Quot.sound"];
const AUDITED_THEOREMS: usize = 15;
const ERR_INVALID_OR_STALE: &str = "invalidOrStale";
const ERR_UNAUTHORIZED_TENANT: &str = "unauthorizedTenant";
const ERR_ACTIVE_BORROWS: &str = "activeBorrows";
const ERR_NO_ACTIVE_BORROW: &str = "noActiveBorrow";
const ERR_BORROW_OVERFLOW: &str = "borrowOverflow";
const ERR_TABLE_FULL: &str = "tableFull";
const ERR_GENERATION_EXHAUSTED: &str = "generationExhausted";

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../lean")
}
fn lean_source() -> String {
    std::fs::read_to_string(root().join("NexusHandles.lean")).expect("Lean model")
}

fn err_name(e: &WitTableError) -> &'static str {
    match e {
        WitTableError::InvalidOrStaleHandle(_) => ERR_INVALID_OR_STALE,
        WitTableError::UnauthorizedTenant { .. } => ERR_UNAUTHORIZED_TENANT,
        WitTableError::ResourceHasActiveBorrows { .. } => ERR_ACTIVE_BORROWS,
        WitTableError::NoActiveBorrow(_) => ERR_NO_ACTIVE_BORROW,
        WitTableError::BorrowOverflow(_) => ERR_BORROW_OVERFLOW,
        WitTableError::TableFull { .. } => ERR_TABLE_FULL,
        WitTableError::GenerationExhausted(_) => ERR_GENERATION_EXHAUSTED,
        // Host-owner bookkeeping, not part of the guest-integer model.
        WitTableError::ForeignOwner | WitTableError::StillLive(_) => "unmodelled",
    }
}

#[test]
fn lean_and_rust_vocabularies_agree() {
    let src = lean_source();
    assert!(src.contains(&format!("def modelId : String := \"{MODEL_ID}\"")));
    assert!(src.contains(MODEL_CLAIM));
    let h = WitHandle {
        idx: 0,
        generation: 0,
    };
    for e in [
        WitTableError::InvalidOrStaleHandle(h),
        WitTableError::UnauthorizedTenant { actual: 0 },
        WitTableError::ResourceHasActiveBorrows {
            idx: 0,
            active_borrows: 1,
        },
        WitTableError::NoActiveBorrow(h),
        WitTableError::BorrowOverflow(h),
        WitTableError::TableFull { capacity: 0 },
        WitTableError::GenerationExhausted(h),
    ] {
        let name = err_name(&e);
        assert!(
            src.contains(&format!("| .{name} => \"{name}\"")),
            "Lean Err lacks {name}"
        );
    }
    assert!(src.contains("def borrowMax : Nat := 4294967295"));
    for theorem in [
        "wit_handle_tenant_isolated",
        "wit_drop_own_rejects_active_borrows",
    ] {
        assert!(src.contains(&format!("theorem {theorem}")), "{theorem}");
    }
    assert_eq!(src.matches("\n#print axioms ").count(), AUDITED_THEOREMS);
    for banned in ["sorry", "admit"] {
        assert!(!src.contains(banned), "Lean model contains {banned}");
    }
    assert!(
        !src.lines().any(|l| l.trim_start().starts_with("axiom ")),
        "Lean model declares an axiom"
    );
}

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

#[derive(Clone, Copy)]
enum Action {
    Insert(u64),
    Lookup,
    Begin,
    End,
    Drop,
    Transfer(u64),
    Reclaim,
}

#[cfg(not(target_arch = "wasm32"))]
fn native_step(
    t: &mut port::WitTable,
    issuer: u64,
    tenant: u64,
    h: WitHandle,
    action: Action,
) -> String {
    let token = port::TableToken {
        issuer,
        raw: h.to_bits(),
    };
    let owner = |t: port::TableToken| {
        assert_eq!(t.issuer, issuer);
        let h = WitHandle::from_bits(t.raw);
        format!("ok {} {}", h.idx, h.generation)
    };
    let value = |v| format!("ok {v}");
    let unit = |()| "ok".to_string();
    match action {
        Action::Insert(v) => port::wit_table_insert(t, tenant, v).map(owner),
        Action::Lookup => port::wit_table_lookup(t, tenant, &token).map(value),
        Action::Begin => port::wit_table_begin(t, tenant, &token).map(unit),
        Action::End => port::wit_table_end(t, tenant, &token).map(unit),
        Action::Drop => port::wit_table_drop(t, tenant, &token).map(value),
        Action::Transfer(to) => port::wit_table_transfer(t, tenant, &token, to).map(owner),
        Action::Reclaim => port::wit_table_reclaim(t, tenant).map(|v| value(v.len() as u64)),
    }
    .unwrap_or_else(|status| {
        let name = match status {
            port::TABLE_STATUS_INVALID_HANDLE => ERR_INVALID_OR_STALE,
            port::TABLE_STATUS_UNAUTHORIZED => ERR_UNAUTHORIZED_TENANT,
            port::TABLE_STATUS_ACTIVE_BORROWS => ERR_ACTIVE_BORROWS,
            port::TABLE_STATUS_NO_ACTIVE_BORROW => ERR_NO_ACTIVE_BORROW,
            port::TABLE_STATUS_BORROW_OVERFLOW => ERR_BORROW_OVERFLOW,
            port::TABLE_STATUS_FULL => ERR_TABLE_FULL,
            port::TABLE_STATUS_GENERATION_EXHAUSTED => ERR_GENERATION_EXHAUSTED,
            _ => panic!("unexpected native table status {status}"),
        };
        format!("err {name}")
    })
}

/// Run one random sequence on both tables, returning the Lean input
/// lines and the expected (Rust) output lines.
fn record(seed: u64, steps: usize, input: &mut String, expected: &mut Vec<String>) {
    const CAP: u32 = 6;
    const MAX_GEN: u32 = 4;
    let mut rng = Rng(seed);
    let mut t = WitResourceTable::<u64>::with_generation_limit(CAP, MAX_GEN);
    #[cfg(not(target_arch = "wasm32"))]
    let mut native = port::wit_table(seed, CAP.into(), MAX_GEN).unwrap();
    let mut issued: Vec<WitHandle> = Vec::new();
    input.push_str(&format!("init {CAP} {MAX_GEN}\n"));
    expected.push("ok".into());
    let render_unit = |r: Result<(), WitTableError>| match r {
        Ok(()) => "ok".to_string(),
        Err(e) => format!("err {}", err_name(&e)),
    };
    for step in 0..steps {
        let tenant = rng.below(3);
        let h = if !issued.is_empty() && rng.below(4) != 0 {
            let h = issued[rng.below(issued.len() as u64) as usize];
            match rng.below(5) {
                0 => WitHandle {
                    generation: h.generation + 1,
                    ..h
                },
                1 => WitHandle {
                    idx: h.idx + 1,
                    ..h
                },
                _ => h,
            }
        } else {
            WitHandle {
                idx: rng.below(8) as u32,
                generation: rng.below(6) as u32,
            }
        };
        let hs = format!("{} {}", h.idx, h.generation);
        let action = match rng.below(10) {
            0..=2 => Action::Insert(step as u64),
            3 => Action::Lookup,
            4 | 5 => Action::Begin,
            6 => Action::End,
            7 => Action::Drop,
            8 => Action::Transfer(rng.below(3)),
            _ if rng.below(4) == 0 => Action::Reclaim,
            _ => Action::Lookup,
        };
        let (line, out) = match action {
            Action::Insert(v) => {
                let out = match t.insert_own(tenant, v) {
                    Ok(own) => {
                        let h = t.lower_to_guest(own);
                        issued.push(h);
                        format!("ok {} {}", h.idx, h.generation)
                    }
                    Err((_, e)) => format!("err {}", err_name(&e)),
                };
                (format!("insert {tenant} {v}"), out)
            }
            Action::Lookup => (
                format!("lookup {tenant} {hs}"),
                match t.lookup(tenant, h) {
                    Ok(v) => format!("ok {v}"),
                    Err(e) => format!("err {}", err_name(&e)),
                },
            ),
            Action::Begin => (
                format!("borrow {tenant} {hs}"),
                render_unit(t.begin_borrow_raw(tenant, h)),
            ),
            Action::End => (
                format!("unborrow {tenant} {hs}"),
                render_unit(t.end_borrow_raw(tenant, h)),
            ),
            Action::Drop => (
                format!("drop {tenant} {hs}"),
                match t.drop_own_raw(tenant, h) {
                    Ok(v) => format!("ok {v}"),
                    Err(e) => format!("err {}", err_name(&e)),
                },
            ),
            Action::Transfer(to) => (
                format!("transfer {tenant} {hs} {to}"),
                match t.transfer_raw(tenant, h, to) {
                    Ok(h) => {
                        issued.push(h);
                        format!("ok {} {}", h.idx, h.generation)
                    }
                    Err(e) => format!("err {}", err_name(&e)),
                },
            ),
            Action::Reclaim => (
                format!("reclaim {tenant}"),
                format!("ok {}", t.reclaim_tenant(tenant, |_| {})),
            ),
        };
        #[cfg(not(target_arch = "wasm32"))]
        {
            assert_eq!(
                native_step(&mut native, seed, tenant, h, action),
                out,
                "{line}"
            );
            let counts = port::wit_table_counts(&native);
            assert_eq!(counts.live, t.live_count() as u64);
            assert_eq!(counts.retired, u64::from(t.retired_slots()));
        }
        input.push_str(&line);
        input.push('\n');
        expected.push(out);
    }
}

/// `dir` plus the toolchain's own library directory.
fn lean_path(lean: &str, dir: &Path) -> std::ffi::OsString {
    let mut paths = vec![dir.to_path_buf()];
    if let Ok(out) = std::process::Command::new(lean)
        .arg("--print-libdir")
        .output()
        && out.status.success()
    {
        let lib = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if !lib.is_empty() {
            paths.push(PathBuf::from(lib));
        }
    }
    std::env::join_paths(paths).expect("LEAN_PATH")
}

fn run_lean(lean: &str, input: &str) -> (String, Vec<String>) {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("vesper-nexus-{}-{nanos}", std::process::id()));
    std::fs::create_dir(&dir).expect("private Lean output directory");
    struct Cleanup(PathBuf);
    impl Drop for Cleanup {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let _cleanup = Cleanup(dir.clone());
    let compiled = std::process::Command::new(lean)
        .current_dir(root())
        .arg("-o")
        .arg(dir.join("NexusHandles.olean"))
        .arg("NexusHandles.lean")
        .output()
        .expect("spawn Lean");
    let report = String::from_utf8(compiled.stdout).expect("UTF-8");
    let stderr = String::from_utf8_lossy(&compiled.stderr);
    assert!(
        compiled.status.success(),
        "Lean model failed: {}\n{report}\n{stderr}",
        compiled.status
    );
    let mut audited = 0;
    for line in report.lines() {
        if line.ends_with("does not depend on any axioms") {
            audited += 1;
            continue;
        }
        let axioms = line
            .split_once(" depends on axioms: [")
            .and_then(|(_, rest)| rest.strip_suffix(']'))
            .unwrap_or_else(|| panic!("unexpected Lean output: {line}"));
        for axiom in axioms.split(", ") {
            assert!(
                STANDARD_AXIOMS.contains(&axiom),
                "unapproved axiom {axiom} in {line}"
            );
        }
        audited += 1;
    }
    assert_eq!(audited, AUDITED_THEOREMS, "axiom report lines");

    let mut child = std::process::Command::new(lean)
        .env("LEAN_PATH", lean_path(lean, &dir))
        .arg("--run")
        .arg(root().join("NexusHandles/Fixture.lean"))
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .expect("spawn Lean");
    let mut stdin = child.stdin.take().expect("stdin");
    let owned = input.to_string();
    let writer = std::thread::spawn(move || stdin.write_all(owned.as_bytes()));
    let output = child.wait_with_output().expect("wait for Lean");
    writer.join().expect("writer").expect("write stdin");
    let stdout = String::from_utf8(output.stdout).expect("UTF-8");
    assert!(
        output.status.success(),
        "Lean fixture failed: {}\n{stdout}\n{}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
    let mut lines = stdout.lines().map(str::to_string);
    let header = lines.next().expect("header");
    (header, lines.collect())
}

#[test]
fn rust_sequences_cover_every_outcome() {
    let (mut input, mut expected) = (String::new(), Vec::new());
    for seed in 1..=8 {
        record(0x5eed_0000 + seed, 600, &mut input, &mut expected);
    }
    for name in [
        ERR_INVALID_OR_STALE,
        ERR_UNAUTHORIZED_TENANT,
        ERR_ACTIVE_BORROWS,
        ERR_NO_ACTIVE_BORROW,
        ERR_TABLE_FULL,
        ERR_GENERATION_EXHAUSTED,
    ] {
        assert!(
            expected.iter().any(|l| l == &format!("err {name}")),
            "no {name} outcome"
        );
    }
    assert!(
        expected
            .iter()
            .any(|l| l.starts_with("ok ") && l.split(' ').count() == 3)
    );
}

/// The same sequences through the executable Lean model. Requires `VESPER_LEAN`.
#[test]
fn lean_model_matches_rust_table() {
    let Ok(lean) = std::env::var("VESPER_LEAN") else {
        eprintln!("VESPER_LEAN unset; Lean executable-model differential skipped");
        return;
    };
    let (mut input, mut expected) = (String::new(), Vec::new());
    for seed in 1..=8 {
        record(0x5eed_0000 + seed, 600, &mut input, &mut expected);
    }
    input.push_str("bogus line\n");
    expected.push("unknown".into());
    let (header, lines) = run_lean(&lean, &input);
    assert_eq!(header, format!("{MODEL_ID} | {MODEL_CLAIM}"));
    assert_eq!(lines.len(), expected.len(), "one Lean line per input line");
    let inputs: Vec<&str> = input.lines().collect();
    for (i, (got, want)) in lines.iter().zip(&expected).enumerate() {
        assert_eq!(got, want, "line {i}: {}", inputs[i]);
    }
    eprintln!("Lean table model agreed on {} operations", lines.len());
}
