mod ergonomics_support;
use ergonomics_support::{agree, rejects};

const ABORTIVE: &str = r#"copy enum LeftError { Hit }
copy enum RightError { Hit }
fn choose(code: u64) -> u64 {
    handle state: Fail[LeftError], second: Fail[RightError] in {
        if code == 1 { state.raise(LeftError::Hit); }
        if code == 2 { second.raise(RightError::Hit); }
        20u64
    } with {
        return value => value +% 1,
        state::raise(_, _) => 10,
        second::raise(_, _) => 11,
    }
}
fn main() -> u64 { choose(0) +% choose(1) +% choose(2) }
"#;

#[test]
fn handler_heads_route_qualified_clauses_and_apply_return_once() {
    assert_eq!(agree("multi_abortive_handler", ABORTIVE), 42);
    let ambiguous = ABORTIVE.replacen("state::raise", "raise", 1);
    let errors = rejects(&ambiguous, "E0400");
    assert!(
        errors
            .iter()
            .any(|d| d.message.contains("ambiguous handler operation"))
    );
}

#[test]
fn unique_operation_names_route_resuming_clauses() {
    let source = r#"effect Read { fn get() -> u64; }
effect Mark { fn mark() -> u64; }
fn main() -> u64 {
    handle read: Read, log: Mark in {
        read.get() +% log.mark()
    } with {
        get(k) => k(20u64),
        mark(k) => k(22u64),
    }
}
"#;
    assert_eq!(agree("multi_resuming_handler", source), 42);
}
