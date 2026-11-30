//! Module constants `const NAME: T = e;` (manuscript §2.2, P3b gaps lane 6,
//! #1091): scalars, copy structs, tuples and array tables, read the same in
//! the evaluator, the JIT and objects, with constant tables in read-only
//! data natively.
use std::{
    fs,
    path::PathBuf,
    process::Command,
    sync::atomic::{AtomicU64, Ordering},
};
use vesper::{check, native, parser, runtime::Runtime};

static NEXT: AtomicU64 = AtomicU64::new(0);

struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!(
            "vesper-const-items-{}-{}",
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
    assert!(p.diagnostics.is_empty(), "{source}\n{:?}", p.diagnostics);
    check::check(&p.module)
}

fn accepted(source: &str) -> check::Checked {
    let c = checked(source);
    let shown: Vec<_> = c
        .diagnostics
        .iter()
        .map(|d| format!("{}: {} at `{}`", d.code, d.message, &source[d.span.clone()]))
        .collect();
    assert!(c.diagnostics.is_empty(), "{source}\n{shown:#?}");
    c
}

fn rejects(source: &str, code: &str) {
    let c = checked(source);
    assert!(
        c.diagnostics.iter().any(|d| d.code == code),
        "expected {code} for {source}: {:?}",
        c.diagnostics
    );
}

fn links_executables() -> bool {
    cfg!(unix)
        && Command::new("cc")
            .arg("--version")
            .output()
            .is_ok_and(|o| o.status.success())
}

fn executable_status(name: &str, source: &str) -> Option<i32> {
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
    Command::new(&exe).output().unwrap().status.code()
}

fn differential(name: &str, source: &str, expected: u64) {
    let c = accepted(source);
    for optimize in [true, false] {
        let mut runtime = Runtime::new(&c.world);
        runtime.optimize = optimize;
        let value = runtime
            .run("main", vec![])
            .unwrap_or_else(|e| panic!("{name}: evaluator (optimize {optimize}) failed: {e}"))
            .to_string();
        assert_eq!(
            value,
            expected.to_string(),
            "{name}: evaluator (optimize {optimize})"
        );
        let jit = native::jit_with_options(&c.world, "main", optimize)
            .unwrap_or_else(|e| panic!("{name}: JIT (optimize {optimize}) failed: {e}"))
            .to_string();
        assert_eq!(
            jit,
            expected.to_string(),
            "{name}: JIT (optimize {optimize})"
        );
    }
    for target in ["x86_64-unknown-linux-gnu", "aarch64-unknown-linux-gnu"] {
        native::object_for_target(&c.world, "main", Some(target))
            .unwrap_or_else(|e| panic!("{name}: {target} object failed: {e}"));
    }
    if links_executables() {
        assert_eq!(
            executable_status(name, source),
            Some((expected & 0xff) as i32),
            "{name}: executable"
        );
    }
}

#[test]
fn scalar_struct_and_table_constants() {
    differential(
        "constants",
        "copy struct Range { lo: u64, hi: u64 }
const LIMIT: u64 = 3;
const NEG: i64 = -5;
const ON: bool = true;
const SPAN: Range = Range { lo: 10, hi: 20 };
const PAIR: (u64, i64) = (7, -2);
const TABLE: [u64; 5] = [1, 10, 100, 1000, 10000];
const RANGES: [Range; 2] = [Range { lo: 1, hi: 2 }, SPAN];
fn look(i: u64) -> u64 { if i < 5 { TABLE[i] } else { 0 } }
fn main() -> u64 {
    let a = wrapping_add(LIMIT, look(4));
    let b = if ON { SPAN.hi } else { 0 };
    let (p0, p1) = PAIR;
    let c = wrapping_add(p0, wrapping_u64(wrapping_add(NEG, wrapping_sub(10, p1))));
    let d = wrapping_add(RANGES[1].lo, RANGES[0].hi);
    wrapping_add(wrapping_add(a, b), wrapping_add(c, d))
}",
        3 + 10000 + 20 + (7 + 7) + (10 + 2),
    );
}

#[test]
fn a_table_copied_into_a_mutable_local_is_not_shared() {
    differential(
        "copied",
        "const TABLE: [u64; 4] = [1, 2, 3, 4];
fn main() -> u64 {
    let mut t = TABLE;
    t[0] = 77;
    let u = TABLE;
    wrapping_add(wrapping_add(t[0], TABLE[0]), u[0])
}",
        77 + 1 + 1,
    );
}

#[test]
fn a_large_table_is_read_in_place_everywhere() {
    let values = (0..256u64).map(|i| (i * 37) % 251).collect::<Vec<_>>();
    let table = values
        .iter()
        .map(u64::to_string)
        .collect::<Vec<_>>()
        .join(", ");
    let source = format!(
        "const TABLE: [u64; 256] = [{table}];
fn sum() -> u64 {{
    let mut s: u64 = 0;
    for i in 0..256 {{
        s = wrapping_add(s, TABLE[i]);
    }}
    s
}}
fn closure() -> u64 {{
    let f = |i: u64| -> u64 {{ if i < 256 {{ TABLE[i] }} else {{ 0 }} }};
    f(255)
}}
fn main() -> u64 {{ wrapping_add(sum(), closure()) }}"
    );
    differential("large", &source, values.iter().sum::<u64>() + values[255]);
    // Natively the reads are loads from read-only data, not a rebuilt table.
    let c = accepted(&source);
    let object = native::object(&c.world, "main").unwrap().0;
    let needle = values[1..9]
        .iter()
        .flat_map(|v| v.to_ne_bytes())
        .collect::<Vec<_>>();
    assert!(
        object.windows(needle.len()).any(|w| w == needle.as_slice()),
        "the table is in the object's data"
    );
}

#[test]
fn constants_refer_to_constants() {
    differential(
        "chained",
        "const A: [u64; 2] = [5, 6];
const B: [[u64; 2]; 2] = [A, [7, 8]];
const C: u64 = 4;
fn main() -> u64 {
    let i: u64 = 1;
    wrapping_add(B[i][0], wrapping_add(B[0][i], C))
}",
        7 + 6 + 4,
    );
}

#[test]
fn initializers_must_be_constant_and_names_unique() {
    rejects(
        "fn f() -> u64 { 1 } const A: u64 = f(); fn main() -> u64 { A }",
        vesper::arrays::NOT_CONSTANT,
    );
    rejects(
        "const Some: u64 = 1; fn main() -> u64 { 0 }",
        vesper::arrays::CONST_NAME,
    );
    rejects("const A: u64 = true; fn main() -> u64 { A }", "E0200");
    // A constant is a value, not a place.
    rejects(
        "const A: [u64; 2] = [1, 2]; fn main() -> u64 { A[0] = 3; 0 }",
        "E0300",
    );
}

#[test]
fn constant_initializer_cycles_are_rejected() {
    rejects(
        "const A: u64 = A; fn main() -> u64 { 0 }",
        vesper::arrays::NOT_CONSTANT,
    );
    rejects(
        "const A: u64 = B; const B: u64 = A; fn main() -> u64 { A }",
        vesper::arrays::NOT_CONSTANT,
    );

    let temp = Temp::new();
    let dir = &temp.0;
    fs::create_dir_all(dir.join("src")).unwrap();
    fs::write(
        dir.join("Loom.toml"),
        "[package]\nname = \"@demo/consts\"\nversion = \"0.1.0\"\nedition = \"2026\"\n",
    )
    .unwrap();
    fs::write(
        dir.join("src/main.ves"),
        "use self::tables::{B};\npub const A: u64 = B;\nfn main() -> u64 { 0 }\n",
    )
    .unwrap();
    fs::write(dir.join("src/tables.ves"), "pub const B: u64 = super::A;\n").unwrap();
    let assembled = vesper::packages::load(dir).unwrap();
    assert!(assembled.ok(), "{:?}", assembled.diagnostics);
    let checked = check::check(&assembled.module);
    assert!(checked.diagnostics.iter().any(|d| {
        d.code == vesper::arrays::NOT_CONSTANT && d.message.contains("cyclic initializer")
    }));
}

#[test]
fn constants_of_a_non_root_package_module_are_read_in_place() {
    let temp = Temp::new();
    let dir = &temp.0;
    fs::create_dir_all(dir.join("src")).unwrap();
    fs::write(
        dir.join("Loom.toml"),
        "[package]\nname = \"@demo/consts\"\nversion = \"0.1.0\"\nedition = \"2026\"\n",
    )
    .unwrap();
    fs::write(
        dir.join("src/main.ves"),
        "use self::tables::look;\nconst BASE: u64 = 1000;\nfn main() -> u64 { wrapping_add(BASE, look(2)) }\n",
    )
    .unwrap();
    // The module's constants get the package's qualified names.
    fs::write(
        dir.join("src/tables.ves"),
        "const TABLE: [u64; 4] = [3, 5, 7, 11];\nconst BASE: u64 = 20;\npub fn look(i: u64) -> u64 { if i < 4 { wrapping_add(TABLE[i], BASE) } else { 0 } }\n",
    )
    .unwrap();
    let assembled = vesper::packages::load(dir).unwrap();
    assert!(assembled.ok(), "{:?}", assembled.diagnostics);
    let c = check::check(&assembled.module);
    assert!(c.diagnostics.is_empty(), "{:?}", c.diagnostics);
    let expected = (1000 + 7 + 20).to_string();
    for optimize in [true, false] {
        let mut runtime = Runtime::new(&c.world);
        runtime.optimize = optimize;
        assert_eq!(runtime.run("main", vec![]).unwrap().to_string(), expected);
        assert_eq!(
            native::jit_with_options(&c.world, "main", optimize)
                .unwrap()
                .to_string(),
            expected
        );
    }
}

#[test]
fn review_cases_shadowed_bindings_and_len() {
    // A later binding of the same name does not change an earlier value.
    differential(
        "shadowed",
        "const A: [u64; 2] = { let x: u64 = 1; let y = x; let x: u64 = 2; [y, x] };
const TABLE: [u64; 4] = [1, 2, 3, 4];
fn main() -> u64 { wrapping_add(wrapping_add(wrapping_mul(A[0], 10), A[1]), TABLE.len()) }",
        12 + 4,
    );
}

/// A constant whose initializer is an integer literal has that value in the
/// checker: it proves a divisor non-zero and an initializer built from
/// other constants in range, as the literal would (#1159). A zero constant
/// still leaves the division fallible.
#[test]
fn literal_constants_are_known_values() {
    differential(
        "known",
        "const GAIN_UNIT: u64 = 1000;
const LOSS_THRESH: u64 = 20;
const KEEP: u64 = GAIN_UNIT - LOSS_THRESH;
fn per_mille(x: u64) -> u64 { x / GAIN_UNIT }
fn main() -> u64 {
    wrapping_add(KEEP, wrapping_add(per_mille(4321), 4321 % LOSS_THRESH))
}",
        980 + 4 + 1,
    );
    rejects(
        "const ZERO: u64 = 0; fn f(x: u64) -> u64 { x / ZERO } fn main() -> u64 { f(1) }",
        "E0401",
    );
    rejects(
        "const A: u64 = 1; const B: u64 = 2; const C: u64 = A - B; fn main() -> u64 { C }",
        "E0401",
    );
}

#[test]
fn folded_integer_constants_match_values() {
    differential(
        "folded_pattern",
        "const OPCODE: u8 = (1 << 4) | (2 + 1);
const SIGNED: i16 = (16 * 3) - 6;
fn main() -> u64 {
    match (19u8, 42i16) {
        (OPCODE, SIGNED) => 42,
        _ => 0,
    }
}",
        42,
    );
    rejects(
        "const BAD: u8 = (255 + 1) - 255; fn main() -> u64 { match 1u8 { BAD => 1, _ => 0 } }",
        "E0401",
    );
}

#[test]
fn constant_dependencies_supply_patterns_and_array_types() {
    differential(
        "folded_dependencies",
        "const RESULT: u64 = (BASE << 1) + EXTRA;
const EXTRA: u64 = 2;
const BASE: u64 = 20;
const WIDTH: u64 = EXTRA;
fn main() -> u64 {
    let pair: [u64; WIDTH] = [20, 22];
    let (a, b) = pair;
    match a +% b { RESULT => RESULT, _ => 0 }
}",
        42,
    );

    let temp = Temp::new();
    let dir = &temp.0;
    fs::create_dir_all(dir.join("src")).unwrap();
    fs::write(
        dir.join("Loom.toml"),
        "[package]\nname = \"@demo/const-dependencies\"\nversion = \"0.1.0\"\nedition = \"2026\"\n",
    )
    .unwrap();
    fs::write(
        dir.join("src/main.ves"),
        "use self::numbers as numbers;
const RESULT: u64 = numbers::BITS + 6;
const WIDTH: u64 = numbers::N;
fn main() -> u64 {
    let pair: [u64; WIDTH] = [20, 22];
    let (a, b) = pair;
    match a +% b { RESULT => RESULT, _ => 0 }
}",
    )
    .unwrap();
    fs::write(
        dir.join("src/numbers.ves"),
        "use self::raw::VALUE as seed;
pub const BITS: u64 = (seed << 5) | 4;
pub const N: u64 = seed +% 1;
",
    )
    .unwrap();
    fs::write(dir.join("src/raw.ves"), "pub const VALUE: u64 = 1;").unwrap();
    let assembled = vesper::packages::load(dir).unwrap();
    assert!(assembled.ok(), "{:?}", assembled.diagnostics);
    let checked = check::check(&assembled.module);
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

#[test]
fn negated_constants_preserve_intermediate_type_errors() {
    rejects(
        "const BAD: u8 = -{ -1 }; fn main() -> u64 { BAD :> u64 }",
        "E0209",
    );
    rejects(
        "const BAD: i8 = -{ -128 }; fn main() -> i8 { BAD }",
        "E0401",
    );
    differential(
        "negated-signed-constant",
        "const VALUE: i8 = -{ -42 };
         fn main() -> u64 { let n: i8 = 42; match n { VALUE => 42, _ => 0 } }",
        42,
    );
}

#[test]
fn signed_constant_arithmetic_supplies_patterns() {
    differential(
        "signed-constants",
        "const START: i8 = -4;
const LOW: i8 = START - 2;
const WRAPPED: i8 = 127 +% 1;
const SIGN: i8 = WRAPPED >> 2;
const MASK: i8 = ~SIGN;
fn main() -> u64 {
    let observed: (i8, i8, i8) = (-6, -128, 31);
    match observed { (LOW, WRAPPED, MASK) => 42, _ => 0 }
}",
        42,
    );
    rejects(
        "const OVERFLOW: i8 = 127 + 1; fn main() -> u64 { 42 }",
        "E0401",
    );
}

#[test]
fn boolean_constant_dependencies_supply_patterns() {
    differential(
        "boolean_constant_dependencies",
        "const ENABLED: bool = !DISABLED && VERIFIED;
const VERIFIED: bool = true != false;
const DISABLED: bool = false;
fn main() -> u64 { match true { ENABLED => 42, _ => 0 } }",
        42,
    );
}

#[test]
fn constant_initializers_resolve_sugar_names_at_the_definition_site() {
    let temp = Temp::new();
    let dir = &temp.0;
    fs::create_dir_all(dir.join("src")).unwrap();
    fs::write(
        dir.join("Loom.toml"),
        "[package]\nname = \"@demo/constant-sugar\"\nversion = \"0.1.0\"\nedition = \"2026\"\n",
    )
    .unwrap();
    fs::write(
        dir.join("src/main.ves"),
        r#"use self::rules::builtin_limit;
const LIMIT: u64 = 99;
const INITIAL: u64 = builtin_limit {};
const ANSWER: u64 = INITIAL + 35;
enum Flags: _ { A = 1, B = Flags::A | 2, C }
fn main() -> u64 {
    match (42u64, 4u64) { (ANSWER, Flags::C) => ANSWER, _ => LIMIT }
}
"#,
    )
    .unwrap();
    fs::write(
        dir.join("src/rules.ves"),
        r#"const LIMIT: u64 = 7;
pub sugar builtin_limit: expr {
    rule (builtin_limit $body:block) => { LIMIT }
}
"#,
    )
    .unwrap();
    let assembled = vesper::packages::load(dir).unwrap();
    assert!(assembled.ok(), "{:?}", assembled.diagnostics);
    let checked = check::check(&assembled.module);
    assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
    let mut runtime = Runtime::new(&checked.world);
    assert_eq!(runtime.run("main", vec![]).unwrap().to_string(), "42");
}

#[test]
fn constant_folding_keeps_declared_width_and_fixed_literal_kinds() {
    differential(
        "narrow_enum_wrap",
        "enum Opcode: u8 { Wrapped = 255 +% 1, Next }
fn main() -> u64 {
    if Opcode::Next == 1 {
        match 0u8 { Opcode::Wrapped => 42, _ => 0 }
    } else { 0 }
}",
        42,
    );
    rejects("const X: u32 = b'a'; fn main() -> u32 { X }", "E0200");
    rejects("const X: u8 = { 'a' }; fn main() -> u8 { X }", "E0200");
}
