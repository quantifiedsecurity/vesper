use vesper::{check, native, parser, runtime::Runtime};

#[test]
fn inclusive_ranges_match_literals_and_folded_endpoints() {
    let source = r#"
const LOW: i64 = -4;
const HIGH: i64 = 1 + 2;
fn count(x: Option[i64]) -> u64 {
    match x { Option::Some(LOW..=HIGH) => 10, _ => 0 }
}
fn digit(b: u8) -> u64 {
    match b { b'0'..=b'9' => 22, _ => 0 }
}
fn main() -> u64 {
    count(Option::Some(-4)) +% count(Option::Some(3)) +%
    count(Option::Some(-5)) +% count(Option::Some(4)) +% digit(b'9')
}
"#;
    let parsed = parser::parse(source);
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    assert_eq!(parsed.syntax().text().to_string(), source);
    let checked = check::check(&parsed.module);
    assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
    let value = Runtime::new(&checked.world).run("main", vec![]).unwrap();
    assert_eq!(value.to_string(), "42");
    assert_eq!(
        native::jit(&checked.world, "main").unwrap().to_string(),
        "42"
    );
}

#[test]
fn range_endpoints_are_checked_before_lowering() {
    for source in [
        "fn f(x: u8) -> i64 { match x { 20..=10 => 1, _ => 0 } }",
        "fn f(x: u8) -> i64 { match x { 0..=256 => 1, _ => 0 } }",
        "fn f(x: u8) -> i64 { match x { 0u64..=10 => 1, _ => 0 } }",
        "fn f(x: bool) -> i64 { match x { false..=true => 1, _ => 0 } }",
        "fn f(x: i64) -> i64 { match x { MISSING..=10 => 1, _ => 0 } }",
    ] {
        let parsed = parser::parse(source);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = check::check(&parsed.module);
        assert!(
            checked.diagnostics.iter().any(|d| d.code == "E0211"),
            "{source}: {:?}",
            checked.diagnostics
        );
    }
}
