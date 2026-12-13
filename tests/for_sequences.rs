//! `for` over fixed arrays, string-literal arrays, `ChunkSeq`s, slices and
//! views (SH3 lane 4, #1243; src/loops/for_sequences.rs). The checker
//! rewrites each loop to an index loop over a range, so the evaluator, both
//! JIT configurations and an executable agree; the body may read but not
//! change what it iterates.
use std::{
    fs,
    path::PathBuf,
    process::Command,
    sync::atomic::{AtomicU64, Ordering},
};
use vesper::{check, native, parser, runtime::Runtime, seq::native_runtime};

static NEXT: AtomicU64 = AtomicU64::new(0);

struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!(
            "vesper-for-sequences-{}-{}",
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

fn checked(source: &str) -> check::Checked {
    let p = parser::parse(source);
    assert!(p.diagnostics.is_empty(), "{:?}", p.diagnostics);
    check::check(&p.module)
}

fn accepted(source: &str) -> check::Checked {
    let c = checked(source);
    assert!(c.diagnostics.is_empty(), "{:#?}", c.diagnostics);
    c
}

fn links() -> bool {
    cfg!(unix)
        && Command::new("cc")
            .arg("--version")
            .output()
            .is_ok_and(|o| o.status.success())
}

#[test]
fn generator_resumes_and_fuses() {
    let source = r#"
gen fn items(start: u64) -> u64 {
    yield start;
    yield wrapping_add(start, 1);
    return;
}
fn main() -> u64 {
    let mut g = items(20);
    let mut total: u64 = 0;
    for value in inout g {
        total = wrapping_add(total, value);
        break;
    }
    for value in inout g {
        total = wrapping_add(total, value);
    }
    for _ in inout g { total = 0; }
    total
}
"#;
    assert_eq!(differential("generator", source), 41);
}

#[test]
fn generator_resumes_suspending_operands_in_evaluation_order() {
    let source = r#"
gen fn items() -> u64 {
    let flag: bool = false && { yield 100; true };
    if !flag && { yield 2; true } {
        match { yield 3; 0u64 } {
            0 => { yield { yield 5; 7 }; }
            _ => { yield 100; }
        }
    }
    let flag: bool = true || { yield 100; false };
    if flag { yield 25; }
}
fn main() -> u64 {
    let mut total: u64 = 0;
    let mut cursor = items();
    for value in inout cursor {
        total = wrapping_add(total, value);
    }
    total
}
"#;
    assert_eq!(differential("generator_suspending_operands", source), 42);
}

#[test]
fn generator_resumes_strict_integer_operands_in_evaluation_order() {
    let source = r#"
gen fn items() -> u64 {
    let mut state: u64 = 6;
    let sum: u64 = { yield 2; state } +% { state = 9; yield 3; state };
    yield sum;
    yield state *% { state = 1; yield 4; 2u64 };
    if 1 < { yield 0; state } { yield 100; }
    if { yield 0; state } > 1 { yield 100; }
}
fn main() -> u64 {
    let mut total: u64 = 0;
    for item in items() { total = wrapping_add(total, item); }
    total
}
"#;
    assert_eq!(
        differential("generator_strict_integer_operands", source),
        42
    );
}

#[test]
fn generator_integer_operator_failure_follows_operand_suspensions() {
    let source = r#"
gen fn quotient(divisor: u64) -> u64 eff [Fail[RuntimeError]] {
    yield { yield 17; 84u64 } / { yield 25; divisor };
    yield 100;
}
fn main() -> u64 {
    let mut source = quotient(0);
    let mut sum: u64 = 0;
    let failed = handle Fail[RuntimeError] in {
        for item in inout source { sum = wrapping_add(sum, item); }
        false
    } with { return value => value, raise(error, _) => true, };
    let fused = handle Fail[RuntimeError] in {
        match source.next() { Option::None => true, _ => false, }
    } with { return value => value, raise(error, _) => false, };
    if failed && fused { sum } else { 0 }
}
"#;
    assert_eq!(
        differential("generator_integer_operator_failure", source),
        42
    );
}

#[test]
fn generator_integer_operands_keep_their_declared_types() {
    let checked = checked(
        r#"
gen fn items(left: u32, right: u64) -> u64 {
    yield { yield 0; left } +% { yield 0; right };
}
"#,
    );
    assert!(
        checked.diagnostics.iter().any(|d| d.code == "E0200"),
        "{:#?}",
        checked.diagnostics
    );
}

#[test]
fn generator_resumes_float_operands_at_their_declared_widths() {
    let source = r#"
gen fn items() -> u64 {
    let mut state: f32 = 16777216.0f32;
    let rounded = { yield 2; state } + { state = 3.0f32; yield 3; 1.0f32 };
    let equal = { yield 5; rounded } == 16777216.0f32;
    if equal { yield 7; }
    let doubled: f32 = 2.0 * { yield 0; state };
    if doubled == 6.0f32 { yield 9; }
    let quotient = { yield 4; 20.0f64 } / { yield 1; 0.0f64 };
    if quotient == (1.0f64 / 0.0f64) { yield 11; }
    let greater: bool = state > { yield 0; -3.25 };
    if !greater { yield 100; }
    let rounded_literal: bool = { yield 0; 16777217.0 } == rounded;
    if !rounded_literal { yield 100; }
}
fn main() -> u64 {
    let mut total: u64 = 0;
    for item in items() { total = wrapping_add(total, item); }
    total
}
"#;
    assert_eq!(differential("generator_float_operands", source), 42);
}

#[test]
fn generator_float_operands_reject_mixed_widths() {
    let checked = checked(
        r#"
gen fn items(left: f32, right: f64) -> u64 {
    let _mixed: f32 = { yield 0; left } + { yield 0; right };
}
"#,
    );
    assert!(
        checked.diagnostics.iter().any(|d| d.code == "E0200"),
        "{:#?}",
        checked.diagnostics
    );
}

#[test]
fn generator_resumes_numeric_prefixes_and_total_casts() {
    let source = r#"
gen fn items() -> u64 {
    let flipped = ~{ yield 2; 0u8 };
    let negative = -{ yield 3; 2.5f32 };
    let wrapped = { yield 5; 256u64 } as% u8;
    let saturated = { yield 7; -1i16 } as| u8;
    let widened = { yield 11; 1i16 } :> f32;
    if flipped == 255u8 && negative == -2.5f32 && wrapped == 0u8
        && saturated == 0u8 && widened == 1.0f32 {
        yield 14;
    }
}
fn main() -> u64 {
    let mut total: u64 = 0;
    for item in items() { total = wrapping_add(total, item); }
    total
}
"#;
    assert_eq!(
        differential("generator_numeric_prefixes_and_casts", source),
        42
    );
}

#[test]
fn generator_checks_unary_overflow_after_resuming_its_operand() {
    let source = r#"
gen fn items(negate: bool, input: i32) -> u64 eff [Fail[ArithOverflow]] {
    if negate {
        let result = -{ yield 17; input };
        yield result as% u64;
    } else {
        let byte = { yield 17; input } as? u8;
        yield byte :> u64;
    }
    yield 100;
}
fn collect(negate: bool, input: i32) -> (u64, bool, bool) {
    let mut source = items(negate, input);
    let mut sum: u64 = 0;
    let failed = handle Fail[ArithOverflow] in {
        for item in inout source { sum = wrapping_add(sum, item); }
        false
    } with { return value => value, raise(_, _) => true, };
    let fused = handle Fail[ArithOverflow] in {
        source.next().is_none()
    } with { return value => value, raise(_, _) => false, };
    (sum, failed, fused)
}
fn main() -> u64 {
    if collect(false, 25) == (142u64, false, true)
        && collect(false, -1) == (17u64, true, true)
        && collect(false, 256) == (17u64, true, true)
        && collect(true, -25) == (142u64, false, true)
        && collect(true, -2147483648i32) == (17u64, true, true) {
        42
    } else { 0 }
}
"#;
    assert_eq!(differential("generator_unary_overflow", source), 42);
}

#[test]
fn generator_preserves_literal_context_in_suspending_casts() {
    let source = r#"
gen fn items() -> u64 eff [Fail[ArithOverflow]] {
    let narrow = { yield 2; 22 } :> u8;
    let float = { yield 3; { 1 } } :> f32;
    let large = { yield 5; 18446744073709551615 } as? u64;
    if narrow == 22u8 && float == 1.0f32 && large == 18446744073709551615u64 {
        yield 25;
    }
    let bad = { yield 7; 256 } as? u8;
    yield bad :> u64;
}
fn main() -> u64 {
    let mut source = items();
    let mut sum: u64 = 0;
    let failed = handle Fail[ArithOverflow] in {
        for item in inout source { sum = wrapping_add(sum, item); }
        false
    } with { return value => value, raise(_, _) => true, };
    let fused = handle Fail[ArithOverflow] in {
        source.next().is_none()
    } with { return value => value, raise(_, _) => false, };
    if failed && fused { sum } else { 0 }
}
"#;
    assert_eq!(differential("generator_cast_literal_context", source), 42);
}

#[test]
fn generator_suspending_cast_checks_the_source_width() {
    let checked = checked(
        r#"
gen fn items(value: u64) -> u64 {
    let _bad = { yield 0; value } :> u8;
}
"#,
    );
    assert!(
        checked.diagnostics.iter().any(|d| d.code == "E0200"),
        "{:#?}",
        checked.diagnostics
    );
}

#[test]
fn generator_saves_evaluated_tuple_and_sink_operands_once() {
    let source = r#"
fn sum(sink left: u64, sink right: u64) -> u64 {
    wrapping_add(left, right)
}
gen fn items() -> u64 {
    let mut value: u64 = 3;
    let pair: (u64, u64) = (widen_u64(value), { value = 9; yield value; value });
    let (left, right) = pair;
    yield sum(sink left, sink { yield 2; right });
    yield sum(sink value, sink { value = 8; yield value; 2u64 });
}
fn main() -> u64 {
    let mut total: u64 = 0;
    for value in items() {
        total = wrapping_add(total, value);
    }
    total
}
"#;
    assert_eq!(differential("generator_owned_operands", source), 42);
}

#[test]
fn generator_initializes_range_and_delegate_sources_once() {
    let source = r#"
gen fn child(value: u64) -> u64 { yield value; }
gen fn parent() -> u64 {
    let mut start: u64 = 9;
    for value in start..{ start = 12; yield start; 11u64 } {
        yield value;
    }
    yield from { yield 1; child(10) };
}
fn main() -> u64 {
    let mut total: u64 = 0;
    for value in parent() { total = wrapping_add(total, value); }
    total
}
"#;
    assert_eq!(
        differential("generator_range_and_delegate_sources", source),
        42
    );
}

#[test]
fn generator_resumes_while_initializing_an_owned_stream_loop() {
    let source = r#"
gen fn child(value: u64) -> u64 { yield value; yield 12; }
copy struct Cursor { value: u64 }
impl Cursor {
    fn next(inout self) -> Option[u64] {
        let value = self.value;
        self.value = 0;
        if value == 0 { Option::None } else { Option::Some(value) }
    }
}
copy struct Source { value: u64 }
impl Source {
    fn into_stream(sink self) -> Cursor { Cursor { value: self.value } }
}
fn one(value: u64) -> Source { Source { value } }
gen fn parent() -> u64 {
    let mut initializations: u64 = 0;
    for item in {
        yield 2;
        initializations = wrapping_add(initializations, 1);
        yield 3;
        child(19)
    } {
        if !{ yield 0; initializations == 1 } { yield 100; }
        yield item;
    }
    for item in { yield 1; one(5) } { yield item; }
}
fn main() -> u64 {
    let mut total: u64 = 0;
    for item in parent() { total = wrapping_add(total, item); }
    total
}
"#;
    assert_eq!(differential("generator_owned_stream_source", source), 42);
}

#[test]
fn generator_applies_try_after_its_operand_resumes() {
    let source = r#"
fn item(ok: bool) -> Result[u64, RuntimeError] {
    if ok { Result::Ok(22) } else { Result::Err(RuntimeError::DivisionByZero) }
}
gen fn items(ok: bool) eff [Fail[RuntimeError]] {
    let value: u64 = ({ yield 20; item(ok) })?;
    yield value;
}
fn main() -> u64 {
    let mut good = items(true);
    let sum = handle Fail[RuntimeError] in {
        let mut sum: u64 = 0;
        for value in inout good { sum = wrapping_add(sum, value); }
        sum
    } with { return x => x, raise(e, k) => 0, };
    let mut bad = items(false);
    let first = handle Fail[RuntimeError] in { bad.next() }
        with { return x => x, raise(e, k) => Option::None, };
    let failed = handle Fail[RuntimeError] in { bad.next(); false }
        with { return x => x, raise(e, k) => true, };
    let fused = handle Fail[RuntimeError] in { bad.next() }
        with { return x => x, raise(e, k) => Option::Some(0), };
    match (first, failed, fused) {
        (Option::Some(20), true, Option::None) => sum,
        _ => 0,
    }
}
"#;
    assert_eq!(differential("generator_try_operand", source), 42);
}

#[test]
fn generator_rejects_suspension_across_a_call_loan() {
    let parsed = parser::parse(
        r#"
fn add(inout target: u64, sink delta: u64) { target = wrapping_add(target, delta); }
gen fn items() -> u64 {
    let mut value: u64 = 0;
    add(inout value, sink { yield 1; 2u64 });
}
"#,
    );
    assert!(
        parsed.diagnostics.iter().any(|d| d.code == "E0002"),
        "{:#?}",
        parsed.diagnostics
    );
}

#[test]
fn generator_restores_live_locals_with_shadowing() {
    let source = r#"
gen fn items(start: u64) -> u64 {
    let mut n: u64 = start;
    let delta: u64 = 1;
    let once = 7;
    yield wrapping_add(n, once);
    n = wrapping_add(n, delta);
    yield n;
    let n: u64 = wrapping_mul(n, 2);
    yield 3;
    yield n;
}
fn main() -> u64 {
    let mut total: u64 = 0;
    for value in items(20) {
        total = wrapping_add(total, value);
    }
    total
}
"#;
    assert_eq!(differential("generator_locals", source), 93);

    let parameter = r#"
gen fn items(value: u64) -> u64 {
    let mut value: u64 = value;
    yield value;
    value = wrapping_add(value, 2);
    let value: i64 = wrapping_sub(wrapping_i64(value), 11);
    yield wrapping_u64(value);
    yield wrapping_u64(value);
}
fn main() -> u64 {
    let mut total: u64 = 0;
    for item in items(20) { total = wrapping_add(total, item); }
    total
}
"#;
    assert_eq!(differential("generator_parameter_shadow", parameter), 42);
}

#[test]
fn generator_conforms_to_stream_traits() {
    let source = r#"
gen fn numbers() -> u64 { yield 20; yield 22; }
gen fn outcomes() -> Result[u64, bool] {
    yield Result::Ok(20);
    yield Result::Err(true);
    yield Result::Ok(22);
}
fn main() -> u64 {
    let mut numbers = numbers();
    let first = Stream::next(inout numbers);
    let second = EffStream::next(inout numbers);
    let mut outcomes = outcomes();
    let ok = TryStream::try_next(inout outcomes);
    let err = TryStream::try_next(inout outcomes);
    let again = TryStream::try_next(inout outcomes);
    let done = TryStream::try_next(inout outcomes);
    match (first, second, ok, err, again, done) {
        (Option::Some(a), Option::Some(b), Result::Ok(Option::Some(20)),
            Result::Err(true), Result::Ok(Option::Some(22)), Result::Ok(Option::None)) =>
            wrapping_add(a, b),
        _ => 0,
    }
}
"#;
    assert_eq!(differential("generator_stream_traits", source), 42);
}

#[test]
fn generator_poll_dispatch_preserves_labelled_slots_and_infers_open_rows() {
    let source = r#"
linear effect Read { fn read() -> i64; }
gen fn readings[r: eff]() -> i64 eff [left: Read, right: Read | r] {
    yield left.read();
    yield right.read();
}
fn main() -> i64 {
    let mut cursor = readings[eff []]();
    handle left: Read in {
        handle right: Read in {
            let a = EffStream::next(inout cursor).unwrap_or(0);
            let b = (inout cursor).next().unwrap_or(0);
            wrapping_add(wrapping_mul(a, 2), b)
        } with { return value => value, read(k) => k(30), }
    } with { return value => value, read(k) => k(6), }
}
"#;
    assert_eq!(differential("generator_labelled_open_row", source), 42);
    let unhandled = source.replace("readings[eff []]", "readings[eff [Fail[bool]]]");
    assert!(
        checked(&unhandled)
            .diagnostics
            .iter()
            .any(|d| d.code == "E0401")
    );
}

#[test]
fn generator_polls_the_residual_effect_via_callback_and_bounded_helper() {
    let callback = include_str!("fixtures/lean_extract/generator_residual_callback.ves");
    assert_eq!(differential("generator_residual_callback", callback), 42);

    let helper = include_str!("fixtures/lean_extract/generator_residual_helper.ves");
    assert_eq!(differential("generator_residual_helper", helper), 42);
    let explicit = helper
        .replacen("state.next()", "EffStream::next(inout state)", 1)
        .replace("state.next()", "(inout state).next()");
    assert_eq!(differential("generator_residual_trait_poll", &explicit), 42);
    let ctor = "let mut state = readings[eff [Offset], Sensor](Sensor { bias: 1 });";
    let scoped = include_str!("fixtures/bounded_generics/generator_scoped_shadow.ves");
    assert_eq!(differential("generator_residual_scoped", scoped), 42);
    let escapes = helper.replace(ctor, "let mut state = handle Offset in { readings[eff [Offset], Sensor](Sensor { bias: 1 }) } with { return x => x, offset(k) => k(99) };");
    assert!(
        checked(&escapes)
            .diagnostics
            .iter()
            .any(|d| d.code == "E0403" && d.message.contains("escapes its handler"))
    );
    let mismatched = helper.replace("readings[eff [Offset], Sensor]", "readings[eff [], Sensor]");
    assert!(
        checked(&mismatched).diagnostics.iter().any(|d| {
            d.code == "E0608" && d.message.contains("_generator_frame_readings::next")
        })
    );
}

#[test]
fn generator_scoped_row_conformances_keep_their_source_labels() {
    let source = include_str!("fixtures/bounded_generics/generator_scoped_rows.ves");
    assert_eq!(differential("generator_scoped_labels", source), 42);
    // Both slots remain declared. Only the requested receiver loses the
    // right-hand conformance, so this tests instance selection directly.
    let mismatch = source.replace(
        "impl Source[eff [right: Offset]] for Sensor",
        "copy struct Other {} impl Source[eff [right: Offset]] for Other",
    );
    assert!(
        checked(&mismatch)
            .diagnostics
            .iter()
            .any(|d| d.code == "E0608" && d.message.contains("Sensor"))
    );
}

#[test]
fn generator_pacts_resolve_float_and_narrow_integer_items() {
    let source = r#"
gen fn floats(start: f32) -> f32 {
    yield start;
    yield start * 2.0f32;
}
gen fn narrow(start: i32) -> i32 {
    yield start;
    yield wrapping_add(start, 1);
}
fn main() -> u64 {
    let mut floats = floats(1.25f32);
    let mut narrow = narrow(-21i32);
    let a = Stream::next(inout floats);
    let b = EffStream::next(inout floats);
    let c = Stream::next(inout narrow);
    let d = EffStream::next(inout narrow);
    let float_end = Stream::next(inout floats);
    let narrow_end = Stream::next(inout narrow);
    match (a, b, c, d, float_end, narrow_end) {
        (Option::Some(a), Option::Some(b), Option::Some(c), Option::Some(d),
            Option::None, Option::None) => {
            if a == 1.25f32 && b == 2.5f32 && c == -21i32 && d == -20i32 { 42 } else { 0 }
        }
        _ => 0,
    }
}
"#;
    assert_eq!(differential("generator_numeric_item_pacts", source), 42);
}

#[test]
fn generator_canonical_conformance_survives_prelude_shadowing() {
    accepted(
        r#"
trait Stream[T] { fn other(in self) -> T; }
trait EffStream[T, r: eff] { fn other(in self) -> T; }
gen fn items() -> u64 { yield 42; }
fn main() -> u64 {
    let mut items = items();
    (inout items).next().unwrap_or(0)
}
"#,
    );
}

#[test]
fn generator_infers_item_type_and_captures_an_owned_receiver() {
    let source = r#"
affine struct Seed { values: ChunkSeq[u64] }
impl Seed {
    pub gen fn lengths(sink self) {
        let mut values: ChunkSeq[u64] = self.values;
        let n: u64 = values.len();
        yield n;
        values.push(1);
        let n: u64 = values.len();
        yield n;
    }
}
gen fn numbers(first: u64) {
    yield first;
    yield 2;
}
fn main() -> u64 {
    let mut values = ChunkSeq::new[u64]();
    values.push(10);
    let seed = Seed { values };
    let mut total: u64 = 0;
    for length in (sink seed).lengths() {
        total = wrapping_add(total, length);
    }
    for number in numbers(37) {
        total = wrapping_add(total, number);
    }
    total
}
"#;
    assert_eq!(differential("generator_owned_receiver", source), 42);
}

#[test]
fn generic_generator_yields_an_owned_parameter() {
    let source = r#"
gen fn single[T: mod affine](sink value: T) -> T {
    yield value;
}
fn main() -> u64 {
    let mut values = ChunkSeq::new[u64]();
    values.push(42);
    let mut source = single(sink values);
    match (inout source).next() {
        Option::Some(items) => items.try_get(0).unwrap_or(0),
        Option::None => 0,
    }
}
"#;
    assert_eq!(differential("generator_generic", source), 42);
}

#[test]
fn inline_generators_retain_enclosing_generics() {
    let fixtures =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/inline_generators");
    for stem in [
        "genericcopy",
        "genericaffine",
        "genericempty",
        "genericnested",
        "genericmut",
    ] {
        let source = fs::read_to_string(fixtures.join(format!("{stem}.ves"))).unwrap();
        assert_eq!(differential(stem, &source), 42);
    }
}

#[test]
fn inline_generators_lift_nested_affine_and_mutable_captures() {
    let source = r#"
fn main() -> u64 {
    let mut input: ChunkSeq[u64] = ChunkSeq::new[u64]();
    input.push(10);
    let mut index: u64 = 19;
    let outer = gen -> u64 {
        let child = gen -> u64 {
            index = wrapping_add(index, input.len());
            yield index;
        };
        yield from child;
        let index: u64 = 22;
        yield index;
    };
    let mut total: u64 = 0;
    for item in outer {
        total = wrapping_add(total, item);
    }
    total
}
"#;
    assert_eq!(differential("generator_inline", source), 42);
}

#[test]
fn generator_delegates_to_owned_streams_and_borrowed_places() {
    let source = r#"
gen fn child(first: u64) -> u64 {
    yield first;
    yield wrapping_add(first, 1);
}
gen fn parent() -> u64 {
    yield 5;
    yield from child(3);
    let mut cursor = child(5);
    yield from inout cursor;
    yield cursor.next().unwrap_or(11);
}
fn main() -> u64 {
    let mut items = parent();
    let mut total: u64 = 0;
    let first = (inout items).next();
    let second = (inout items).next();
    for item in inout items {
        total = wrapping_add(total, item);
    }
    wrapping_add(total, wrapping_add(first.unwrap_or(100), second.unwrap_or(100)))
}
"#;
    assert_eq!(differential("generator_delegation", source), 34);
}

#[test]
fn generator_suspends_in_borrowed_and_owned_stream_loops() {
    let source = r#"
gen fn child() -> u64 { yield 20; yield 22; }
gen fn parent() {
    let mut source = child();
    for value in inout source {
        yield value;
        break;
    }
    yield from inout source;
}
gen fn owned() {
    for value in child() {
        yield value;
    }
}
fn main() -> u64 {
    let mut total: u64 = 0;
    for value in parent() {
        total = wrapping_add(total, value);
    }
    for value in owned() {
        total = wrapping_add(total, value);
    }
    total
}
"#;
    assert_eq!(differential("generator_stream_loop", source), 84);
}

#[test]
fn generator_suspends_while_iterating_a_fresh_owned_sequence() {
    let source = r#"
fn values(inout calls: u64) -> ChunkSeq[u64] {
    calls = wrapping_add(calls, 1);
    let mut items = ChunkSeq::new[u64]();
    items.push(100);
    items.push(19);
    items.push(22);
    items.push(0);
    items.push(100);
    items
}
gen fn items() {
    let mut calls: u64 = 0;
    for value in { yield 1; values(inout calls) } {
        if value == 0 { break; }
        if value == 100 { continue; }
        yield value;
    }
    if calls != 1 { yield 100; }
}
fn main() -> u64 {
    let mut cursor = items();
    let a = cursor.next();
    let b = cursor.next();
    let c = cursor.next();
    let d = cursor.next();
    let e = cursor.next();
    match (a, b, c, d, e) {
        (Option::Some(a), Option::Some(b), Option::Some(c), Option::None, Option::None) =>
            wrapping_add(a, wrapping_add(b, c)),
        _ => 0,
    }
}
"#;
    assert_eq!(differential("generator_owned_sequence", source), 42);
}

#[test]
fn generator_resumes_over_fresh_fixed_arrays() {
    let source = r#"
fn pairs(inout calls: u64) -> [(u64, u64); 3] {
    calls = wrapping_add(calls, 1);
    [(0, 99), (10, 12), (11, 8)]
}
gen fn items() -> u64 {
    let mut calls: u64 = 0;
    for (left, right) in { yield 1; pairs(inout calls) } {
        if left == 0 { continue; }
        yield wrapping_add(left, right);
    }
    for value in [2u64, 100u64] {
        if value == 2 { break; }
        yield value;
    }
    if calls != 1 { yield 100; }
}
fn main() -> u64 {
    let mut cursor = items();
    let first = cursor.next();
    let second = cursor.next();
    let third = cursor.next();
    let fourth = cursor.next();
    let fifth = cursor.next();
    match (first, second, third, fourth, fifth) {
        (Some(a), Some(b), Some(c), None, None) => wrapping_add(a, wrapping_add(b, c)),
        _ => 0,
    }
}
"#;
    assert_eq!(differential("generator_fixed_arrays", source), 42);
}

#[test]
fn generator_resumes_over_named_immutable_arrays() {
    let source = r#"
gen fn items(values: [u64; 4]) -> u64 {
    for value in values {
        if value == 0 { continue; }
        yield value;
        if value == 20 { break; }
    }
    let pairs: [(u64, u64); 2] = [(1, 4), (5, 6)];
    for (left, right) in pairs { yield wrapping_add(left, right); }
    yield values[0];
}
fn main() -> u64 {
    let mut cursor = items([3, 0, 20, 100]);
    let mut sum: u64 = 0;
    for item in inout cursor { sum = wrapping_add(sum, item); }
    for _ in inout cursor { return 0; }
    sum
}
"#;
    assert_eq!(differential("generator_named_arrays", source), 42);
}

#[test]
fn generator_resumes_copy_array_reads_in_evaluation_order() {
    let source = r#"
gen fn items(index: i32) -> u64 eff [Fail[RuntimeError]] {
    let mut mark: u64 = 0;
    let item = ({ yield 2; mark = 7; [13u64, 29u64] })[{
        yield mark;
        mark = 1;
        index
    }];
    yield item;
    let direct = ({ yield 0; [1u64, 2u64] })[1];
    let values: [u64; 2] = [10, 2];
    let indirect = values[{ yield 0; index }];
    if mark == 1 { yield wrapping_add(direct, indirect); }
}
gen fn fixed_literal(in values: [u64; 2]) -> u64 {
    yield values[{ yield 1; 1 }];
}
fn collect(index: i32) -> (u64, bool, bool) {
    let mut source = items(index);
    let mut sum: u64 = 0;
    let failed = handle Fail[RuntimeError] in {
        for item in inout source { sum = wrapping_add(sum, item); }
        false
    } with {
        return value => value,
        raise(error, _) => error == RuntimeError::IndexOutOfBounds,
    };
    let fused = handle Fail[RuntimeError] in {
        source.next().is_none()
    } with { return value => value, raise(_, _) => false, };
    (sum, failed, fused)
}
fn main() -> u64 {
    let mut original: [u64; 2] = [0, 2];
    let mut cursor = fixed_literal(in original);
    original = [0, 100];
    let mut literal_sum: u64 = 0;
    for item in inout cursor { literal_sum = wrapping_add(literal_sum, item); }
    if literal_sum == 3 && original[1] == 100 && collect(1) == (42u64, false, true)
        && collect(2) == (9u64, true, true)
        && collect(-1) == (9u64, true, true) { 42 } else { 0 }
}
"#;
    assert_eq!(differential("generator_copy_array_index", source), 42);
}

#[test]
fn generator_rejects_suspending_index_of_mutable_array_place() {
    let parsed = parser::parse(
        r#"
gen fn items() -> u64 {
    let mut values: [u64; 2] = [1, 2];
    yield values[{ values = [3, 4]; yield 0; 1u64 }];
}
"#,
    );
    assert!(
        parsed.diagnostics.iter().any(|d| d.code == "E0002"),
        "{:#?}",
        parsed.diagnostics
    );
    let parsed = parser::parse(
        r#"
gen fn items(inout values: [u64; 2]) -> u64 {
    yield values[{ yield 0; 1u64 }];
}
"#,
    );
    assert!(
        parsed.diagnostics.iter().any(|d| d.code == "E0320"),
        "{:#?}",
        parsed.diagnostics
    );
}

#[test]
fn generator_projects_fields_after_a_temporary_resumes() {
    let source = r#"
copy struct Payload { value: u64 }
copy struct Packet { payload: Payload }
fn packet(inout calls: u64, value: u64) -> Packet {
    calls = wrapping_add(calls, 1);
    Packet { payload: Payload { value } }
}
gen fn items(first: bool) -> u64 {
    let mut calls: u64 = 0;
    let item = (if { yield 2; first } {
        yield 3;
        packet(inout calls, 37)
    } else {
        yield 5;
        packet(inout calls, 35)
    }).payload.value;
    yield 0;
    if calls == 1 { yield item; }
}
fn collect(first: bool) -> u64 {
    let mut total: u64 = 0;
    for item in items(first) { total = wrapping_add(total, item); }
    total
}
fn main() -> u64 {
    if collect(true) == 42 { collect(false) } else { 0 }
}
"#;
    assert_eq!(differential("generator_temporary_fields", source), 42);
}

#[test]
fn generator_projects_owned_field_and_releases_its_affine_temporary() {
    let source = r#"
affine struct Packet { retained: ChunkSeq[u64], discarded: ChunkSeq[u64] }
fn packet(inout calls: u64) -> Packet {
    calls = wrapping_add(calls, 1);
    let mut retained = ChunkSeq::new[u64]();
    retained.push(27);
    let mut discarded = ChunkSeq::new[u64]();
    discarded.push(0);
    Packet { retained, discarded }
}
gen fn items() -> u64 {
    let mut calls: u64 = 0;
    let retained = ({ yield 10; packet(inout calls) }).retained;
    yield 5;
    if calls == 1 { yield retained.try_get(0).unwrap_or(0); }
}
fn main() -> u64 {
    let mut total: u64 = 0;
    for item in items() { total = wrapping_add(total, item); }
    total
}
"#;
    assert_eq!(differential("generator_affine_temporary_field", source), 42);
}

#[test]
fn generator_rejects_projection_of_a_resumed_linear_temporary() {
    let checked = checked(
        r#"
linear struct Ticket { value: u64 }
gen fn items() -> u64 {
    yield ({ yield 0; Ticket { value: 42 } }).value;
}
"#,
    );
    assert!(
        checked.diagnostics.iter().any(|d| d.code == "E0306"),
        "{:#?}",
        checked.diagnostics
    );
}

#[test]
fn generator_resumes_iteration_over_nested_sequence_fields() {
    let source = r#"
affine struct Bucket[T: mod copy] { items: ChunkSeq[T] }
affine struct Store { bucket: Bucket[u64], seen: u64 }
copy struct Row { samples: [u64; 2] }
gen fn fixed() -> u64 {
    let row: Row = Row { samples: [19, 23] };
    for sample in row.samples { yield sample; }
}
gen fn values() -> u64 {
    let mut items = ChunkSeq::new[u64]();
    items.push(19);
    items.push(21);
    let mut store: Store = Store { bucket: Bucket { items }, seen: 0 };
    for value in store.bucket.items {
        yield value;
        store.seen = wrapping_add(store.seen, 1);
    }
    yield store.seen;
}
pub fn main() -> u64 {
    let mut total: u64 = 0;
    for value in values() { total = wrapping_add(total, value); }
    if total != 42 { return 0; }
    let mut sum: u64 = 0;
    for value in fixed() { sum = wrapping_add(sum, value); }
    sum
}
"#;
    assert_eq!(differential("generator_nested_sequence_field", source), 42);
    for mutation in ["store.bucket.items.push(1);", "let moved = store;"] {
        let invalid = source.replace("yield value;", &format!("yield value; {mutation}"));
        let parsed = parser::parse(&invalid);
        assert!(
            parsed.diagnostics.iter().any(|d| d.code == "E0301"),
            "{mutation}: {:#?}",
            parsed.diagnostics
        );
    }
}

#[test]
fn generator_resumes_iteration_over_frame_owned_named_sequences() {
    let source = r#"
fn count(in source: ChunkSeq[u64]) -> u64 { source.len() }
gen fn readings(sink source: ChunkSeq[u64]) -> u64 {
    for item in source {
        if item == 2 { continue; }
        if item == 4 { break; }
        yield wrapping_add(item, count(in source));
    }
    yield source.len();
    for source in source { yield source; }
}

gen fn growing() -> u64 {
    let mut source = ChunkSeq::new[u64]();
    source.push(20);
    for item in source { yield item; }
    source.push(22);
    yield source.try_get(1).unwrap_or(0);
}

pub fn main() -> u64 {
    let mut source = ChunkSeq::new[u64]();
    source.push(1); source.push(2); source.push(3); source.push(4);
    let mut cursor = readings(sink source);
    if let Option::Some(5) = cursor.next() {} else { return 0; }
    if let Option::Some(7) = cursor.next() {} else { return 0; }
    if let Option::Some(4) = cursor.next() {} else { return 0; }
    if let Option::Some(1) = cursor.next() {} else { return 0; }
    if let Option::Some(2) = cursor.next() {} else { return 0; }
    if let Option::Some(3) = cursor.next() {} else { return 0; }
    if let Option::Some(4) = cursor.next() {} else { return 0; }
    if let Option::Some(_) = cursor.next() { return 0; }
    if let Option::Some(_) = cursor.next() { return 0; }
    let mut total: u64 = 0;
    for item in growing() { total = wrapping_add(total, item); }
    total
}
"#;
    assert_eq!(differential("generator_named_chunkseq_loan", source), 42);
}

#[test]
fn generator_reserves_the_named_sequence_throughout_iteration() {
    const SOURCE: &str = r#"
fn consume(sink source: ChunkSeq[u64]) {}
fn append(inout source: ChunkSeq[u64]) { source.push(1); }
gen fn items(sink input: ChunkSeq[u64]) -> u64 {
    let mut source: ChunkSeq[u64] = input;
    for item in source {
        yield item;
        ACCESS
    }
}
"#;
    for access in [
        "source.push(item);",
        "source = ChunkSeq::new[u64]();",
        "consume(sink source);",
        "append(inout source);",
        "let view = source.as_slice();",
        "let view = source[0..1];",
        "let callback = || source.len();",
    ] {
        let parsed = parser::parse(&SOURCE.replace("ACCESS", access));
        assert!(
            parsed.diagnostics.iter().any(|d| d.code == "E0301"),
            "{access}: {:#?}",
            parsed.diagnostics
        );
    }
    let borrowed = parser::parse(
        "gen fn items(in source: ChunkSeq[u64]) -> u64 { for item in source { yield item; } }",
    );
    assert!(
        borrowed.diagnostics.iter().any(|d| d.code == "E0320"),
        "{:#?}",
        borrowed.diagnostics
    );
    let retained = parser::parse(
        r#"
gen fn items(sink source: ChunkSeq[u64]) -> u64 {
    let view: Slice[u64] = source.as_slice();
    for item in source { yield item; }
    yield view.len();
}
"#,
    );
    assert!(
        retained.diagnostics.iter().any(|d| d.code == "E0320"),
        "{:#?}",
        retained.diagnostics
    );
}

#[test]
fn generator_rejects_borrowing_a_noncopy_sequence_item_across_a_step() {
    const SOURCE: &str = r#"
affine struct Item { value: u64 }
fn values() -> ChunkSeq[Item] {
    let mut items = ChunkSeq::new[Item]();
    items.push(sink Item { value: 42 });
    items
}
gen fn items() -> u64 {
    PREFIX
    for item in SOURCE { yield item.value; }
}
"#;
    for (prefix, source) in [("", "values()"), ("let xs = values();", "xs")] {
        let checked = checked(&SOURCE.replace("PREFIX", prefix).replace("SOURCE", source));
        assert!(
            checked.diagnostics.iter().any(|d| d.code == "E1522"),
            "{:#?}",
            checked.diagnostics
        );
    }
}

#[test]
fn generator_suspends_in_sources_of_ordinary_loop_bodies() {
    let source = r#"
gen fn child() -> u64 { yield 11; yield 100; }
fn sequence() -> ChunkSeq[u64] {
    let mut items = ChunkSeq::new[u64]();
    items.push(12);
    items.push(13);
    items
}
gen fn parent() -> u64 {
    let mut total: u64 = 0;
    for item in { yield 2; child() } {
        total = wrapping_add(total, item);
        break;
    }
    for item in { yield 4; sequence() } {
        total = wrapping_add(total, item);
    }
    yield total;
}
fn main() -> u64 {
    let mut cursor = parent();
    let first = cursor.next().unwrap_or(100);
    let second = cursor.next().unwrap_or(100);
    let third = cursor.next().unwrap_or(100);
    let fused = cursor.next().unwrap_or(0);
    wrapping_add(first, wrapping_add(second, wrapping_add(third, fused)))
}
"#;
    assert_eq!(differential("generator_ordinary_loop_body", source), 42);
}

#[test]
fn generator_suspends_in_range_loops_and_stops_at_the_integer_limit() {
    let source = r#"
gen fn items() -> u64 {
    for value in 254u8..=255u8 {
        if value == 254 { continue; }
        yield widen_u64(value);
    }
    for value in 0u64..3 {
        if value == 2 { break; }
        yield value;
    }
}
fn main() -> u64 {
    let mut total: u64 = 0;
    for value in items() {
        total = wrapping_add(total, value);
    }
    total
}
"#;
    assert_eq!(differential("generator_range", source), 256);
}

#[test]
fn generator_resumes_through_branches_and_loops() {
    let source = r#"
gen fn items(limit: i64) -> i64 {
    let mut i = 0;
    while i < limit {
        i = wrapping_add(i, 1);
        if i == 2 { continue; }
        if i == 4 { break; }
        if i == 3 {
            let i: i64 = 10;
            yield i;
        } else {
            match (i, true) {
                (value, true) => { yield value; },
                (_, false) => { return; },
            }
        }
        yield wrapping_mul(i, 10);
    }
    yield i;
}
fn main() -> u64 {
    let mut values = items(8);
    let mut total: i64 = 0;
    for value in inout values {
        total = wrapping_add(total, value);
        break;
    }
    for value in inout values {
        total = wrapping_add(total, value);
    }
    for _ in inout values { total = 0; }
    wrapping_u64(total)
}
"#;
    assert_eq!(differential("generator_control_flow", source), 55);
}

#[test]
fn generator_resumes_inside_value_producing_bindings() {
    let source = r#"
gen fn items(enabled: bool) -> i64 {
    let base = if enabled {
        let number: i64 = 5;
        let _ = yield number;
        let value: i64 = wrapping_add(number, 10);
        value
    } else {
        15
    };
    let selected: Option[i64] = Option::Some(7);
    let total: i64 = match selected {
        Option::Some(amount) => {
            yield amount;
            wrapping_add(base, amount)
        },
        Option::None => base,
    };
    yield wrapping_add(total, 8);
}

fn main() -> i64 {
    let mut total: i64 = 0;
    for item in items(true) {
        total = wrapping_add(total, item);
    }
    total
}
"#;
    assert_eq!(differential("generator_binding", source), 42);
}

#[test]
fn generator_moves_affine_captures_and_locals_through_slots() {
    let source = r#"
gen fn lengths(sink input: ChunkSeq[u64]) -> u64 {
    yield input.len();
    let mut values: ChunkSeq[u64] = input;
    values.push(25);
    yield values.len();
    values.push(50);
    yield values.len();
}
fn main() -> u64 {
    let mut input = ChunkSeq::new[u64]();
    input.push(10);
    let mut source = lengths(sink input);
    let mut total: u64 = 0;
    for value in inout source {
        total = wrapping_add(total, value);
        break;
    }
    for value in inout source {
        total = wrapping_add(total, value);
    }
    total
}
"#;
    assert_eq!(differential("generator_affine_capture", source), 6);
}

#[test]
fn affine_generator_transfers_linear_items_to_consumers() {
    let source = r#"
linear struct Ticket { amount: u64 }
gen fn tickets() -> Ticket { yield Ticket { amount: 42 }; }
fn main() -> u64 {
    let mut amount: u64 = 0;
    for ticket in tickets() {
        let Ticket { amount: value } = ticket;
        amount = value;
    }
    amount
}
"#;
    assert_eq!(differential("generator_yields_linear_item", source), 42);
    let discarded = checked(
        "linear struct Ticket {} gen fn tickets() -> Ticket { yield Ticket {}; }
         fn main() { for _ in tickets() {} }",
    );
    assert!(discarded.diagnostics.iter().any(|d| d.code == "E0302"));
}

#[test]
fn linear_generator_transfers_linear_items_across_resumption() {
    const SOURCE: &str = r#"
linear struct Ticket { amount: u64 }
fn consume(sink ticket: Ticket) -> u64 {
    let Ticket { amount } = ticket;
    amount
}
linear gen fn tickets(sink last: Ticket) -> Ticket {
    let mut i: u64 = 0;
    while i < 2 {
        yield Ticket { amount: wrapping_add(i, 10) };
        i = wrapping_add(i, 1);
    }
    yield last;
}
linear gen fn delegated(sink last: Ticket) -> Ticket {
    yield from tickets(sink last);
}
fn main() -> u64 {
    let mut cursor = delegated(sink Ticket { amount: 21 });
    let mut total: u64 = 0;
    for ticket in inout cursor {
        total = consume(sink ticket);
        break;
    }
    for ticket in cursor {
        total = wrapping_add(total, consume(sink ticket));
    }
    total
}
"#;
    assert_eq!(differential("linear_generator_linear_items", SOURCE), 42);

    let discarded = checked(
        "linear struct Ticket {} linear gen fn tickets() -> Ticket { yield Ticket {}; }
         fn main() { for _ in tickets() {} }",
    );
    assert!(discarded.diagnostics.iter().any(|d| d.code == "E0302"));
    let drained = checked(
        "linear struct Ticket {} linear gen fn tickets() -> Ticket { yield Ticket {}; }
         fn main() { let cursor = tickets(); (sink cursor).drain(); }",
    );
    assert!(!drained.diagnostics.is_empty());
}

#[test]
fn affine_generator_rejects_a_suspended_linear_local() {
    let checked = checked(
        r#"
linear struct Token {}
fn finish(sink token: Token) {
    let Token {} = token;
}
gen fn items() -> u64 {
    let token: Token = Token {};
    yield 1;
    finish(sink token);
}
"#,
    );
    assert!(
        checked.diagnostics.iter().any(|d| d.code == "E0321"),
        "{:#?}",
        checked.diagnostics
    );
}

#[test]
fn generator_rejects_a_borrowed_affine_capture() {
    let checked = checked("gen fn lengths(in items: ChunkSeq[u64]) -> u64 { yield items.len(); }");
    assert!(
        checked.diagnostics.iter().any(|d| d.code == "E0320"),
        "{:#?}",
        checked.diagnostics
    );
}

#[test]
fn linear_generator_rejects_aborting_with_a_live_capture() {
    let source = r#"
linear struct Ticket {}
fn finish(sink ticket: Ticket) {
    let Ticket {} = ticket;
}
linear gen fn items(sink ticket: Ticket, abort: bool) -> u64 eff [Fail[RuntimeError]] {
    yield 1;
    if abort { Fail::raise(RuntimeError::DivisionByZero); }
    finish(sink ticket);
}
"#;
    let checked = checked(source);
    assert!(
        checked.diagnostics.iter().any(|d| d.code == "E0402"
            && source
                .get(d.span.clone())
                .is_some_and(|text| text.contains("Fail::raise"))),
        "{:#?}",
        checked.diagnostics
    );
}

#[test]
fn linear_generator_discharges_linear_captures_and_locals() {
    let source = r#"
linear struct Ticket { value: u64 }
fn finish(sink ticket: Ticket) -> u64 {
    let Ticket { value } = ticket;
    value
}
linear gen fn items(sink ticket: Ticket) -> u64 {
    let local: Ticket = Ticket { value: 2 };
    yield 20;
    yield finish(sink ticket);
    yield finish(sink local);
}
fn main() -> u64 {
    let mut total: u64 = 0;
    let ticket = Ticket { value: 20 };
    for value in items(sink ticket) {
        total = wrapping_add(total, value);
    }
    let mut another = items(sink Ticket { value: 50 });
    for _ in inout another { break; }
    (sink another).drain();
    total
}
"#;
    assert_eq!(differential("generator_linear_captures", source), 42);
}

#[test]
fn linear_generator_is_consumed_by_owned_iteration_and_drain() {
    let source = r#"
linear gen fn items(start: u64) -> u64 {
    yield start;
    yield wrapping_add(start, 2);
}
fn main() -> u64 {
    let mut total: u64 = 0;
    for value in items(20) {
        total = wrapping_add(total, value);
    }
    let mut remaining = items(0);
    for _ in inout remaining { break; }
    (sink remaining).drain();
    total
}
"#;
    assert_eq!(differential("linear_generator", source), 42);
}

#[test]
fn linear_generator_exhausts_owned_delegation() {
    let source = r#"
linear struct Ticket {}
linear gen fn child(sink ticket: Ticket) -> i64 {
    yield 10;
    let Ticket {} = ticket;
    yield 12;
}
linear gen fn parent() -> i64 {
    yield from child(sink Ticket {});
    yield 20;
}
fn main() -> i64 {
    let mut sum: i64 = 0;
    for item in parent() {
        sum = wrapping_add(sum, item);
    }
    sum
}
"#;
    assert_eq!(differential("linear_generator_delegation", source), 42);
}

#[test]
fn generic_generator_exhausts_specialized_child() {
    let source = r#"
linear gen fn once[T: mod copy](sink item: T) -> T { yield item; }
linear gen fn twice[U: mod copy](sink value: U) -> U {
    let child = once(value);
    yield from child;
    yield from once[U](value);
}
gen fn same[T: mod copy](sink first: T, sink second: T) -> T { yield first; yield second; }
gen fn inferred(x: u32) -> u32 { yield from same(0, x); }
fn main() -> u64 {
    let mut total: u64 = 0;
    for item in twice[u64](20) { total = total +% item; }
    for item in inferred(2) { total = total +% widen_u64(item); }
    total
}
"#;
    assert_eq!(differential("generic_generator_delegation", source), 42);
}

#[test]
fn linear_generator_rejects_owned_break_and_implicit_drop() {
    for body in ["for _ in items() { break; }", "let unused = items();"] {
        let checked = checked(&format!(
            "linear gen fn items() -> u64 {{ yield 1; }} fn main() {{ {body} }}"
        ));
        assert!(
            checked.diagnostics.iter().any(|d| d.code == "E0302"),
            "{body}: {:#?}",
            checked.diagnostics
        );
    }
}

#[test]
fn generator_fuses_on_failure() {
    let source = r#"
gen fn quotient(divisor: u64) -> u64 eff [Fail[RuntimeError]] {
    yield 84 / divisor;
    yield 42;
}
fn main() -> u64 {
    let mut source = quotient(0);
    let first = handle Fail[RuntimeError] in {
        match (inout source).next() {
            Option::Some(_) => 0,
            Option::None => 1,
        }
    } with {
        return value => value,
        raise(error, _) => 40,
    };
    let second = handle Fail[RuntimeError] in {
        match (inout source).next() {
            Option::Some(_) => 0,
            Option::None => 2,
        }
    } with {
        return value => value,
        raise(error, _) => 0,
    };
    wrapping_add(first, second)
}
"#;
    assert_eq!(differential("generator_fusion", source), 42);

    let delegated = r#"
gen fn child() -> u64 eff [Fail[u64]] {
    yield 20;
    Fail::raise(22);
}
gen fn parent() -> u64 eff [Fail[u64]] {
    yield from child();
    yield 100;
}
fn main() -> u64 {
    let mut source = parent();
    let first = handle Fail[u64] in {
        source.next().unwrap_or(0)
    } with {
        return value => value,
        raise(_, _) => 0,
    };
    let second = handle Fail[u64] in {
        source.next().unwrap_or(0)
    } with {
        return value => value,
        raise(error, _) => error,
    };
    let third = handle Fail[u64] in {
        source.next().unwrap_or(0)
    } with {
        return value => value,
        raise(_, _) => 1,
    };
    wrapping_add(first, wrapping_add(second, third))
}
"#;
    assert_eq!(differential("generator_delegated_fusion", delegated), 42);
}

#[test]
fn generator_lexical_boundaries() {
    let ordinary = "fn gen(n: i64) -> i64 { let yield = n; yield }";
    assert!(parser::parse(ordinary).diagnostics.is_empty());
    for (source, code) in [
        ("fn f() { yield 1; }", "E0222"),
        ("fn f() { yield from inout source; }", "E0222"),
        ("gen fn f() -> i64 { let k = || { yield 1; }; }", "E0222"),
        (
            "gen fn f() -> i64 { handle Fail[i64] in { yield 1; } with { raise(_, _) => (), }; }",
            "E0222",
        ),
        ("gen fn f() -> i64 { return 1; }", "E0220"),
        ("gen fn f(inout n: i64) -> i64 { yield n; }", "E0320"),
        ("gen fn f() -> i64 { yield from inout g(); }", "E0320"),
        (
            "gen fn f() -> u64 { let s: Str = \"name\"; yield 1; yield s.len(); }",
            "E0320",
        ),
    ] {
        let parsed = parser::parse(source);
        assert!(
            parsed.diagnostics.iter().any(|d| d.code == code),
            "{source}: expected {code}: {:#?}",
            parsed.diagnostics
        );
    }
}

/// Runs `main` in the evaluator, the JIT (optimizer on and off) and, where
/// a C compiler links, an executable; all must agree. The JIT must free
/// every sequence itself and never free one that is not live.
fn differential(name: &str, source: &str) -> u64 {
    let c = accepted(source);
    let evaluated = Runtime::new(&c.world)
        .run("main", vec![])
        .unwrap_or_else(|e| panic!("{name}: evaluator failed: {e}"))
        .to_string();
    for optimize in [true, false] {
        let stray = native_runtime::stray_frees();
        let jit = native::jit_with_options(&c.world, "main", optimize)
            .unwrap_or_else(|e| panic!("{name}: JIT (optimize {optimize}) failed: {e}"))
            .to_string();
        assert_eq!(
            jit, evaluated,
            "{name}: JIT (optimize {optimize}) vs evaluator"
        );
        assert_eq!(
            native_runtime::teardown_frees(),
            0,
            "{name}: JIT (optimize {optimize}) left sequences for teardown"
        );
        assert_eq!(
            native_runtime::stray_frees(),
            stray,
            "{name}: JIT (optimize {optimize}) freed a sequence that was not live"
        );
    }
    let expected: u64 = evaluated.parse().unwrap();
    if links() {
        let temp = Temp::new();
        let file = temp.0.join(format!("{name}.ves"));
        fs::write(&file, source).unwrap();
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
        assert_eq!(
            run.status.code(),
            Some((expected & 0xff) as i32),
            "{name}: executable stderr={}",
            String::from_utf8_lossy(&run.stderr)
        );
    }
    expected
}

#[test]
fn string_literal_arrays() {
    let source = r#"fn count(in s: Str) -> u64 { s.len() }
fn main() -> u64 {
    let mut n: u64 = 0;
    for s in ["a", "bc", "def"] {
        n = wrapping_add(n, count(s));
    }
    let mut first: u64 = 0;
    for s in ["skip", "xy", "stop", "never"] {
        if s == "skip" { continue; }
        if s == "stop" { break; }
        first = wrapping_add(first, wrapping_mul(s.len(), 100));
    }
    wrapping_add(n, first)
}
"#;
    assert_eq!(differential("literals", source), 6 + 200);
}

#[test]
fn sequences_slices_and_views() {
    let source = r#"fn sum(in s: Slice[u64]) -> u64 {
    let mut t: u64 = 0;
    for x in s { t = wrapping_add(t, x); }
    t
}
fn make(n: u64) -> ChunkSeq[u64] {
    let mut s: ChunkSeq[u64] = ChunkSeq::new();
    for i in 0..n { s.push(wrapping_mul(i, 1000)); }
    s
}
fn main() -> u64 {
    let mut xs: ChunkSeq[u64] = ChunkSeq::new();
    xs.push(1);
    xs.push(2);
    xs.push(3);
    let mut n: u64 = 0;
    for x in xs {
        for y in xs { n = wrapping_add(n, wrapping_mul(x, y)); }
    }
    n = wrapping_add(n, sum(xs[1..3]));
    for x in xs[0..2] { n = wrapping_add(n, wrapping_mul(x, 10)); }
    for x in xs.as_slice() { n = wrapping_add(n, x); }
    for x in make(3) { n = wrapping_add(n, x); }
    xs.push(4);
    for x in xs {
        if x == 2 { continue; }
        n = wrapping_add(n, wrapping_mul(x, 100000));
    }
    n
}
"#;
    // 36 + 5 + 30 + 6 + 3000 + 800000
    assert_eq!(differential("sequences", source), 803_077);
}

#[test]
fn arrays_fields_and_patterns() {
    let source = r#"struct Bag { items: ChunkSeq[u64], pairs: [(u64, u64); 2] }
impl Bag {
    fn total(in self) -> u64 {
        let mut t: u64 = 0;
        for x in self.items { t = wrapping_add(t, x); }
        for (a, b) in self.pairs { t = wrapping_add(t, wrapping_mul(a, b)); }
        t
    }
}
fn main() -> u64 {
    let a: [u64; 3] = [100, 200, 300];
    let mut n: u64 = 0;
    for v in a { n = wrapping_add(n, v); }
    for v in [1, 2, 3, 4] { n = wrapping_add(n, v); }
    let mut items: ChunkSeq[u64] = ChunkSeq::new();
    items.push(7);
    let bag = Bag { items: items, pairs: [(2, 3), (4, 5)] };
    wrapping_add(n, bag.total())
}
"#;
    assert_eq!(differential("arrays", source), 600 + 10 + 7 + 26);
}

#[test]
fn string_bytes() {
    let source = r#"fn bytes(in s: Str) -> u64 {
    let mut t: u64 = 0;
    for b in s.as_bytes() { t = wrapping_add(t, widen_u64(b)); }
    let v = s.as_bytes();
    for b in v[1..v.len()] { t = wrapping_add(t, widen_u64(b)); }
    t
}
fn main() -> u64 {
    let mut o = String::new();
    o.push_str("ab");
    let s = o;
    let mut t: u64 = 0;
    for b in s.as_bytes() { t = wrapping_add(t, widen_u64(b)); }
    wrapping_add(t, bytes("ab"))
}
"#;
    assert_eq!(differential("bytes", source), 195 + 195 + 98);
}

#[test]
fn non_copy_elements_are_lent() {
    let source = r#"fn count(in s: String) -> u64 { s.len() }
struct W { names: ChunkSeq[String] }
fn total(in w: W) -> u64 {
    let mut n: u64 = 0;
    for s in w.names { n = wrapping_add(n, count(s)); }
    n
}
fn main() -> u64 {
    let mut q: ChunkSeq[String] = ChunkSeq::new();
    let mut a = String::new();
    a.push_str("ab");
    let mut b = String::new();
    b.push_str("cde");
    q.push(sink a);
    q.push(sink b);
    let mut n: u64 = 0;
    for s in q {
        n = wrapping_add(n, count(s));
        if s == "ab" { n = wrapping_add(n, 100); }
    }
    for _ in q { n = wrapping_add(n, 1000); }
    let q2 = q;
    for s in q2[1..2] { n = wrapping_add(n, wrapping_mul(count(s), 10000)); }
    let w = W { names: q2 };
    wrapping_add(n, total(w))
}
"#;
    assert_eq!(differential("non_copy", source), 32110);
}

#[test]
fn rejected_loops() {
    for (body, code, needle) in [
        (
            "fn f() -> u64 { let mut xs: ChunkSeq[u64] = ChunkSeq::new(); for x in xs { xs.push(x); } 0 }",
            "E0301",
            "conflicts with the 'for' loop",
        ),
        (
            "fn f() -> u64 { let mut xs: ChunkSeq[u64] = ChunkSeq::new(); for x in xs { xs = ChunkSeq::new(); } 0 }",
            "E0301",
            "conflicts with the 'for' loop",
        ),
        (
            "fn g(sink s: ChunkSeq[u64]) -> u64 { s.len() }\nfn f() -> u64 { let xs: ChunkSeq[u64] = ChunkSeq::new(); let mut n = 0; for x in xs { n = g(xs); } n }",
            "E0301",
            "conflicts with the 'for' loop",
        ),
        (
            "fn f() -> u64 { let mut xs: ChunkSeq[u64] = ChunkSeq::new(); for x in xs[0..1] { xs.push(1); } 0 }",
            "E0301",
            "conflicts with the 'for' loop",
        ),
        (
            "fn f() -> u64 { let mut ys: ChunkSeq[String] = ChunkSeq::new(); for y in ys[0..0] { } 0 }",
            "E0213",
            "non-copy",
        ),
        (
            "fn take(sink s: String) -> u64 { s.len() }\nfn f() -> u64 { let ys: ChunkSeq[String] = ChunkSeq::new(); let mut n = 0; for y in ys { n = take(y); } n }",
            "E0305",
            "",
        ),
        (
            "fn f() -> u64 { let ys: ChunkSeq[(String, u64)] = ChunkSeq::new(); for (y, n) in ys { } 0 }",
            "E0213",
            "non-copy",
        ),
        ("fn f() -> u64 { for z in 5 { } 0 }", "E0213", "iterates"),
        // Calls are not static-text literals: an array of `Str` results is
        // not iterable (its elements would not be evaluated before the loop).
        (
            "fn name() -> Str { \"a\" }\nfn f() -> u64 { for s in [name(), name()] { } 0 }",
            "E0213",
            "non-copy",
        ),
        (
            "fn f() -> u64 { let mut q: ChunkSeq[Option[u64]] = ChunkSeq::new(); q.push(Option::None); for Option::Some(x) in q { } 0 }",
            "E0210",
            "irrefutable",
        ),
        (
            "fn f() -> u64 { let a: [Option[u64]; 2] = [Option::None, Option::None]; for Option::Some(x) in a { } 0 }",
            "E0210",
            "irrefutable",
        ),
    ] {
        let c = checked(&format!("{body}\nfn main() -> u64 {{ 0 }}"));
        assert!(
            c.diagnostics
                .iter()
                .any(|d| d.code == code && d.message.contains(needle)),
            "{body}: expected {code} ({needle}): {:#?}",
            c.diagnostics
        );
    }
}
