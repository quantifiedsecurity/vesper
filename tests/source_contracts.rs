//! Source through Place IR, evaluator, native JIT and object emission.
use vesper::{check, ir, native, parser, runtime::Runtime};

fn checked(source: &str) -> check::Checked {
    let parsed = parser::parse(source);
    assert!(
        parsed.diagnostics.is_empty(),
        "{source}: {:?}",
        parsed.diagnostics
    );
    check::check(&parsed.module)
}

fn accept(source: &str) -> check::World {
    let c = checked(source);
    assert!(c.diagnostics.is_empty(), "{source}: {:#?}", c.diagnostics);
    assert!(vesper::ir_check::validate(&c.world, &ir::lower(&c)).is_empty());
    c.world
}

fn reject(source: &str, code: &str) {
    let c = checked(source);
    assert!(
        c.diagnostics.iter().any(|d| d.code == code),
        "{source}: {:#?}",
        c.diagnostics
    );
}

fn agree(source: &str, expected: &str) -> check::World {
    let world = accept(source);
    for optimize in [false, true] {
        let mut runtime = Runtime::new(&world);
        runtime.optimize = optimize;
        assert_eq!(runtime.run("main", vec![]).unwrap().to_string(), expected);
        assert_eq!(
            native::jit_with_options(&world, "main", optimize)
                .unwrap_or_else(|err| panic!("optimize={optimize}: {err}"))
                .to_string(),
            expected
        );
    }
    world
}

fn clif_body<'a>(clif: &'a str, name: &str) -> &'a str {
    clif.split_once(&format!("; {name}\n"))
        .unwrap()
        .1
        .split("\n; ")
        .next()
        .unwrap()
}

#[test]
fn whole_constructor_writes_straight_to_the_caller() {
    let world = agree(
        "struct Pair { a: u64, b: u64 }
        fn make(out dst: Pair) { dst = Pair { a: 31, b: 44 }; }
        fn main() -> u64 { let mut x: Pair; make(out x); wrapping_add(x.a, x.b) }",
        "75",
    );
    let (_, clif) = native::object_with_options(&world, "main", None, true).unwrap();
    let body = clif_body(&clif, "make");
    assert_eq!(body.matches("store ").count(), 2, "{body}");
    for forbidden in ["explicit_slot", "load.", "call "] {
        assert!(!body.contains(forbidden), "{body}");
    }
}

#[test]
fn nested_destination_and_forwarding() {
    agree(
        "struct Pair { a: u64, b: u64 }
        struct Nested { pair: Pair, c: u64 }
        fn set(out x: u64) { x = 7; }
        fn fill(out dst: Nested, flag: bool) {
            if flag { dst.pair.a = 2; } else { dst.pair.a = 3; };
            set(out dst.pair.b);
            dst.c = 1;
        }
        fn main() -> u64 {
            let mut dst: Nested;
            fill(out dst, true);
            wrapping_add(dst.pair.a, wrapping_add(dst.pair.b, dst.c))
        }",
        "10",
    );
}

#[test]
fn indexed_loans_and_disjoint_slices() {
    agree(
        "fn set(out value: u8, n: u8) { value = n; }
        fn fill(out xs: [u8; 4]) {
            for i in 0..4 { set(out xs[i], 7); }
        }
        fn main() -> u8 { let mut xs: [u8; 4]; fill(out xs); wrapping_add(xs[0], xs[3]) }",
        "14",
    );
    let source = "fn halves(out left: [u64; 2], out right: [u64; 2]) {
            left = [1, 2]; right = [3, 4];
        }
        fn fill(out dst: [u64; 4]) { halves(out dst[0..2], out dst[2..4]); }
        fn main() -> u64 { let mut a: [u64; 4]; fill(out a); wrapping_add(a[1], a[3]) }";
    agree(source, "6");
    agree(&source.replace("0..2", "..2").replace("2..4", "2.."), "6");
    agree(&source.replace("[u64; 2]", "Slice[u64, @2]"), "6");
    agree(&source.replace("[u64; 2]", "Slice[u64, @(2)]"), "6");
    reject("fn bad(out xs: Slice[u8, @0]) {}", "E1595");
    reject("fn bad(out xs: Slice[u8, @9999999]) {}", "E1595");
    reject(&source.replace("2..4", "1..3"), "E0301");
    for body in [
        "let mut i: u64 = 0; i = 1; set(out dst[i]);",
        "set(out dst[k]);",
        "for i in 0..3 { set(out dst[i]); }",
    ] {
        reject(
            &format!(
                "fn set(out n: u8) {{ n = 1; }}
            fn init(out dst: [u8; 2], k: u64) {{ {body} }}"
            ),
            "E1595",
        );
    }
}

#[test]
fn nested_slice_loans_use_absolute_indices() {
    let program = "fn set(out a: u8, out b: u8) { a = 1; b = 2; }
        fn rest(out dst: [u8; 2]) { dst = [3,4]; }
        fn init(out xs: [u8; 4]) {
            set(out xs[..2][0], out xs[1..3][0]);
            rest(out xs[1..][1..3]);
        }
        fn main() -> u8 {
            let mut xs: [u8; 4];
            init(out xs);
            wrapping_add(xs[1],xs[3])
        }";
    agree(program, "6");
    let indexed = "fn set(out x: u8) { x = 4; }
        fn fill(out xs: [u8; 4]) {
            xs[0] = 1;
            for i in 0..2 { set(out xs[1..3][i]); }
            xs[3] = 2;
        }
        fn main() -> u8 {
            let mut xs: [u8; 4];
            fill(out xs);
            wrapping_add(xs[2], xs[3])
        }";
    agree(indexed, "6");
    reject(&indexed.replace("1..3", "1..2"), "E1595");
    reject(&program.replace("xs[..2][0]", "xs[..2][1]"), "E0301");
    for bad in ["xs[..2][2]", "xs[..5][0]", "xs[3..][1]"] {
        assert!(
            !checked(&program.replace("xs[..2][0]", bad))
                .diagnostics
                .is_empty()
        );
    }
}

#[test]
fn array_and_slice_coverage() {
    agree(
        "fn init(out xs: [u64; 6]) {
        for i in 0..3 { xs[i] = 5; }
        for i in 3..=5 { xs[i] = 7; }
    }
    fn main() -> u64 { let mut xs: [u64; 6]; init(out xs); wrapping_add(xs[0], xs[5]) }",
        "12",
    );
    for body in [
        "for i in 0..3 { xs[i] = 5; }",
        "for i in 0..4 { if flag { break; }; xs[i] = 5; }",
        "for i in 0..4 { if flag { continue; }; xs[i] = 5; }",
        "for i in 0..4 { xs[0] = 5; }",
    ] {
        reject(
            &format!("fn init(out xs: [u64; 4], flag: bool) {{ {body} }}"),
            "E1595",
        );
    }
    agree(
        "fn fill(out x: [u64; 2]) { x[1] = 3; x[0] = 2; }
        fn one(out x: u64) { x = 1; }
        fn main() -> u64 {
            let mut xs: [u64; 4];
            one(out xs[0]);
            fill(out xs[1..3]);
            xs[3] = 4;
            wrapping_add(wrapping_add(xs[1], xs[2]), wrapping_add(xs[0], xs[3]))
        }",
        "10",
    );
    agree(
        "fn front(out x[..2]: [u64; 4]) { x[1] = 3; x[0] = 2; }
        fn back(out x[2,3]: [u64; 4]) { x[2] = 4; x[3] = 5; }
        fn main() -> u64 {
            let mut xs: [u64; 4];
            front(out xs);
            back(out xs);
            wrapping_add(xs[1], xs[3])
        }",
        "8",
    );
    for body in [
        "x[0] = 1;",
        "x[0] = 1; x[0] = 2;",
        "x[0] = 1; x[1] = 2; x[2] = 3;",
    ] {
        reject(
            &format!("fn init(out x[0..2]: [u64; 3]) {{ {body} }}"),
            "E1595",
        );
    }
}

#[test]
fn cfg_paths_shadowing_and_early_exits() {
    accept(
        "fn fill(out dst: u64, flag: bool) {
        if flag { dst = 1; return; };
        match flag { true => { dst = 2; }, false => { dst = 3; } }
    }",
    );
    accept("fn fill(out dst: u8) { loop { dst = 1; break; } }");
    accept(
        "fn step() -> Result[u8,u64] { Err(2) }
        fn fill(out dst: u8) eff [Fail[u64]] { let n = step()?; dst = n; }",
    );
    for body in [
        "if b { dst = 1; };",
        "if b { return; }; dst = 2;",
        "if b { dst = 2; }; dst = 1;",
        "dst = 2; dst = 1;",
        "dst = 2; let v = dst;",
        "dst += 2;",
        "let mut dst: u8 = 0; dst = 1;",
        "loop { dst = 1; if b { break; }; }",
        "match b { true => { dst = 1; }, false => {} };",
    ] {
        reject(
            &format!("fn fill(out dst: u8, b: bool) {{ {body} }}"),
            "E1595",
        );
    }
}

#[test]
fn unwinding_cannot_abandon_a_linear_product() {
    let source = "linear struct Token { id: u8 }
        struct Packet { token: Token, tag: u8 }
        fn step() -> Result[u8,u64] { Err(2) }
        fn fill(out dst: Packet) eff [Fail[u64]] {
            dst.tag = step()?;
            dst.token = Token { id: 1 };
        }";
    accept(source);
    reject(
        &source.replace(
            "dst.tag = step()?;\n            dst.token = Token { id: 1 };",
            "dst.token = Token { id: 1 }; dst.tag = step()?;",
        ),
        "E1595",
    );
}

#[test]
fn out_is_exclusive_and_never_an_input() {
    for body in [
        "let mut x: u64; x",
        "let mut x: u64; fill(inout x); x",
        "let mut x: u64; use_it(inout x); x",
        "let mut x = 1u64; fill(out x); x",
        "let mut x = 1u64; use_it(out x); x",
        "let mut x: u64; fill(out x); fill(out x); x",
    ] {
        reject(
            &format!(
                "fn fill(out v: u64) {{ v = 1; }}
            fn use_it(inout v: u64) {{ v = 1; }}
            fn main() -> u64 {{ {body} }}"
            ),
            "E1595",
        );
    }
    agree(
        "fn fill(out x: u64) { x = 7; }
        fn main() -> u64 { let mut x: u64; fill(out x); x }",
        "7",
    );
    reject(
        "fn fill(out a: u64, out b: u64) { a = 7; b = 8; }
        fn main() { let mut x: u64; fill(out x, out x); }",
        "E0301",
    );
}

#[test]
fn isolated_and_public_boundaries_keep_the_contract() {
    let world = accept("fn init(out dst: u8) { dst = 1; }");
    let invalid = parser::parse("fn init(out dst: u8) {}");
    let [vesper::ast::Item::Function(f)] = &invalid.module.items[..] else {
        panic!("expected function")
    };
    assert!(
        world
            .check_isolated_item(f)
            .iter()
            .any(|d| d.code == "E1595")
    );
    let exports = std::collections::BTreeSet::from(["init".to_owned()]);
    assert!(native::export::plan(&world, &exports, "demo").is_err());
    let world = accept("fn trusted(x: { n: i64 | n > 0 }) -> i64 { x }");
    assert!(native::WordFunction::compile(&world, "trusted", true).is_err());
    assert!(
        Runtime::new(&world)
            .run("trusted", vec![vesper::runtime::Value::Int(0)])
            .is_err()
    );
}

fn solver_available() -> bool {
    const REQUIRED: &str = "VESPER_REQUIRE_BITWUZLA";
    let available = std::process::Command::new("bitwuzla")
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success());
    assert!(
        available || std::env::var_os(REQUIRED).is_none(),
        "the required Bitwuzla CLI is missing"
    );
    available
}

#[test]
fn scalar_subtyping_and_checked_postconditions() {
    let program = "type Small = { v: u8 | v < 10 };
        fn bump(inout x: Small ~> { v: u8 | v == x + 1 }) { x = x + 1; }
        fn consume(x: { n: u8 | n == 5 }) -> u8 { x }
        fn main() -> u8 { let mut x: u8 = 4; bump(inout x); consume(x) }";
    if !solver_available() {
        reject(program, "E1599");
        return;
    }
    agree(program, "5");
    reject(&program.replace("x = x + 1", "x = 1"), "E1599");
    reject(&program.replace("u8 = 4", "u8 = 10"), "E1599");
    reject(&program.replace("consume(x)", "x = 4; consume(x)"), "E1599");
    // A write on just one edge invalidates the incoming fact (#497).
    reject(
        "fn set(inout x: u8 ~> { n: u8 | n == 255 }) { x = 255; }
        fn f(flag: bool) -> u8 {
            let mut x: u8 = 5;
            if flag { set(inout x); };
            x + 1
        }",
        "E0401",
    );
    reject(
        "fn f(x: {v: u8 | v == 255}) -> {n: u8 | n == x + 1} { 0 }",
        "E1599",
    );
    accept("fn f(x: {v: u8 | v == 255}) -> {n: u8 | n == x +% 1} { 0 }");
    accept("fn f(x: u8) -> { n: u8 | n == x +% 1 } { wrapping_add(x, 1) }");
    accept(
        "fn f() -> { n: u128 | n == 340282366920938463463374607431768211455 } {
        340282366920938463463374607431768211455
    }",
    );
}

#[test]
fn sibling_facts_refer_to_the_entry_snapshot() {
    if !solver_available() {
        return;
    }
    let source = "type Small = { v: u8 | v < 10 };
        fn advance(inout x: Small ~> { v: u8 | v == x + 1 }) { x = x + 1; }
        fn old(inout x: Small ~> { v: u8 | v == x + 1 }, copy: { n: u8 | n == x })
            -> { n: u8 | n == x } { advance(inout x); copy }
        fn main() -> u8 {
            let mut x: u8 = 4;
            let y = old(inout x, 4);
            wrapping_add(y, x)
        }";
    agree(source, "9");
    reject(
        &source.replace("advance(inout x); copy", "advance(inout x); x"),
        "E1599",
    );
    reject(
        &source.replace("old(inout x, 4)", "old(inout x, 5)"),
        "E1599",
    );
    agree(
        "fn fill(out x: { v: u8 | v == 5 }) { x = 5; }
        fn main() -> { v: u8 | v == 5 } { let mut x: u8; fill(out x); x }",
        "5",
    );
}

#[test]
fn strong_updates_replace_only_the_borrowed_subtree() {
    if !solver_available() {
        return;
    }
    let program = "struct Cell { n: u8, tag: u16 }
        struct State { cell: Cell, sibling: u8 }
        fn advance(inout x: u8 ~> { n: u8 | n == x +% 1 }) { x = wrapping_add(x, 1); }
        fn update(inout s: State ~> { t: State |
            t.cell.n == s.cell.n +% 1 && t.sibling == s.sibling && t.cell.tag == s.cell.tag }) {
            advance(inout s.cell.n);
        }
        fn main() -> { n: u8 | n == 9 } {
            let mut s = State { cell: Cell { n: 4, tag: 7 }, sibling: 4 };
            let saved = s.cell.n;
            update(inout s);
            wrapping_add(s.cell.n, saved)
        }";
    agree(program, "9");
    reject(
        &program.replace(
            "advance(inout s.cell.n);",
            "advance(inout s.cell.n); s.cell.tag = 0;",
        ),
        "E1599",
    );
    reject(
        &program.replace(
            "advance(inout s.cell.n);",
            "advance(inout s.cell.n); s.sibling = s.cell.n;",
        ),
        "E1599",
    );
    reject(
        &program.replace(
            "update(inout s);",
            "update(inout s); s.cell = Cell { n: 4, tag: 7 };",
        ),
        "E1599",
    );
}

#[test]
fn strong_updates_track_owned_box_payloads() {
    if !solver_available() {
        return;
    }
    let source = "fn replace(inout b: Box[u8] ~> { v: Box[u8] |
        match v { Box(after) => after == 6 } }) {
            b = Box::new(6);
        }
        fn main() -> { x: u8 | x == 6 } {
            let mut b = Box::new(4u8);
            replace(inout b);
            let Box(v) = b;
            v
        }";
    agree(source, "6");
    reject(&source.replace("Box::new(6)", "Box::new(5)"), "E1599");
    reject(&source.replace("x == 6", "x == 4"), "E1599");
    reject(&source.replace("match v", "match b"), "E1599");
    accept(
        "fn keep(inout b: Box[u8] ~> { v: Box[u8] |
        match v { Box(n) => match b { Box(old) => old == n } } }) {}",
    );
}

#[test]
fn strong_updates_and_unwinding() {
    let source = "fn step() -> Result[u8,u64] { Err(2) }
        fn update(inout x: u8 ~> { n: u8 | n == 4 }) eff [Fail[u64]] {
            x = 5;
            let y = step()?;
            x = 4;
        }";
    reject(source, "E0402");
    if solver_available() {
        let stationary = source.replace("u8 ~> ", "");
        reject(&stationary, "E1599");
        accept(&stationary.replace("x = 5", "x = 4"));
    }
}

#[test]
fn proofs_follow_bounded_destination_loops() {
    if !solver_available() {
        return;
    }
    let program = "fn put(out x: { v: u8 | v == 6 }) { x = 6; }
        fn init(out a: { xs: [u8; 3] | xs[0] == 6 && xs[1] == 6 && xs[2] == 6 }) {
            for i in 0..3 { put(out a[i]); }
        }
        fn main() -> { v: u8 | v == 6 } { let mut a: [u8; 3]; init(out a); a[1] }";
    agree(program, "6");
    agree(&program.replace("a[i]", "a[..][i]"), "6");
    reject(&program.replace("xs[2] == 6", "xs[2] == 7"), "E1599");
    reject(&program.replace("put(out a[i]);", "a[i] = 5;"), "E1599");
}

#[test]
fn array_strong_updates_preserve_siblings_and_snapshots() {
    if !solver_available() {
        return;
    }
    let source = "fn set(inout xs: [u8; 2] ~> { v: [u8; 2] | v[0] == xs[0] && v[1] == 7 }) {
            xs[1] = 7;
        }
        fn main() -> { n: u8 | n == 11 } {
            let mut xs: [u8; 2] = [4, 5];
            set(inout xs);
            wrapping_add(xs[0], xs[1])
        }";
    agree(source, "11");
    reject(&source.replace("xs[1] = 7;", "xs[0] = 7;"), "E1599");
    reject(&source.replace("== 7", "== 8"), "E1599");
    let dynamic = "fn set(inout xs: [u8; 2] ~> { v: [u8; 2] |
        (i == 0 || v[0] == xs[0]) && (i == 1 || v[1] == xs[1]) }, i: u64) {
            if i < 2 { xs[i] = 7; };
        }";
    accept(dynamic);
    reject(&dynamic.replace("xs[i] = 7;", "xs[0] = 7;"), "E1599");
    reject(&source.replace("v[0]", "v[2]"), "E1599");
    agree(
        "fn fill(out xs: { v: [u8; 2] | v[0] == 5 && v[1] == 7 }) {
            xs[0] = 5; xs[1] = 7;
        }
        fn main() -> { v: u8 | v == 11 } {
            let mut a: [u8; 3];
            a[0] = 4;
            fill(out a[1..]);
            wrapping_add(a[0], a[2])
        }",
        "11",
    );
}

#[test]
fn predicates_are_typed_and_fail_closed() {
    assert_eq!(
        checked("fn update(inout x: u64 ~> u8) {}")
            .diagnostics
            .len(),
        1
    );
    for src in [
        "fn f(x: { v: u8 | v > 256 }) {}",
        "fn f(x: { v: u8 | v + 1 }) {}",
        "fn f(x: { v: u8 | typo > 1 }) {}",
        "fn f(x: { v: u8 | evil(v) }) {}",
        "fn f(x: u8 ~> {v: u8 | v == 1}) {}",
        "fn f(inout x: u8 ~> {v: u16 | v != 0}) {}",
        "fn f(x: {v: u8 | v > 0}) {} fn g() { let h = f; h(0); }",
    ] {
        reject(src, "E1599");
    }
    if !solver_available() {
        return;
    }
    agree(
        "type Aligned = { n: u64 | (n & 63) == 0 && n > 0 };
        fn get(x: Aligned) -> { y: u64 | y != 0 } { x }
        fn main() -> u64 { let size: Aligned = 128; get(size) }",
        "128",
    );
    accept("fn f(x: i8) -> { v: i8 | v >= 0 } { if x < 0 { 0 } else { x } }");
    reject("fn f(x: i8) -> { v: i8 | v >= 0 } { x }", "E1599");
    accept("fn flip(x: u8) -> { n: u8 | n == ~x } { ~x }");
    accept("fn widen(x: i8) -> { n: i16 | n >= -128 && n <= 127 } { widen_i16(x) }");
    accept(
        "fn safe(x: i8) -> { n: i8 | x == -128 || n == -x } {
        if x == -128 { 0 } else { wrapping_sub(0i8, x) }
    }",
    );
    reject(
        "fn neg(x: i8) -> { n: i8 | n == -x } { wrapping_sub(0i8, x) }",
        "E1599",
    );
    accept("fn total(x: u8) -> { n: u8 | x == 0 || n == x / x } { 1 }");
    reject("fn partial(x: u8) -> { n: u8 | n == x / x } { 1 }", "E1599");
}

#[test]
fn tmc_mixes_direct_tail_calls_with_small_enum_constructors() {
    let world = agree(
        "enum Chain { End, More(Box[Chain]) }
        fn prior(n: u64) -> u64 { wrapping_sub(n, 1) }
        fn build(n: u64) -> Chain {
            if n == 0 { return Chain::End; };
            if n == 1 { return build(0); };
            return Chain::More(Box::new(build(prior(n))));
        }
        fn main() -> u64 {
            match build(3) { Chain::End => 0, Chain::More(Box(xs)) =>
                match xs { Chain::End => 1, Chain::More(_) => 2 } }
        }",
        "2",
    );
    let (_, clif) = native::object_with_options(&world, "main", None, true).unwrap();
    let body = clif_body(&clif, "build");
    // Only prior() and the box allocator remain. Both recursive edges jump.
    assert_eq!(body.matches("call fn").count(), 2, "{body}");
    assert!(body.matches("jump block").count() >= 2, "{body}");
}

#[test]
fn tmc_advances_a_borrowed_list_without_consuming_it() {
    let world = agree(
        "enum List { Nil, Cons(u64, Box[List]) }
        fn map(in xs: List) -> List {
            match xs {
                List::Nil => List::Nil,
                List::Cons(n, Box(tail)) => List::Cons(wrapping_add(n, 1), Box::new(map(in tail)))
            }
        }
        fn first_two(in xs: List) -> u64 {
            match xs { List::Nil => 0, List::Cons(n, Box(t)) =>
                match t { List::Nil => 0, List::Cons(m, _) => wrapping_add(n,m) } }
        }
        fn main() -> u64 {
            let xs = List::Cons(4, Box::new(List::Cons(5, Box::new(List::Nil))));
            let ys = map(in xs);
            wrapping_add(first_two(in xs), first_two(in ys))
        }",
        "20",
    );
    let (_, clif) = native::object_with_options(&world, "main", None, true).unwrap();
    let body = clif_body(&clif, "map");
    assert_eq!(body.matches("call fn").count(), 1, "{body}");
}

#[test]
fn tmc_emits_nested_constructors_and_trailing_fields_in_order() {
    let world = agree(
        "enum List { Nil, Cons(Box[List], u64) }
        fn build(n: u64) -> List {
            if n == 0 { List::Nil } else {
                List::Cons(Box::new(List::Cons(Box::new(build(wrapping_sub(n, 1))), 7)), n)
            }
        }
        fn main() -> u64 {
            match build(3) { List::Nil => 0, List::Cons(Box(rest), x) =>
                match rest { List::Nil => 0, List::Cons(_, y) => wrapping_sub(y, x) } }
        }",
        "4",
    );
    let (_, clif) = native::object_with_options(&world, "main", None, true).unwrap();
    let body = clif_body(&clif, "build");
    // Both allocations remain. There is no recursion on the native stack.
    assert_eq!(body.matches("call fn").count(), 2, "{body}");
}

#[test]
fn tail_modulo_cons_builds_a_boxed_spine() {
    let source = "enum List { Nil, Cons(u64, Box[List]) }
        fn build(n: u64) -> List {
            if n == 0 { List::Nil } else {
                List::Cons(n, Box::new(build(wrapping_sub(n, 1))))
            }
        }
        fn main() -> u64 {
            let xs = build(12);
            match xs { List::Nil => 0, List::Cons(n, Box(rest)) =>
                match rest { List::Nil => 0, List::Cons(m, _) => wrapping_add(n,m) } }
        }";
    let world = agree(source, "23");
    let (_, clif) = native::object_with_options(&world, "main", None, true).unwrap();
    let body = clif_body(&clif, "build");
    // One allocation call remains, the recursive call became a backedge.
    assert_eq!(body.matches("call fn").count(), 1, "{body}");
}
