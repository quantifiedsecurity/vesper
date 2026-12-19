//! Index typestate (§4.5, #8152): `inout s: T[@a, @n] ~> T[@a, @(n + 1)]`. The
//! checker follows the index state of each local through straight-line calls
//! (`index_typestate.ves`), reports E1597 where a call finds a local in the
//! wrong state, and erases the indices for the later passes, so an accepted
//! program also runs. A shape the walk does not model declines.
mod support;
use serde_json::Value;
use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
};

static NEXT: AtomicU64 = AtomicU64::new(0);

/// The diagnostic of an index that does not match.
const INDEX: &str = "E1597";

/// A scratch file holding the program, removed on drop.
struct Source {
    dir: PathBuf,
    path: PathBuf,
}

impl Source {
    fn new(source: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "vesper-chapter4-index-typestate-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("main.ves");
        fs::write(&path, source).unwrap();
        Self { dir, path }
    }

    /// `vesper check --json`: whether it accepted, and the diagnostic codes.
    fn codes(&self) -> (bool, Vec<String>) {
        let out = support::vesper()
            .arg("check")
            .arg(&self.path)
            .arg("--json")
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&out.stdout);
        let rows: Vec<Value> = if stdout.trim().is_empty() {
            vec![]
        } else {
            serde_json::from_str(stdout.trim()).unwrap_or_default()
        };
        let codes = rows
            .iter()
            .map(|row| row["code"].as_str().unwrap_or_default().to_owned())
            .collect();
        (out.status.success(), codes)
    }
}

impl Drop for Source {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

/// The type, its advancing function and a plain function that needs state 2.
const PRELUDE: &str = "struct Stats[@slot: u32, @n: u32] { pkts: u64 }
fn bump[@slot: u32, @n: u32](inout s: Stats[@slot, @n] ~> Stats[@slot, @(n + 1)]) {
    s.pkts = s.pkts +% 1;
}
fn keep[@slot: u32, @n: u32](inout s: Stats[@slot, @n]) { s.pkts = s.pkts +% 100; }
fn at_two(inout s: Stats[@7, @2]) { s.pkts = s.pkts +% 10; }
";

fn program(body: &str) -> String {
    format!(
        "{PRELUDE}fn main() -> u64 {{\n    let mut s: Stats[@7, @0] = Stats {{ pkts: 0 }};\n{body}\n    s.pkts\n}}\n"
    )
}

fn accept(source: &str) {
    let (ok, codes) = Source::new(source).codes();
    assert!(ok && codes.is_empty(), "{source}\n{codes:?}");
}

fn reject(source: &str) {
    let (ok, codes) = Source::new(source).codes();
    assert!(
        !ok && codes.iter().any(|code| code == INDEX),
        "{source}\n{codes:?}"
    );
}

/// The program is not accepted: rejected, or outside what the walk follows.
fn not_accepted(source: &str) {
    let (ok, _) = Source::new(source).codes();
    assert!(!ok, "{source}");
}

/// The checker answers neither way: the shape is outside the walk.
fn declines(source: &str) {
    let out = support::vesper()
        .arg("check")
        .arg(&Source::new(source).path)
        .output()
        .unwrap();
    assert!(!out.status.success(), "{source}");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("declined") || stderr.contains("not yet in the Rust-free vesper"),
        "{source}\n{stderr}"
    );
}

fn runs_to(source: &str, expected: &str) {
    let source = Source::new(source);
    let out = support::vesper()
        .arg("run")
        .arg(&source.path)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), expected);
}

#[test]
fn calls_advance_the_index_state_of_a_local() {
    let chained = program(
        "    bump[@7, @0](inout s);
    bump[@7, @1](inout s);
    at_two(inout s);",
    );
    accept(&chained);
    runs_to(&chained, "12");
    // A call that does not change the index leaves the state alone.
    accept(&program(
        "    bump[@7, @0](inout s);
    keep[@7, @1](inout s);
    bump[@7, @1](inout s);
    at_two(inout s);",
    ));
}

#[test]
fn a_call_in_the_wrong_state_is_rejected() {
    reject(&program("    at_two(inout s);"));
    // The first bump left state 1, not 0.
    reject(&program(
        "    bump[@7, @0](inout s);
    bump[@7, @0](inout s);",
    ));
    // One bump short of state 2.
    reject(&program(
        "    bump[@7, @0](inout s);
    at_two(inout s);",
    ));
    // The slot index is part of the state.
    reject(&program("    bump[@8, @0](inout s);"));
}

#[test]
fn generic_functions_follow_their_own_binders() {
    let relay = format!(
        "{PRELUDE}fn relay[@slot: u32, @n: u32](inout s: Stats[@slot, @n] ~> Stats[@slot, @(n + 1)]) {{
    keep[@slot, @n](inout s);
    bump[@slot, @n](inout s);
}}
fn main() -> u64 {{
    let mut s: Stats[@7, @0] = Stats {{ pkts: 0 }};
    relay[@7, @0](inout s);
    bump[@7, @1](inout s);
    at_two(inout s);
    s.pkts
}}
"
    );
    accept(&relay);
    runs_to(&relay, "112");
    // Inside `relay` the state is `n` until its own bump.
    reject(&relay.replace(
        "    keep[@slot, @n](inout s);\n    bump",
        "    bump[@slot, @n](inout s);\n    keep[@slot, @n](inout s);\n    bump",
    ));
}

#[test]
fn locals_keep_separate_states() {
    accept(&program(
        "    let mut t: Stats[@7, @2] = Stats { pkts: 0 };
    bump[@7, @0](inout s);
    bump[@7, @1](inout s);
    at_two(inout s);
    at_two(inout t);",
    ));
    reject(&program(
        "    let mut t: Stats[@7, @1] = Stats { pkts: 0 };
    bump[@7, @0](inout s);
    at_two(inout t);",
    ));
}

#[test]
fn shapes_the_walk_does_not_follow_decline() {
    // A branch may or may not advance the state.
    declines(&program(
        "    if s.pkts == 0 {
        bump[@7, @0](inout s);
    }",
    ));
    // A closure holds the local.
    declines(&program(
        "    let f = || s.pkts;
    bump[@7, @0](inout s);",
    ));
    // A bare use of the local moves it out of the walk.
    declines(&program(
        "    let t = s;
    bump[@7, @0](inout s);",
    ));
}

#[test]
fn several_locals_may_be_passed_in_any_order() {
    accept(
        "struct Stats[@slot: u32, @n: u32] { pkts: u64 }
fn pair(inout a: Stats[@7, @1], inout b: Stats[@7, @0]) { a.pkts = b.pkts; }
fn main() -> u64 {
    let mut s: Stats[@7, @0] = Stats { pkts: 0 };
    let mut t: Stats[@7, @1] = Stats { pkts: 0 };
    pair(inout t, inout s);
    s.pkts
}
",
    );
}

#[test]
fn indices_are_validated_before_they_are_erased() {
    // 300 does not fit the `u8` binder.
    reject(
        "struct S[@n: u8] { value: u64 }
fn f(inout s: S[@300] ~> S[@301]) {}
fn main() -> u64 { 0 }
",
    );
}

#[test]
fn a_strong_update_needs_an_exclusive_parameter() {
    declines(
        "struct S[@n: u32] { value: u64 }
fn f[@n: u32](in s: S[@n] ~> S[@(n + 1)]) {}
fn main() -> u64 {
    let mut s: S[@0] = S { value: 0 };
    f[@0](in s);
    0
}
",
    );
}

const TAGGED: &str = "struct Tagged[T, @n: u32] { v: T }
fn bump[T, @n: u32](inout b: Tagged[T, @n] ~> Tagged[T, @(n + 1)]) {}
fn twice[@n: u32](inout b: Tagged[u8, @n] ~> Tagged[u8, @(n + 2)]) {
    bump[u8, @n](inout b);
    bump[u8, @(n + 1)](inout b);
}
fn size[T, @n: u32](in b: Tagged[T, @n]) -> u8 { 1 }
";

fn tagged(body: &str) -> String {
    format!(
        "{TAGGED}fn main() -> u8 {{\n    let mut b: Tagged[u8, @0] = Tagged {{ v: 5 }};\n{body}\n}}\n"
    )
}

#[test]
fn ordinary_type_arguments_stay_beside_the_indices() {
    runs_to(
        &tagged("    bump[u8, @0](inout b);\n    twice[@1](inout b);\n    size[u8, @3](in b)"),
        "1",
    );
    reject(&tagged(
        "    bump[u8, @0](inout b);\n    size[u8, @2](in b)",
    ));
    reject(&tagged(
        "    twice[@0](inout b);\n    bump[u8, @1](inout b)",
    ));
}

#[test]
fn ordinary_generics_of_a_callee_are_written_in_full() {
    // The ordinary arguments cannot be read off the states here.
    not_accepted(&tagged("    bump(inout b);\n    size[u8, @1](in b)"));
}

#[test]
fn an_update_may_not_change_an_ordinary_argument() {
    not_accepted(
        "struct Tagged[T, @n: u32] { v: T }
fn widen[@n: u32](inout b: Tagged[u8, @n] ~> Tagged[u16, @(n + 1)]) {}
fn main() -> u8 {
    let mut b: Tagged[u8, @0] = Tagged { v: 5 };
    widen[@0](inout b);
    1
}
",
    );
}

#[test]
fn methods_of_a_generic_impl_follow_the_state() {
    let program = |tail: &str| {
        format!(
            "struct Tagged[T, @n: u32] {{ v: T }}
impl[T] Tagged[T] {{
    fn bump[@n: u32](inout self: Tagged[T, @n] ~> Tagged[T, @(n + 1)]) {{}}
    fn peek[@n: u32](in self: Tagged[T, @n]) -> u8 {{ 1 }}
}}
fn at_one[T](in b: Tagged[T, @1]) -> u8 {{ 1 }}
fn main() -> u8 {{
    let mut b: Tagged[u8, @0] = Tagged {{ v: 5 }};
{tail}
}}
"
        )
    };
    runs_to(&program("    b.bump();\n    b.bump();\n    b.peek()"), "1");
    runs_to(&program("    b.bump();\n    at_one[u8](in b)"), "1");
    reject(&program(
        "    b.bump();\n    b.bump();\n    at_one[u8](in b)",
    ));
}

#[test]
fn generic_index_arguments_are_read_off_the_states() {
    let inferred = format!(
        "{PRELUDE}fn twice[@slot: u32, @n: u32](inout s: Stats[@slot, @n] ~> Stats[@slot, @(n + 2)]) {{
    bump(inout s);
    bump(inout s);
}}
fn at_three(inout s: Stats[@7, @3]) {{ s.pkts = s.pkts +% 10; }}
fn main() -> u64 {{
    let mut s: Stats[@7, @0] = Stats {{ pkts: 0 }};
    twice(inout s);
    bump(inout s);
    at_three(inout s);
    s.pkts
}}
"
    );
    accept(&inferred);
    runs_to(&inferred, "13");
    // One more bump leaves state 4.
    reject(&inferred.replace(
        "    at_three(inout s);\n    s.pkts",
        "    at_three(inout s);\n    bump(inout s);\n    at_three(inout s);\n    s.pkts",
    ));
}

#[test]
fn explicit_arguments_may_be_sums() {
    accept(&program(
        "    bump[@7, @(0 + 0)](inout s);
    bump[@7, @(0 + 1)](inout s);
    at_two(inout s);",
    ));
    reject(&program("    bump[@7, @(0 + 1)](inout s);"));
}

const JOINS: &str = "struct Stats[@slot: u32, @n: u32] { pkts: u64 }
fn bump[@slot: u32, @n: u32](inout s: Stats[@slot, @n] ~> Stats[@slot, @(n + 1)]) {
    s.pkts = s.pkts +% 1;
}
fn keep[@slot: u32, @n: u32](inout s: Stats[@slot, @n]) { s.pkts = s.pkts +% 100; }
fn at_one(inout s: Stats[@7, @1]) { s.pkts = s.pkts +% 10; }
fn at_two(inout s: Stats[@7, @2]) { s.pkts = s.pkts +% 10; }
";

fn joined(body: &str) -> String {
    format!(
        "{JOINS}fn main() -> u64 {{\n    let mut s: Stats[@7, @0] = Stats {{ pkts: 0 }};\n    let c: u64 = 1;\n{body}\n    s.pkts\n}}\n"
    )
}

#[test]
fn branches_and_loops_join_when_the_states_agree() {
    // Both arms advance once.
    let both = joined(
        "    if c == 1 {
        bump(inout s);
    } else {
        bump(inout s);
    }
    at_one(inout s);",
    );
    accept(&both);
    runs_to(&both, "11");
    // A branch that leaves the state alone.
    accept(&joined(
        "    bump(inout s);
    if c == 1 {
        keep(inout s);
    }
    at_one(inout s);",
    ));
    // A loop body that ends where it began.
    accept(&joined(
        "    for i in 0..3 {
        keep(inout s);
    }
    bump(inout s);
    at_one(inout s);",
    ));
}

#[test]
fn a_join_of_different_states_is_not_accepted() {
    // Only one arm advances, so the state after is unknown.
    not_accepted(&joined(
        "    if c == 1 {
        bump(inout s);
    }
    at_one(inout s);",
    ));
    not_accepted(&joined(
        "    if c == 1 {
        bump(inout s);
    } else {
        bump(inout s);
    }
    at_two(inout s);",
    ));
    // Each pass of the loop would find a different state.
    not_accepted(&joined(
        "    for i in 0..3 {
        bump(inout s);
    }",
    ));
}

/// Calls that other index obligations ride on.
const OBLIGATIONS: &str = "struct Stats[@slot: u32, @n: u32] { pkts: u64 }
struct Tag[@t: u32] { x: u64 }
fn at_one(inout s: Stats[@7, @1]) { s.pkts = s.pkts +% 10; }
fn pass[T, @n: u32](in x: T, inout s: Stats[@7, @n] ~> Stats[@7, @(n + 1)]) {
    s.pkts = s.pkts +% 1;
}
fn extra[@slot: u32, @n: u32, @e: u8](
    inout s: Stats[@slot, @n] ~> Stats[@slot, @(n + 1)]
) {
    s.pkts = s.pkts +% 1;
}
fn tagged[@n: u32](inout s: Stats[@7, @n] ~> Stats[@7, @(n + 1)], in t: Tag[@n]) {
    s.pkts = s.pkts +% 1;
}
fn scan() -> u64 {
    let mut t: u64 = 0;
    for i in 0..3 {
        break;
    }
    t
}
";

fn obligations(body: &str) -> String {
    format!(
        "{OBLIGATIONS}fn main() -> u64 {{\n    let mut s: Stats[@7, @0] = Stats {{ pkts: 0 }};\n{body}\n    s.pkts\n}}\n"
    )
}

#[test]
fn a_loop_elsewhere_does_not_stop_the_walk() {
    // `scan` leaves its loop early but follows no stateful local.
    let source = obligations(
        "    extra[@7, @0, @5](inout s);
    at_one(inout s);
    let n = scan();",
    );
    accept(&source);
    runs_to(&source, "11");
}

#[test]
fn ordinary_type_arguments_are_left_alone() {
    let source = obligations(
        "    pass[u64, @0](5, inout s);
    at_one(inout s);",
    );
    accept(&source);
    runs_to(&source, "11");
}

#[test]
fn written_indices_are_validated_before_they_are_erased() {
    // `@e: u8` takes no 999.
    reject(&obligations(
        "    extra[@7, @0, @999](inout s);
    at_one(inout s);",
    ));
}

#[test]
fn binders_used_by_other_indexed_types_are_not_erased() {
    // `Tag[@n]` shares the binder, so the call is not followed.
    not_accepted(&obligations(
        "    let t: Tag[@0] = Tag { x: 0 };
    tagged[@0](inout s, in t);
    at_one(inout s);",
    ));
    not_accepted(&obligations(
        "    let t: Tag[@7] = Tag { x: 0 };
    tagged[@0](inout s, in t);
    at_one(inout s);",
    ));
}

/// The type with its transitions written as methods.
const METHODS: &str = "struct Stats[@slot: u32, @n: u32] { pkts: u64 }
impl Stats {
    fn record[@slot: u32, @n: u32](inout self: Stats[@slot, @n] ~> Stats[@slot, @(n + 1)]) {
        self.pkts = self.pkts +% 1;
    }
    fn record_twice[@slot: u32, @n: u32](inout self: Stats[@slot, @n] ~> Stats[@slot, @(n + 2)]) {
        self.record();
        self.record();
    }
    fn peek[@slot: u32, @n: u32](in self: Stats[@slot, @n]) -> u64 { self.pkts }
}
fn at_two[@slot: u32](inout s: Stats[@slot, @2]) -> u64 { s.pkts }
";

fn with_methods(body: &str) -> String {
    format!(
        "{METHODS}fn main() -> u64 {{\n    let mut s: Stats[@7, @0] = Stats {{ pkts: 0 }};\n{body}\n}}\n"
    )
}

#[test]
fn method_calls_advance_the_state_of_the_receiver() {
    let source = with_methods(
        "    s.record();
    s.record();
    at_two(inout s)",
    );
    accept(&source);
    runs_to(&source, "2");
    // Written index arguments are checked against the state, sums included.
    let written = with_methods(
        "    s.record[@7, @0]();
    s.record[@7, @(0 + 1)]();
    s.peek() +% at_two[@7](inout s)",
    );
    accept(&written);
    runs_to(&written, "4");
}

#[test]
fn a_method_may_call_methods_on_its_own_receiver() {
    let source = with_methods(
        "    s.record_twice();
    at_two(inout s)",
    );
    accept(&source);
    runs_to(&source, "2");
}

#[test]
fn a_method_call_in_the_wrong_state_is_rejected() {
    reject(&with_methods(
        "    s.record();
    at_two(inout s)",
    ));
    reject(&with_methods(
        "    s.record();
    s.record[@7, @5]();
    at_two(inout s)",
    ));
    reject(&with_methods(
        "    s.record_twice();
    s.record();
    at_two(inout s)",
    ));
}

#[test]
fn method_binders_are_validated_before_they_are_erased() {
    // `@unused: bool` is no index scalar, so the method is not followed.
    let source = METHODS.replace(
        "fn record[@slot: u32, @n: u32](",
        "fn record[@slot: u32, @n: u32, @unused: bool](",
    );
    not_accepted(&format!(
        "{source}fn main() -> u64 {{\n    let mut s: Stats[@7, @0] = Stats {{ pkts: 0 }};\n    s.record[@7, @0, @0]();\n    at_one(inout s)\n}}\nfn at_one[@slot: u32](inout s: Stats[@slot, @1]) -> u64 {{ s.pkts }}\n"
    ));
}

#[test]
fn an_impl_that_writes_indices_is_not_followed() {
    // The impl's own indices would be erased unchecked.
    not_accepted(
        &METHODS
            .replace("impl Stats {", "impl Stats[@999999999999, @0] {")
            .replace(
                "fn at_two",
                "fn main() -> u64 { let mut s: Stats[@7, @0] = Stats { pkts: 0 }; s.record(); s.pkts }\nfn at_two",
            ),
    );
}

#[test]
fn a_same_named_method_of_another_type_does_not_stop_the_walk() {
    let source = format!(
        "struct Other {{ x: u64 }}
impl Other {{
    fn record[T](in self: Other) -> u64 {{ self.x }}
}}
{METHODS}fn main() -> u64 {{
    let mut s: Stats[@7, @0] = Stats {{ pkts: 0 }};
    let o = Other {{ x: 5 }};
    s.record();
    s.record();
    o.record[u64]() +% at_two(inout s)
}}\n"
    );
    accept(&source);
    runs_to(&source, "7");
}

/// A type whose body-level transitions the checker verifies.
fn with_transition(declaration: &str, call: &str) -> String {
    format!(
        "struct Stats[@slot: u32, @n: u32] {{ pkts: u64 }}
impl Stats {{
    fn record[@slot: u32, @n: u32](inout self: Stats[@slot, @n] ~> Stats[@slot, @(n + 1)]) {{
        self.pkts = self.pkts +% 1;
    }}
    {declaration}
}}
fn main() -> u64 {{
    let mut s: Stats[@7, @0] = Stats {{ pkts: 0 }};
    s.{call};
    s.pkts
}}\n"
    )
}

#[test]
fn a_body_must_perform_the_transition_it_declares() {
    let two = "fn two[@slot: u32, @n: u32](inout self: Stats[@slot, @n] ~> Stats[@slot, @(n + 2)]) { self.record(); self.record(); }";
    let source = with_transition(two, "two()");
    accept(&source);
    runs_to(&source, "2");
    // Two calls cannot end at `n + 3` or `n + 1`.
    reject(&with_transition(&two.replace("n + 2", "n + 3"), "two()"));
    reject(&with_transition(&two.replace("n + 2", "n + 1"), "two()"));
}

#[test]
fn a_stationary_inout_parameter_stays_where_it_began() {
    // `keep` has no `~>`, so its body may not advance the state.
    reject(&with_transition(
        "fn keep[@slot: u32, @n: u32](inout self: Stats[@slot, @n]) { self.record(); }",
        "keep()",
    ));
}

#[test]
fn a_body_that_may_return_early_is_checked_at_every_exit() {
    let valid = with_transition(
        "fn two[@slot: u32, @n: u32](inout self: Stats[@slot, @n] ~> Stats[@slot, @(n + 2)], fast: bool) { if fast { self.record(); self.record(); return; } self.record(); self.record(); }",
        "two(true)",
    );
    accept(&valid);
    runs_to(&valid, "2");
    reject(&with_transition(
        "fn bad[@slot: u32, @n: u32](inout self: Stats[@slot, @n] ~> Stats[@slot, @(n + 2)], stop: bool) { if stop { self.record(); return; } self.record(); self.record(); }",
        "bad(true)",
    ));
}

#[test]
fn impl_header_index_binders_and_ghost_index_calls_are_verified() {
    let source = "struct Stats[@slot: u32, @n: u32] { pkts: u64 }
ghost struct DmaSlotPerm[@slot: u32, @n: u32] { tag: u64 }
impl[@slot: u32] Stats[@slot, @0] {
    fn boot(inout self: Stats[@slot, @0] ~> Stats[@slot, @1]) {
        self.pkts = self.pkts +% 1;
    }
}
@proof fn witness[@slot: u32](in s: Stats[@slot, @1]) -> u64 { 0 }
fn main() -> u64 {
    let mut s: Stats[@7, @0] = Stats { pkts: 41 };
    s.boot();
    let ghost _w = witness(in s);
    s.pkts
}
";
    accept(source);
    runs_to(source, "42");
}

#[test]
fn a_state_preserving_update_is_no_transition() {
    // `settle` keeps the state, so `step`'s own primitive `n + 1` stands.
    let source = with_transition(
        "fn settle[@slot: u32, @n: u32](inout self: Stats[@slot, @n] ~> Stats[@slot, @n]) {}
    fn step[@slot: u32, @n: u32](inout self: Stats[@slot, @n] ~> Stats[@slot, @(n + 1)]) {
        self.settle();
        self.pkts = self.pkts +% 1;
    }",
        "step()",
    );
    accept(&source);
    runs_to(&source, "1");
}

#[test]
fn an_early_return_after_a_state_preserving_call_keeps_the_primitive_transition() {
    let source = with_transition(
        "fn settle[@slot: u32, @n: u32](inout self: Stats[@slot, @n] ~> Stats[@slot, @n]) {}
    fn step[@slot: u32, @n: u32](inout self: Stats[@slot, @n] ~> Stats[@slot, @(n + 1)]) {
        self.settle();
        self.pkts = self.pkts +% 1;
        return;
    }",
        "step()",
    );
    accept(&source);
    runs_to(&source, "1");
}

#[test]
fn a_try_before_an_explicit_return_is_an_early_exit_of_an_advancing_body() {
    // `maybe?` can leave before `record` runs, so the declared advance is not
    // reached on that path even though the explicit `return` is.
    let source = with_transition(
        "fn step[@slot: u32, @n: u32](inout self: Stats[@slot, @n] ~> Stats[@slot, @(n + 1)], maybe: Option[u64]) -> Option[u64] {
        let _ = maybe?;
        self.record();
        return Option::Some(0);
    }",
        "step(Option::Some(1))",
    );
    not_accepted(&source);
}

#[test]
fn a_return_inside_a_closure_does_not_leave_the_function() {
    let source = with_transition(
        "fn two[@slot: u32, @n: u32](inout self: Stats[@slot, @n] ~> Stats[@slot, @(n + 2)]) {
        let f = || -> u64 { return 1; };
        self.record();
        self.record();
    }",
        "two()",
    );
    accept(&source);
}

#[test]
fn match_arms_join_when_their_states_agree() {
    let both = joined(
        "    match c {
        1 => bump(inout s),
        _ => bump(inout s),
    }
    at_one(inout s);",
    );
    accept(&both);
    runs_to(&both, "11");
    // Arms that leave the state alone, after an earlier advance.
    let stay = joined(
        "    bump(inout s);
    match c {
        1 => keep(inout s),
        2 => keep(inout s),
        _ => {},
    }
    at_one(inout s);",
    );
    accept(&stay);
    runs_to(&stay, "111");
}

#[test]
fn match_arms_that_disagree_are_not_accepted() {
    not_accepted(&joined(
        "    match c {
        1 => bump(inout s),
        _ => keep(inout s),
    }
    at_one(inout s);",
    ));
}

#[test]
fn guarded_match_arms_join_on_their_bodies() {
    // The synthetic empty else of a guard is a fall-through, not an exit.
    let guarded = joined(
        "    let flag = true;
    match c {
        1 if flag => bump(inout s),
        _ => bump(inout s),
    }
    at_one(inout s);",
    );
    accept(&guarded);
    runs_to(&guarded, "11");
    // A guard that touches the followed local would change what later arms see.
    not_accepted(&joined(
        "    match c {
        1 if { bump(inout s); true } => keep(inout s),
        _ => keep(inout s),
    }
    at_one(inout s);",
    ));
}

#[test]
fn a_break_in_a_while_condition_is_not_followed() {
    // `c == 1` leaves the loop before `bump` ran; the exit state is not the
    // one after the condition.
    not_accepted(&format!(
        "{JOINS}fn reset[@slot: u32, @n: u32](inout s: Stats[@slot, @n] ~> Stats[@slot, @0]) {{
    s.pkts = 0;
}}
fn main() -> u64 {{
    let mut s: Stats[@7, @0] = Stats {{ pkts: 0 }};
    let c: u64 = 1;
    while {{ if c == 1 {{ break; }} bump(inout s); true }} {{
        reset(inout s);
    }}
    at_one(inout s);
    s.pkts
}}
"
    ));
}

#[test]
fn a_while_loop_joins_when_its_body_keeps_the_state() {
    let source = joined(
        "    bump(inout s);
    let mut i: u64 = 0;
    while i < 3 {
        keep(inout s);
        i = i +% 1;
    }
    at_one(inout s);",
    );
    accept(&source);
    runs_to(&source, "311");
    // Each pass would find a different state.
    not_accepted(&joined(
        "    let mut i: u64 = 0;
    while i < 3 {
        bump(inout s);
        i = i +% 1;
    }",
    ));
}
