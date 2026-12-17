use std::path::PathBuf;
use vesper_core::ast::{Expr, ExprKind, Item, Literal, Statement, Type};
use vesper_core::numeric::float::transcendental_source;
use vesper_syntax::parser::parse;

const MODIFIED_M4_VES_FILES: &[&str] = &[
    "packages/vesper-check-collect/src/floats.ves",
    "packages/vesper-check-core-typing/src/exprs.ves",
    "packages/vesper-check-core-typing/src/methods.ves",
    "packages/vesper-check-core-typing/src/opfacts.ves",
    "packages/vesper-stage2/src/collect.ves",
    "packages/vesper-stage2/src/traits.ves",
    "packages/vesper-stage2/src/rest_borrows.ves",
    "packages/vesper-stage2/src/ast_lower.ves",
    "packages/vesper-stage2/src/byte_views.ves",
    "packages/vesper-stage2/src/typecheck.ves",
    "packages/vesper-stage2/src/facts.ves",
    "packages/vesper-place-ir-lower/src/lower.ves",
    "packages/vesper-codegen-scalar/src/body.ves",
    "packages/vesper-codegen-scalar/emit/src/body.ves",
    "packages/vesper-wasm-backend/src/lower.ves",
    "packages/vesper-run/src/machine.ves",
];

const FLOAT_PRELUDE_NAMES: &[&str] = &[
    "exp_f64",
    "ln_f64",
    "sin_f64",
    "cos_f64",
    "exp_f32",
    "ln_f32",
    "sin_f32",
    "cos_f32",
    "float_kernel_sin_f64",
    "float_kernel_cos_f64",
    "float_rem_pio2_f64",
];

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("crates/")
        .parent()
        .expect("repo root")
        .to_path_buf()
}

fn collect_if_chain_strings(expr: &Expr, out: &mut Vec<String>) {
    match &expr.kind {
        ExprKind::If {
            then, otherwise, ..
        } => {
            if let ExprKind::Block {
                tail: Some(tail), ..
            } = &then.kind
                && let ExprKind::Literal(Literal::String(text)) = &tail.kind
            {
                out.push(text.clone());
            }
            if let Some(else_expr) = otherwise {
                collect_if_chain_strings(else_expr, out);
            }
        }
        ExprKind::Block {
            tail: Some(tail), ..
        } => collect_if_chain_strings(tail, out),
        _ => {}
    }
}

fn validate_json_structure(source: &str) -> Result<(), String> {
    let bytes = source.as_bytes();
    let mut stack: Vec<u8> = Vec::new();
    let mut in_string = false;
    let mut escaped = false;
    let mut prev_non_ws: u8 = 0;

    for (idx, &b) in bytes.iter().enumerate() {
        if in_string {
            if escaped {
                escaped = false;
            } else if b == b'\\' {
                escaped = true;
            } else if b == b'"' {
                in_string = false;
                prev_non_ws = b'"';
            } else if b < 0x20 {
                return Err(format!("unescaped control byte at offset {idx}"));
            }
            continue;
        }
        match b {
            b' ' | b'\t' | b'\r' | b'\n' => {}
            b'"' => in_string = true,
            b'{' | b'[' => {
                stack.push(b);
                prev_non_ws = b;
            }
            b'}' | b']' => {
                if prev_non_ws == b',' {
                    return Err(format!("trailing comma before closing delimiter at {idx}"));
                }
                let expected = if b == b'}' { b'{' } else { b'[' };
                match stack.pop() {
                    Some(open) if open == expected => {}
                    _ => return Err(format!("mismatched closing delimiter at {idx}")),
                }
                prev_non_ws = b;
            }
            _ => prev_non_ws = b,
        }
    }
    if in_string {
        return Err("unterminated JSON string".to_string());
    }
    if !stack.is_empty() {
        return Err("unclosed JSON container".to_string());
    }
    Ok(())
}

fn has_variable_length_lookbehind(pattern: &str) -> bool {
    let bytes = pattern.as_bytes();
    let mut i = 0;
    while i + 3 < bytes.len() {
        if bytes[i] == b'('
            && bytes[i + 1] == b'?'
            && bytes[i + 2] == b'<'
            && (bytes[i + 3] == b'=' || bytes[i + 3] == b'!')
        {
            let mut depth: u32 = 1;
            let mut j = i + 4;
            let mut escaped = false;
            while j < bytes.len() && depth > 0 {
                let c = bytes[j];
                if escaped {
                    escaped = false;
                } else if c == b'\\' {
                    escaped = true;
                } else if c == b'(' {
                    depth += 1;
                } else if c == b')' {
                    depth -= 1;
                } else if c == b'*' || c == b'+' || c == b'?' {
                    return true;
                }
                j += 1;
            }
        }
        i += 1;
    }
    false
}

#[test]
fn modified_m4_stage2_ves_files_parse_cleanly() {
    let root = repo_root();
    for rel in MODIFIED_M4_VES_FILES {
        let path = root.join(rel);
        let source = std::fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("failed to read {}: {e}", path.display()));
        let parsed = parse(&source);
        assert!(
            parsed.diagnostics.is_empty(),
            "{rel} had parse diagnostics: {:?}",
            parsed.diagnostics
        );
        assert_eq!(
            parsed.syntax().text().to_string(),
            source,
            "{rel} failed lossless CST round-trip"
        );
    }
}

#[test]
fn floats_ves_matches_vesper_core_transcendental_sources_byte_for_byte() {
    let path = repo_root().join("packages/vesper-check-collect/src/floats.ves");
    let source = std::fs::read_to_string(&path).expect("read floats.ves");
    let parsed = parse(&source);
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);

    let source_text_fn = parsed
        .module
        .items
        .iter()
        .find_map(|item| match item {
            Item::Function(f) if f.name == "source_text" => Some(f),
            _ => None,
        })
        .expect("source_text function in floats.ves");

    let mut extracted = Vec::new();
    collect_if_chain_strings(
        source_text_fn.body.as_ref().expect("source_text body"),
        &mut extracted,
    );
    assert_eq!(
        extracted.len(),
        FLOAT_PRELUDE_NAMES.len(),
        "expected {} transcendental sources in floats.ves, found {}",
        FLOAT_PRELUDE_NAMES.len(),
        extracted.len()
    );

    for (name, ves_src) in FLOAT_PRELUDE_NAMES.iter().zip(extracted.iter()) {
        let rust_src = transcendental_source(name)
            .unwrap_or_else(|| panic!("missing transcendental_source for {name}"));
        assert_eq!(
            ves_src.as_str(),
            rust_src,
            "floats.ves entry {name} diverged from vesper-core"
        );
    }

    let rem_pio2 = extracted.last().expect("float_rem_pio2_f64");
    assert!(
        rem_pio2.contains("cody_waite_limit_hi"),
        "float_rem_pio2_f64 missing Cody-Waite threshold"
    );
    assert!(
        rem_pio2.contains("w21"),
        "float_rem_pio2_f64 missing 1344-bit Payne-Hanek table word w21"
    );
    let parsed_rem = parse(rem_pio2);
    assert!(
        parsed_rem.diagnostics.is_empty(),
        "float_rem_pio2_f64 parse errors: {:?}",
        parsed_rem.diagnostics
    );
}

#[test]
fn textmate_grammar_supports_bare_yield_without_variable_length_lookbehind() {
    let root = repo_root();
    let grammar_src = std::fs::read_to_string(root.join("editors/textmate/vesper.tmLanguage.json"))
        .expect("read vesper.tmLanguage.json");
    validate_json_structure(&grammar_src).expect("valid JSON in vesper.tmLanguage.json");

    assert!(
        grammar_src.contains("Bare unit suspension at statement position (`yield;`)."),
        "missing bare yield; rule comment"
    );
    assert!(
        grammar_src.contains("keyword.control.generator.vesper"),
        "missing generator keyword scope"
    );
    assert!(
        grammar_src.contains("punctuation.brackets.curly.vesper")
            && grammar_src.contains("punctuation.terminator.semicolon.vesper")
            && grammar_src.contains("keyword.operator.arrow.vesper"),
        "missing delimiter capture scopes for bare yield; rule"
    );
    assert!(
        !has_variable_length_lookbehind(&grammar_src),
        "TextMate grammar must not contain variable-length lookbehinds"
    );

    let test_runner = std::fs::read_to_string(root.join("editors/textmate/test/run.mjs"))
        .expect("read editors/textmate/test/run.mjs");
    assert!(
        test_runner.contains("\"yield;\""),
        "run.mjs missing positive bare yield; probe"
    );
    assert!(
        test_runner.contains("\"= yield;\""),
        "run.mjs missing negative = yield; probe"
    );
}

#[test]
fn m4_array_slice_views_and_nested_writes_parse_cleanly() {
    let source = "\
copy struct Point { x: u64, y: u64 }
copy struct Boxed { a: [Point; 2] }

fn read_slice(in xs: Slice[u64]) -> u64 {
    xs.len()
}

fn write_slice(inout xs: Slice[u64]) {}

fn exercise(inout a: [u64; 4], inout grid: [[u64; 2]; 2], inout pts: [Point; 2], inout s: Boxed) -> u64 {
    let n1 = read_slice(in a[1..3]);
    let n2 = read_slice(in a[..2]);
    let n3 = read_slice(in a[2..]);
    write_slice(inout a[..]);
    grid[0][1] = 10;
    grid[1][0] += 5;
    pts[0].x = 42;
    s.a[1].y = 99;
    n1 + n2 + n3
}
";
    let parsed = parse(source);
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    assert_eq!(parsed.syntax().text().to_string(), source);

    let exercise_fn = parsed
        .module
        .items
        .iter()
        .find_map(|item| match item {
            Item::Function(f) if f.name == "exercise" => Some(f),
            _ => None,
        })
        .expect("exercise fn");

    let mut assign_count = 0usize;
    if let Some(body) = &exercise_fn.body
        && let ExprKind::Block { statements, .. } = &body.kind
    {
        for stmt in statements {
            if let Statement::Expr(expr) = stmt
                && matches!(expr.kind, ExprKind::Assign { .. })
            {
                assign_count += 1;
            }
        }
    }
    assert_eq!(assign_count, 4, "expected 4 nested array assignments");
}

#[test]
fn m4_stage2_parity_and_bare_yield_syntax_parse_cleanly() {
    let source = "\
trait Map[U] {
    type Out;
}

struct Packet {
    header: u64,
    payload: String,
}

fn project[T, U](x: [T as Map[U]]::Out, arr: [[T as Map[U]]::Out; 4]) -> <T as Map[U]>::Out {
    x
}

fn inspect(in p: Packet) -> u64 {
    match p {
        Packet { header, .. } => header,
    }
}

fn test_tag(in p: Packet) -> bool {
    match p {
        Packet { .. } => true,
    }
}

fn first[T](in xs: Slice[T]) -> Option[T] {
    xs.try_get(0)
}

fn use_bytes() -> Option[u8] {
    let _a = first(in b\"abc\\x00\\xff\");
    first[u8](in b\"abc\\x00\\xff\")
}

gen fn ticker() -> () {
    yield;
}

fn inline_ticker() {
    let _g = gen { yield; };
}
";
    let parsed = parse(source);
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    assert_eq!(parsed.syntax().text().to_string(), source);

    let project_fn = parsed
        .module
        .items
        .iter()
        .find_map(|item| match item {
            Item::Function(f) if f.name == "project" => Some(f),
            _ => None,
        })
        .expect("project fn");

    assert_eq!(project_fn.params.len(), 2);
    assert!(
        matches!(
            &project_fn.params[0].ty,
            Type::Named(name, args) if name == "$projection" && args.len() == 3
        ),
        "expected $projection type for [T as Map[U]]::Out"
    );
    assert!(
        matches!(&project_fn.params[1].ty, Type::Tuple(elems) if elems.len() == 4),
        "expected fixed-size array (4-element homogeneous tuple) of projection type"
    );
}
