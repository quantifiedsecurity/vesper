//! A runtime function may write caller state and return a ghost value (#8176,
//! manuscript 3.4 and 4.6), and ghost values may share a module with source
//! contracts. `vesper run` prints what the erased program computes, and the
//! ghost rules still reject what they rejected.
mod support;
use std::{
    fs,
    path::PathBuf,
    process::Output,
    sync::atomic::{AtomicU64, Ordering},
};

static NEXT: AtomicU64 = AtomicU64::new(0);

/// The ghost diagnostic of ghost code that changes state or leaks to runtime.
const GHOST: &str = "E1597";

/// Ghost permission and receipt, and the function that spends one to stage a
/// packet: it writes `stats` and returns only the receipt.
const STAGE: &str = "ghost linear struct Perm {}
ghost linear struct Receipt {}
struct Stats { n: u64 }
fn stage(inout stats: Stats, ghost sink perm: Perm) -> ghost Receipt {
    let ghost Perm {} = perm;
    stats.n = wrapping_add(stats.n, 1);
    ghost Receipt {}
}
";

fn vesper(command: &str, source: &str) -> Output {
    let dir: PathBuf = std::env::temp_dir().join(format!(
        "vesper-ghost-state-return-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("main.ves");
    fs::write(&path, source).unwrap();
    let out = support::vesper().arg(command).arg(&path).output().unwrap();
    let _ = fs::remove_dir_all(&dir);
    out
}

/// `vesper run` of `source`: its trimmed stdout.
fn run(source: &str) -> String {
    let out = vesper("run", source);
    assert!(
        out.status.success(),
        "{source}\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

/// Whether `vesper check` rejects `source` with `code`.
fn rejects(source: &str, code: &str) -> bool {
    let out = vesper("check", source);
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    !out.status.success() && text.contains(code)
}

#[test]
fn the_write_runs_and_the_receipt_is_erased() {
    let source = format!(
        "{STAGE}fn main() -> u64 {{
    let mut s = Stats {{ n: 1 }};
    let ghost Receipt {{}} = stage(inout s, ghost Perm {{}});
    let ghost Receipt {{}} = stage(inout s, ghost Perm {{}});
    s.n
}}
"
    );
    assert_eq!(run(&source), "3");
}

#[test]
fn ghost_values_and_contracts_share_a_module() {
    let source = format!(
        "{STAGE}fn budget(count: {{ c: u64 | c <= 32 }}) -> {{ b: u64 | b <= 2048 }} {{
    wrapping_mul(count, 64)
}}
fn main() -> u64 {{
    let mut s = Stats {{ n: 1 }};
    let ghost Receipt {{}} = stage(inout s, ghost Perm {{}});
    wrapping_add(budget(32), s.n)
}}
"
    );
    assert_eq!(run(&source), "2050");
}

#[test]
fn a_refined_argument_that_may_exceed_its_bound_is_still_rejected() {
    let source = format!(
        "{STAGE}fn budget(count: {{ c: u64 | c <= 32 }}) -> u64 {{ count }}
fn main() -> u64 {{
    let mut s = Stats {{ n: 1 }};
    let ghost Receipt {{}} = stage(inout s, ghost Perm {{}});
    budget(33)
}}
"
    );
    assert!(rejects(&source, "E1599"));
}

#[test]
fn ghost_code_still_cannot_call_a_function_that_writes_state() {
    let source = format!(
        "{STAGE}fn main() -> u64 {{
    let mut s = Stats {{ n: 1 }};
    let r = ghost {{ stage(inout s, ghost Perm {{}}) }};
    s.n
}}
"
    );
    assert!(rejects(&source, GHOST));
}

#[test]
fn a_permission_is_still_spent_once() {
    let source = format!(
        "{STAGE}fn main() -> u64 {{
    let mut s = Stats {{ n: 1 }};
    let ghost p = Perm {{}};
    let ghost Receipt {{}} = stage(inout s, ghost p);
    let ghost Receipt {{}} = stage(inout s, ghost p);
    s.n
}}
"
    );
    assert!(rejects(&source, "E0303"));
}

#[test]
fn a_linear_receipt_cannot_be_dropped() {
    let source = format!(
        "{STAGE}fn main() -> u64 {{
    let mut s = Stats {{ n: 1 }};
    stage(inout s, ghost Perm {{}});
    s.n
}}
"
    );
    assert!(!vesper("check", &source).status.success());
}

#[test]
fn a_ghost_statement_still_owes_the_contracts_of_the_calls_in_it() {
    let source = format!(
        "{STAGE}fn budget(count: {{ c: u64 | c <= 32 }}) -> u64 {{ count }}
fn main() -> u64 {{
    let ghost x = budget(33);
    0
}}
"
    );
    assert!(!vesper("check", &source).status.success());
}

#[test]
fn a_refined_ghost_binding_still_owes_its_predicate() {
    let source = format!(
        "{STAGE}fn main() -> u64 {{
    let ghost x: {{ v: u64 | v <= 32 }} = 33;
    0
}}
"
    );
    assert!(!vesper("check", &source).status.success());
}

#[test]
fn a_refined_local_inside_a_ghost_block_still_owes_its_predicate() {
    let source = format!(
        "{STAGE}fn main() -> u64 {{
    ghost {{ let x: {{ v: u64 | v <= 32 }} = 33; }};
    0
}}
"
    );
    assert!(!vesper("check", &source).status.success());
}

#[test]
fn a_refined_ghost_binding_of_a_runtime_call_is_not_proved_away() {
    let source = "ghost struct Mark {}
struct Stats { n: u64 }
fn stage(inout stats: Stats) -> ghost Mark {
    stats.n = wrapping_add(stats.n, 1);
    ghost Mark {}
}
fn main() -> u64 {
    let mut s = Stats { n: 1 };
    let ghost m: { v: Mark | true } = stage(inout s);
    s.n
}
";
    assert!(!vesper("check", source).status.success());
}

#[test]
fn a_ghost_result_cannot_be_observed_by_runtime_code() {
    let source = "struct Stats { n: u64 }
fn next(inout stats: Stats) -> ghost u64 {
    stats.n = wrapping_add(stats.n, 1);
    stats.n
}
fn main() -> bool {
    let mut s = Stats { n: 1 };
    next(inout s) == next(inout s)
}
";
    assert!(!vesper("check", source).status.success());
}

#[test]
fn a_ghost_return_cannot_skip_the_runtime_writes_of_its_function() {
    let source = "struct Stats { n: u64 }
fn stage(inout stats: Stats) -> ghost u64 {
    ghost { return 0; };
    stats.n = 7;
    0
}
fn main() -> u64 {
    let mut s = Stats { n: 1 };
    stage(inout s);
    s.n
}
";
    assert!(!vesper("check", source).status.success());
}

/// The ghost-returning stage function with a strong `~>` update on its
/// statistics, called from a program that also uses a refined argument.
fn staged_with_update(bump: u64, budget: u64) -> String {
    format!(
        "ghost linear struct Perm {{}}
ghost linear struct Receipt {{}}
struct Stats {{ slot: u32, n: u64 }}
fn cap(c: {{ c: u64 | c <= 32 }}) -> {{ b: u64 | b <= 2048 }} {{ wrapping_mul(c, 64) }}
fn stage(
    inout stats: Stats ~> {{ t: Stats | t.slot == stats.slot && t.n == stats.n +% 1 }},
    ghost sink perm: Perm
) -> ghost Receipt {{
    let ghost Perm {{}} = perm;
    stats.n = wrapping_add(stats.n, {bump});
    ghost Receipt {{}}
}}
fn main() -> u64 {{
    let mut s = Stats {{ slot: 7, n: 41 }};
    let ghost Receipt {{}} = stage(inout s, ghost Perm {{}});
    wrapping_add(cap({budget}), s.n)
}}
"
    )
}

#[test]
fn a_ghost_returning_function_proves_its_strong_update() {
    assert_eq!(run(&staged_with_update(1, 32)), "2090");
}

#[test]
fn a_ghost_returning_function_cannot_break_its_strong_update() {
    assert!(rejects(&staged_with_update(2, 32), "E1599"));
}

#[test]
fn a_refined_argument_is_still_checked_beside_a_ghost_return() {
    assert!(rejects(&staged_with_update(1, 33), "E1599"));
}

#[test]
fn a_local_callable_shadowing_the_stage_function_is_not_the_stage_function() {
    let source = format!(
        "{STAGE}fn main() -> u64 {{
    let mut s = Stats {{ n: 1 }};
    let stage = |x: u64| -> u64 {{ x }};
    let ghost Receipt {{}} = stage(inout s, ghost Perm {{}});
    s.n
}}
"
    );
    assert!(rejects(&source, GHOST));
}
