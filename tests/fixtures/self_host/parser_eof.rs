//! Generate arithmetic verification conditions from the checked scanner.
//! On a finite normal evaluation a recursive call has a smaller derivation.
//! Check each body with the indicated contracts as induction hypotheses.
//! The generated Lean certificate is replayed by the parser refinement gate.
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;
use vesper::ast::{Expr, ExprKind, Literal, Pass, PatternKind, Statement};
use vesper::check::World;
use vesper::lean::visit_exprs;

#[derive(Clone, Debug)]
enum V {
    Int(String),
    Bool(String),
    Token {
        kind: String,
        start: String,
        end: String,
    },
    Unit,
}
impl V {
    fn int(&self) -> &str {
        let Self::Int(i) = self else {
            panic!("expected integer, got {self:?}")
        };
        i
    }
    fn truth(&self) -> &str {
        let Self::Bool(b) = self else {
            panic!("expected Boolean, got {self:?}")
        };
        b
    }
}

#[derive(Clone, Default)]
struct Path {
    env: BTreeMap<String, V>,
    vars: BTreeMap<String, &'static str>,
    facts: Vec<String>,
    exit: Option<V>,
}
impl Path {
    fn fresh(&mut self, id: &str, ty: &'static str) -> String {
        assert!(
            self.vars.insert(id.into(), ty).is_none(),
            "aliased symbolic observation: {id}"
        );
        id.into()
    }
    fn assume(&mut self, fact: String) {
        if !self.facts.contains(&fact) {
            self.facts.push(fact);
        }
    }
    fn bind(&mut self, ty: &str, id: &str) -> V {
        match ty {
            "bool" => V::Bool(self.fresh(id, "Prop")),
            "Tok" => V::Token {
                kind: self.fresh(&format!("{id}k"), "Int"),
                start: self.fresh(&format!("{id}s"), "Int"),
                end: self.fresh(&format!("{id}e"), "Int"),
            },
            "i64" => V::Int(self.fresh(id, "Int")),
            _ => V::Unit,
        }
    }
}

// An antecedent limits the lemma to callers that need it. Scalar results
// are mathematical integers on normal checked-arithmetic paths.
#[derive(Clone, Copy)]
enum Rule {
    Class,
    Triple,
    End {
        cursor: usize,
    },
    InBounds,
    Delimiter,
    SameEnd,
    NonEof,
    Token {
        limit_arg: Option<usize>,
        strict: bool,
    },
    Lexer,
    Recovery,
}
const RULES: &[(&str, Rule)] = &[
    ("is_digit", Rule::Class),
    ("is_upper", Rule::Class),
    ("is_lower_start", Rule::Class),
    ("is_ident", Rule::Class),
    ("is_space", Rule::Class),
    ("is_hex", Rule::Class),
    ("radix_digit", Rule::Class),
    ("triple_quote", Rule::Triple),
    ("scan_space", Rule::End { cursor: 0 }),
    ("scan_ident", Rule::End { cursor: 0 }),
    ("scan_decimal", Rule::End { cursor: 0 }),
    ("scan_hex", Rule::End { cursor: 0 }),
    ("scan_radix", Rule::End { cursor: 0 }),
    ("scan_line", Rule::End { cursor: 0 }),
    ("scan_block", Rule::InBounds),
    ("scan_string", Rule::InBounds),
    ("scan_multiline", Rule::InBounds),
    ("raw_quote", Rule::End { cursor: 0 }),
    ("scan_raw_string", Rule::InBounds),
    ("scan_quoted_end", Rule::Delimiter),
    ("check_byte_string", Rule::SameEnd),
    ("syntax_bad_string", Rule::End { cursor: 0 }),
    ("syntax_utf8_end", Rule::End { cursor: 0 }),
    ("syntax_lex_error_end", Rule::Recovery),
    ("exponent_end", Rule::InBounds),
    ("integer_suffix_end", Rule::End { cursor: 0 }),
    ("float_suffix_end", Rule::End { cursor: 0 }),
    ("keyword", Rule::NonEof),
    (
        "integer_token",
        Rule::Token {
            limit_arg: Some(1),
            strict: false,
        },
    ),
    (
        "character_token",
        Rule::Token {
            limit_arg: None,
            strict: false,
        },
    ),
    (
        "number",
        Rule::Token {
            limit_arg: Some(0),
            strict: true,
        },
    ),
    (
        "punct",
        Rule::Token {
            limit_arg: Some(0),
            strict: true,
        },
    ),
    ("lex_at", Rule::Lexer),
];

impl Rule {
    fn claim(self, args: &[V], r: &V, eof: i128) -> String {
        let a = args[0].int();
        match self {
            Self::Class => format!("{} → {a} ≠ -1", r.truth()),
            Self::Triple => format!("{} → {a} + 2 < len", r.truth()),
            Self::End { cursor } => format!("{} ≤ len → {} ≤ len", args[cursor].int(), r.int()),
            Self::InBounds => format!("{} ≤ len", r.int()),
            Self::Delimiter => format!("{} ≠ -1 → {} < len", args[2].int(), r.int()),
            Self::SameEnd => format!("{} = {}", r.int(), args[2].int()),
            Self::NonEof => format!("{} ≠ {eof}", r.int()),
            Self::Recovery => format!("{a} < len → {} ≤ len", r.int()),
            Self::Token { limit_arg, strict } => {
                let V::Token { kind, start, end } = r else {
                    panic!("token result")
                };
                let guard = limit_arg.map_or_else(String::new, |i| {
                    format!(
                        "{} {} len → ",
                        args[i].int(),
                        if strict { "<" } else { "≤" }
                    )
                });
                format!("{guard}{start} = {a} ∧ {kind} ≠ {eof} ∧ {end} ≤ len")
            }
            Self::Lexer => {
                let V::Token { kind, start, end } = r else {
                    panic!("lexer token")
                };
                format!("0 ≤ {a} → {a} ≤ len → {end} ≤ len ∧ ({kind} = {eof} → {start} = len)")
            }
        }
    }
}

struct Generator<'a> {
    world: &'a World,
    rules: BTreeMap<&'static str, Rule>,
    constants: BTreeMap<String, i128>,
}
type Results = Vec<(Path, V)>;

// Shift signed words into the nonnegative residue interval before taking
// the Euclidean remainder. The operands are mathematical integers in Lean.
fn wrapping_sub_i64(left: &str, right: &str) -> String {
    const SIGN: i128 = 1 << (i64::BITS - 1);
    const MODULUS: i128 = 1 << i64::BITS;
    format!("(((({left} : Int) - {right}) + {SIGN}) % {MODULUS} - {SIGN})")
}

impl Generator<'_> {
    fn call(&self, callee: &str, args: Vec<V>, mut p: Path, id: &str) -> Results {
        if let Some(f) = self.world.functions.get(callee) {
            assert!(
                f.params
                    .iter()
                    .all(|a| a.pass != Pass::Inout && !a.projection_passes.contains(&Pass::Inout))
            );
            assert!(
                f.effects.tail.is_none() && f.effects.instances.iter().all(|e| e.name == "Fail")
            );
        }
        let term = match callee {
            "source_byte" => {
                let i = args[0].int();
                let b = p.fresh(id, "Int");
                // The first implication bounds lookahead; the second makes
                // EOF impossible strictly inside an immutable source.
                p.assume(format!("{b} ≠ -1 → {i} < len"));
                p.assume(format!("0 ≤ {i} → {i} < len → {b} ≠ -1"));
                V::Int(b)
            }
            "source_len" => V::Int("len".into()),
            "wrapping_sub" if !self.world.functions.contains_key(callee) => {
                V::Int(p.fresh(id, "Int"))
            }
            "tok" => V::Token {
                kind: args[0].int().into(),
                start: args[1].int().into(),
                end: args[2].int().into(),
            },
            "fail_i" | "fail_tok" => return vec![],
            n if self.constants.contains_key(n) => V::Int(format!("({})", self.constants[n])),
            n => {
                let ty = self
                    .world
                    .functions
                    .get(n)
                    .map(|f| f.result.to_string())
                    .unwrap_or_default();
                let val = p.bind(&ty, id);
                if let Some(rule) = self.rules.get(n) {
                    p.assume(rule.claim(&args, &val, self.constants["eof_kind"]));
                }
                val
            }
        };
        vec![(p, term)]
    }

    fn branch(&self, e: &Expr, yes: bool, p: Path) -> Vec<Path> {
        match &e.kind {
            ExprKind::Unary(op, x) if op == "!" => self.branch(x, !yes, p),
            ExprKind::Binary(op, a, b) if op == "&&" || op == "||" => {
                if (op == "&&") == yes {
                    self.branch(a, yes, p)
                        .into_iter()
                        .flat_map(|s| self.branch(b, yes, s))
                        .collect()
                } else if !yes {
                    // Either operand might be false. Dropping that fact
                    // over-approximates the possible normal successors.
                    vec![p]
                } else {
                    // Right-hand success requires a normal left evaluation;
                    // forgetting its false result only adds states.
                    let mut paths = self.branch(a, true, p.clone());
                    paths.extend(self.branch(b, true, p));
                    paths
                }
            }
            _ => self
                .eval(e, p)
                .into_iter()
                .filter_map(|(mut s, v)| {
                    let b = v.truth();
                    if b == if yes { "False" } else { "True" } {
                        return None;
                    }
                    s.assume(if yes { b.into() } else { format!("¬ ({b})") });
                    Some(s)
                })
                .collect(),
        }
    }

    fn eval(&self, e: &Expr, p: Path) -> Results {
        if let Some(v) = p.exit.clone() {
            return vec![(p, v)];
        }
        let id = format!("v{}_{}", e.span.start, e.span.end);
        match &e.kind {
            ExprKind::Name(n) => vec![(p.clone(), p.env[n].clone())],
            ExprKind::Literal(Literal::Int(n)) => vec![(p, V::Int(format!("({n})")))],
            ExprKind::Literal(Literal::Bool(b)) => {
                vec![(p, V::Bool(if *b { "True" } else { "False" }.into()))]
            }
            ExprKind::Block { statements, tail } => {
                let outer = p.env.clone();
                let mut paths = vec![(p, V::Unit)];
                for statement in statements {
                    paths = paths
                        .into_iter()
                        .flat_map(|(s, v)| {
                            if s.exit.is_some() {
                                return vec![(s, v)];
                            }
                            match statement {
                                Statement::Let {
                                    pat,
                                    value,
                                    mutable: false,
                                    ..
                                } => {
                                    let PatternKind::Bind(n) = &pat.kind else {
                                        panic!("unsupported binding")
                                    };
                                    self.eval(value, s)
                                        .into_iter()
                                        .map(|(mut s, v)| {
                                            s.env.insert(n.clone(), v);
                                            (s, V::Unit)
                                        })
                                        .collect()
                                }
                                Statement::Expr(x) => self.eval(x, s),
                                _ => panic!("unsupported mutation"),
                            }
                        })
                        .collect();
                }
                let mut done = if let Some(x) = tail {
                    paths
                        .into_iter()
                        .flat_map(|(s, _)| self.eval(x, s))
                        .collect()
                } else {
                    paths
                };
                for (s, _) in &mut done {
                    s.env = outer.clone();
                }
                done
            }
            ExprKind::If {
                condition,
                then,
                otherwise: Some(other),
            } => {
                let mut out = vec![];
                for (yes, body) in [(true, then), (false, other)] {
                    for s in self.branch(condition, yes, p.clone()) {
                        out.extend(self.eval(body, s));
                    }
                }
                out
            }
            ExprKind::If {
                condition,
                then,
                otherwise: None,
            } => {
                let mut out: Vec<_> = self
                    .branch(condition, false, p.clone())
                    .into_iter()
                    .map(|p| (p, V::Unit))
                    .collect();
                for s in self.branch(condition, true, p) {
                    out.extend(self.eval(then, s));
                }
                out
            }
            ExprKind::Match { value, arms } => {
                let mut out = vec![];
                for (s, v) in self.eval(value, p) {
                    for (pat, body) in arms {
                        let mut s = s.clone();
                        match &pat.kind {
                            PatternKind::Literal(Literal::Int(n)) => {
                                s.assume(format!("{} = ({n})", v.int()))
                            }
                            PatternKind::Wild => {}
                            _ => panic!("unsupported match"),
                        }
                        out.extend(self.eval(body, s));
                    }
                }
                out
            }
            ExprKind::Return(Some(x)) => self
                .eval(x, p)
                .into_iter()
                .map(|(mut s, v)| {
                    s.exit = Some(v.clone());
                    (s, v)
                })
                .collect(),
            ExprKind::Call { callee, args, .. } => {
                let ExprKind::Name(n) = &callee.kind else {
                    panic!("unsupported call")
                };
                assert!(!p.env.contains_key(n), "indirect call in scanner proof");
                let mut rows = vec![(p, vec![])];
                for arg in args {
                    assert_ne!(arg.pass, Pass::Inout);
                    rows = rows
                        .into_iter()
                        .flat_map(|(s, previous)| {
                            self.eval(&arg.expr, s).into_iter().map(move |(s, v)| {
                                let mut args = previous.clone();
                                args.push(v);
                                (s, args)
                            })
                        })
                        .collect();
                }
                rows.into_iter()
                    .flat_map(|(s, args)| self.call(n, args, s, &id))
                    .collect()
            }
            ExprKind::Binary(op, _, _) if op == "&&" || op == "||" => [true, false]
                .into_iter()
                .flat_map(|yes| {
                    self.branch(e, yes, p.clone())
                        .into_iter()
                        .map(move |s| (s, V::Bool(if yes { "True" } else { "False" }.into())))
                })
                .collect(),
            ExprKind::Binary(op, a, b) => {
                let mut out = vec![];
                for (s, a) in self.eval(a, p) {
                    for (s, b) in self.eval(b, s) {
                        let op = match op.as_str() {
                            "==" => "=",
                            "!=" => "≠",
                            "<=" => "≤",
                            ">=" => "≥",
                            op => op,
                        };
                        let term = format!("({} {op} {})", a.int(), b.int());
                        let val = match op {
                            "+" | "-" => V::Int(term),
                            "-%" => {
                                assert_eq!(
                                    self.world
                                        .types
                                        .get(&(e.span.start, e.span.end))
                                        .map(ToString::to_string)
                                        .as_deref(),
                                    Some("i64"),
                                    "wrapping subtraction requires a signed scanner offset"
                                );
                                V::Int(wrapping_sub_i64(a.int(), b.int()))
                            }
                            "=" | "≠" | "≤" | "≥" | "<" | ">" => V::Bool(term),
                            _ => panic!("unsupported operator {op}"),
                        };
                        out.push((s, val));
                    }
                }
                out
            }
            ExprKind::Unary(op, x) if op == "!" => self
                .eval(x, p)
                .into_iter()
                .map(|(s, v)| (s, V::Bool(format!("(¬ {})", v.truth()))))
                .collect(),
            ExprKind::Handle { .. } => {
                // The character validator's local handler computes only its
                // escape endpoint. Over-approximate its entire normal result.
                visit_exprs(e, &mut |x| {
                    assert!(!matches!(
                        x.kind,
                        ExprKind::Return(_) | ExprKind::Assign(..)
                    ));
                    if let ExprKind::Call { callee, args, .. } = &x.kind {
                        assert!(args.iter().all(|a| a.pass != Pass::Inout));
                        let ExprKind::Name(n) = &callee.kind else {
                            panic!("opaque indirect call")
                        };
                        if let Some(f) = self.world.functions.get(n) {
                            assert!(f.params.iter().all(|a| a.pass != Pass::Inout
                                && !a.projection_passes.contains(&Pass::Inout)));
                        }
                    }
                });
                assert_eq!(
                    self.world
                        .types
                        .get(&(e.span.start, e.span.end))
                        .map(ToString::to_string)
                        .as_deref(),
                    Some("i64"),
                    "opaque local handler must return a signed offset"
                );
                let mut p = p;
                let x = p.fresh(&id, "Int");
                vec![(p, V::Int(x))]
            }
            x => panic!("unsupported scanner expression {x:?}"),
        }
    }
}

fn literal_function(world: &World, name: &str, seen: &mut BTreeSet<String>) -> Option<i128> {
    // The type-checking sample is one possible input. Its provider and
    // wrappers over that provider must remain symbolic on every path.
    if matches!(name, "source_len" | "source_byte") || !seen.insert(name.into()) {
        return None;
    }
    let f = world.functions.get(name)?;
    if !f.params.is_empty() || f.effects.tail.is_some() || !f.effects.instances.is_empty() {
        return None;
    }
    let ExprKind::Block {
        statements,
        tail: Some(tail),
    } = &f.body.as_ref()?.kind
    else {
        return None;
    };
    if !statements.is_empty() {
        return None;
    }
    match &tail.kind {
        ExprKind::Literal(Literal::Int(n)) => Some(*n),
        ExprKind::Call { callee, args, .. } if args.is_empty() => {
            let ExprKind::Name(n) = &callee.kind else {
                return None;
            };
            literal_function(world, n, seen)
        }
        _ => None,
    }
}

fn conditions(world: &World, selected: Option<&str>) -> String {
    let constants = world
        .functions
        .keys()
        .filter_map(|n| literal_function(world, n, &mut BTreeSet::new()).map(|v| (n.clone(), v)))
        .collect();
    let g = Generator {
        world,
        rules: RULES.iter().copied().collect(),
        constants,
    };
    assert_ne!(g.constants["eof_kind"], g.constants["error_kind"]);
    let mut result = String::from(
        "import Std\nset_option warningAsError true\nset_option linter.unusedVariables false\nnamespace Vesper.ParserEof.Source\n",
    );
    for &(name, rule) in RULES {
        if selected.is_some_and(|n| n != name) {
            continue;
        }
        let f = &world.functions[name];
        visit_exprs(f.body.as_ref().unwrap(), &mut |e| {
            let no_exit = |part: &Expr| {
                visit_exprs(part, &mut |x| {
                    assert!(
                        !matches!(x.kind, ExprKind::Return(_)),
                        "unsupported early exit in a value"
                    )
                })
            };
            match &e.kind {
                ExprKind::If { condition, .. } => no_exit(condition),
                ExprKind::Call { args, .. } => args.iter().for_each(|a| no_exit(&a.expr)),
                ExprKind::Binary(_, a, b) => {
                    no_exit(a);
                    no_exit(b);
                }
                ExprKind::Block { statements, .. } => {
                    for s in statements {
                        if let Statement::Let { value, .. } = s {
                            no_exit(value)
                        }
                    }
                }
                _ => {}
            }
        });
        assert!(f.effects.tail.is_none() && f.effects.instances.iter().all(|e| e.name == "Fail"));
        let mut p = Path::default();
        p.vars.insert("len".into(), "Int");
        p.assume("0 ≤ len".into());
        let mut args = vec![];
        for (i, param) in f.params.iter().enumerate() {
            assert_ne!(param.pass, Pass::Inout);
            let v = p.bind(&param.ty.to_string(), &format!("p{i}"));
            p.env.insert(param.name.clone(), v.clone());
            args.push(v);
        }
        let mut cases = BTreeSet::new();
        for (p, r) in g.eval(f.body.as_ref().unwrap(), p) {
            let proposition = rule.claim(&args, &r, g.constants["eof_kind"]);
            let mut goal = String::new();
            for (v, ty) in p.vars {
                write!(goal, " ({v} : {ty})").unwrap();
            }
            for (i, h) in p.facts.iter().enumerate() {
                write!(goal, "\n  (h{i} : {h})").unwrap();
            }
            write!(
                goal,
                " :\n    {proposition} := by\n  intros\n  first | omega | grind\n"
            )
            .unwrap();
            cases.insert(goal);
        }
        assert!(!cases.is_empty(), "vacuous scanner contract {name}");
        for (i, case) in cases.iter().enumerate() {
            writeln!(result, "private theorem {name}_{i}{case}").unwrap();
        }
    }
    result.push_str("end Vesper.ParserEof.Source\n");
    result
}

// The byte provider returns -1 at length. Check that the corresponding
// path returns an EOF token without any calls able to raise Diag. Therefore
// the recovery handler is reached only at cursors strictly below length.
fn check_boundary_arm(world: &World) {
    let body = world.functions["lex_at"].body.as_ref().unwrap();
    let ExprKind::Block {
        statements,
        tail: Some(test),
    } = &body.kind
    else {
        panic!("lex_at body")
    };
    let [
        Statement::Let {
            pat,
            value,
            mutable: false,
            ..
        },
    ] = statements.as_slice()
    else {
        panic!("lex_at prelude")
    };
    let PatternKind::Bind(binding) = &pat.kind else {
        panic!("byte binding")
    };
    let ExprKind::If {
        condition, then, ..
    } = &test.kind
    else {
        panic!("EOF dispatch")
    };
    fn args<'a>(e: &'a Expr, name: &str) -> &'a [vesper::ast::Arg] {
        let ExprKind::Call { callee, args, .. } = &e.kind else {
            panic!("expected {name}")
        };
        assert!(matches!(&callee.kind,ExprKind::Name(n) if n==name));
        args
    }
    let cursor = &world.functions["lex_at"].params[0].name;
    let cursor_arg = |e: &Expr| matches!(&e.kind,ExprKind::Name(n) if n==cursor);
    let [at] = args(value, "source_byte") else {
        panic!("byte reader arguments")
    };
    assert!(cursor_arg(&at.expr));
    let ExprKind::Binary(op, a, b) = &condition.kind else {
        panic!("EOF test")
    };
    assert!(
        op == "=="
            && matches!(&a.kind,ExprKind::Name(n) if n==binding)
            && matches!(b.kind, ExprKind::Literal(Literal::Int(-1)))
    );
    let ExprKind::Block {
        statements,
        tail: Some(eof),
    } = &then.kind
    else {
        panic!("EOF branch")
    };
    let [tag, start, end] = args(eof, "tok") else {
        panic!("EOF token")
    };
    assert!(
        statements.is_empty()
            && args(&tag.expr, "eof_kind").is_empty()
            && cursor_arg(&start.expr)
            && cursor_arg(&end.expr)
    );
}

fn replay(lean: &std::ffi::OsStr, name: &str, source: &str) -> std::process::Output {
    let file =
        std::env::temp_dir().join(format!("vesper-parser-{name}-{}.lean", std::process::id()));
    std::fs::write(&file, source).unwrap();
    let out = std::process::Command::new(lean)
        .arg(&file)
        .output()
        .unwrap();
    std::fs::remove_file(file).unwrap();
    out
}

#[test]
fn scanner_bounds_and_eof_follow_from_the_typed_package() {
    super::super::on_big_stack(|| {
        let world = super::super::program(&super::super::read_front_end(), &[]).world;
        super::check_body(
            &world,
            "tok",
            &["kind", "start", "end"],
            "Tok { kind: kind, start: start, end: end }",
        );
        super::check_body(
            &world,
            "fail_tok",
            &["d"],
            "let r: Result[Tok, Diag] = Err(d); r?",
        );
        super::check_body(
            &world,
            "fail_i",
            &["d"],
            "let r: Result[i64, Diag] = Err(d); r?",
        );
        check_boundary_arm(&world);
        let source = conditions(&world, None);
        if let Some(path) = std::env::var_os("VESPER_EOF_CERTIFICATE") {
            std::fs::write(path, &source).unwrap();
        }
        if let Some(lean) = std::env::var_os("VESPER_LEAN") {
            let low = format!("({})", i64::MIN);
            let high = i64::MAX.to_string();
            let edges = format!(
                "example : {} = {high} := by decide\nexample : {} = {low} := by decide\n",
                wrapping_sub_i64(&low, "1"),
                wrapping_sub_i64(&high, "(-1)")
            );
            let limits = replay(&lean, "signed-limits", &edges);
            assert!(limits.status.success(), "{limits:?}");
            let out = replay(&lean, "eof", &source);
            assert!(
                out.status.success(),
                "{}",
                String::from_utf8_lossy(&out.stdout)
            );
        } else {
            eprintln!(
                "Generated parser source conditions; set VESPER_LEAN to the pinned Lean binary to check them."
            );
        }
    });
}

#[test]
fn changing_punctuation_to_overrun_the_source_is_rejected() {
    let Some(lean) = std::env::var_os("VESPER_LEAN") else {
        return;
    };
    super::super::on_big_stack(move || {
        let src = super::super::read_front_end();
        let good = "40 => tok(lparen_kind(), i, i + 1)";
        assert_eq!(src.matches(good).count(), 1);
        for (bad_end, extra_source) in [
            ("i + 2", ""),
            ("i -% (-2)", ""),
            ("i + 1 + extra()", "fn extra() -> i64 { source_len() }"),
        ] {
            let mutation = format!("40 => tok(lparen_kind(), i, {bad_end})");
            let mutated = format!("{}\n{extra_source}", src.replacen(good, &mutation, 1));
            let world = super::super::program(&mutated, &[]).world;
            assert!(literal_function(&world, "source_len", &mut BTreeSet::new()).is_none());
            assert!(literal_function(&world, "extra", &mut BTreeSet::new()).is_none());
            let proof = conditions(&world, Some("punct"));
            let out = replay(&lean, "eof-overrun", &proof);
            assert!(!out.status.success());
            assert!(
                String::from_utf8_lossy(&out.stdout).contains("error"),
                "{out:?}"
            );
        }
    });
}
