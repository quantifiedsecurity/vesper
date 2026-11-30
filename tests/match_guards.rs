use vesper::{check, native, parser, runtime::Runtime};

const LINEAR_GUARDS: &str = r#"
linear struct Ticket { value: u64 }
fn inspect(in ticket: Ticket) -> u64 {
    match ticket {
        Ticket { value } if value < 10 => 0,
        Ticket { value } if value == 42 => value,
        Ticket { value } => value,
    }
}
fn main() -> u64 {
    let ticket = Ticket { value: 42 };
    let result = inspect(ticket);
    match ticket {
        Ticket { value } if result != value => 0,
        Ticket { value } if value == 42 => value,
        Ticket { value } => value,
    }
}
"#;

const GUARDED_OR: &str = r#"
fn main() -> u64 {
    match (1u64, 42u64) {
        (value, _) | (_, value) if value == 42 => 0,
        _ => 42,
    }
}
"#;

const ELEMENT_VIEW: &str = r#"
struct State { n: u64, slots: ChunkSeq[u64] }
fn main() -> u64 {
    let mut slots = ChunkSeq[u64]::new();
    slots.push(1);
    let mut states = ChunkSeq[State]::new();
    states.push(sink State { n: 41, slots });
    match states.try_get(0) {
        Some(s) if s.n == 0 => 0,
        Some(s) if s.n == 41 => s.n +% s.slots.len(),
        _ => 0,
    }
}
"#;

fn checked(source: &str) -> check::Checked {
    let parsed = parser::parse(source);
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    check::check(&parsed.module)
}

#[test]
fn failed_guards_preserve_ownership_and_skip_the_remaining_alternatives() {
    for source in [LINEAR_GUARDS, GUARDED_OR, ELEMENT_VIEW] {
        let checked = checked(source);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        for optimize in [false, true] {
            let mut runtime = Runtime::new(&checked.world);
            runtime.optimize = optimize;
            assert_eq!(runtime.run("main", vec![]).unwrap().to_string(), "42");
            assert_eq!(
                native::jit_with_options(&checked.world, "main", optimize)
                    .unwrap()
                    .to_string(),
                "42"
            );
        }
    }
}

#[test]
fn guarded_matches_keep_exhaustive_lean_control_flow_and_static_string_results() {
    for source in [
        "fn main() -> u64 { match true { true if false => 0, _ => 42 } }",
        "fn main() -> u64 { match true { true if false => 0, false => 0, true => 42 } }",
        "fn main() -> u64 { match true { false => 0, true => 42, true if false => 1 } }",
    ] {
        let checked = checked(source);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        vesper::lean::extract(&checked.world).unwrap();
    }
    let checked = checked(
        r#"fn label(flag: bool) -> Str {
            match flag { true if flag => "yes", _ => "no" }
        }"#,
    );
    assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
}

#[test]
fn guards_require_boolean_read_only_conditions_and_unguarded_coverage() {
    for (source, code) in [
        (
            "fn main() -> u64 { match true { true if true => 42, false => 0 } }",
            "E0212",
        ),
        (
            "fn main() -> u64 { match true { true if 42 => 42, _ => 0 } }",
            "E0200",
        ),
        (
            "fn tick(inout n: u64) -> bool { n = 42; true }
             fn main() -> u64 {
                 let mut n = 0u64;
                 match true { true if tick(inout n) => n, _ => 0 }
             }",
            "E0215",
        ),
    ] {
        let checked = checked(source);
        assert!(
            checked
                .diagnostics
                .iter()
                .any(|diagnostic| diagnostic.code == code),
            "{source}: {:?}",
            checked.diagnostics
        );
    }
}
