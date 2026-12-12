//! Bounded QF_UFBV validity queries. Only compiler-generated symbols reach
//! SMT-LIB. In particular, source names never become solver commands.
use super::contracts::Predicate;
use crate::{
    ast::{Expr, ExprKind, Literal, PatternKind},
    numeric::{self, IntegerKind},
};
use std::{
    collections::BTreeMap,
    io::Write,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

const SOLVER: &str = "bitwuzla";
const MAX_QUERY_BYTES: usize = 256 * 1024;
const MAX_PREDICATE_NODES: usize = 256;
// Allow headroom for a descheduled subprocess on shared CI workers.
const SOLVER_LIMIT: Duration = Duration::from_secs(5);
const WALL_LIMIT: Duration = SOLVER_LIMIT.saturating_mul(2);
const POLL: Duration = Duration::from_millis(2);
const UNSAT: &str = "unsat";
const SAT: &str = "sat";

pub(super) type Result<T> = std::result::Result<T, &'static str>;
pub(super) type Names = BTreeMap<String, Term>;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Sort {
    Bool,
    Bits(IntegerKind),
    Product,
    Boxed,
}

#[derive(Clone)]
pub(super) struct Term {
    pub sort: Sort,
    pub text: String,
    pub fields: Names,
}

impl Term {
    // An owning Box has one payload and no observable address in the
    // refinement language. A copy of this term is the old heap value.
    pub fn boxed(inner: Self) -> Self {
        Self {
            sort: Sort::Boxed,
            text: String::new(),
            fields: Names::from([(crate::fip::BOX_FIELD.into(), inner)]),
        }
    }

    pub fn product(fields: Names) -> Self {
        Self {
            sort: Sort::Product,
            text: String::new(),
            fields,
        }
    }
    pub fn project<'a>(&'a self, path: &[String]) -> Option<&'a Self> {
        path.iter()
            .try_fold(self, |value, field| value.fields.get(field))
    }
    pub fn boolean(text: impl Into<String>) -> Self {
        Self {
            sort: Sort::Bool,
            fields: Names::new(),
            text: text.into(),
        }
    }
    pub fn literal(kind: IntegerKind, n: i128) -> Result<Self> {
        if !kind.fits(n) {
            return Err("integer outside refinement width");
        }
        let bits = kind.bits();
        let pattern = (n as u128) & (u128::MAX >> (u128::BITS - bits));
        Ok(Self {
            sort: Sort::Bits(kind),
            text: format!("(_ bv{pattern} {bits})"),
            fields: Names::new(),
        })
    }
    pub fn wide(n: u128) -> Self {
        let kind = IntegerKind::U128;
        Self {
            sort: Sort::Bits(kind),
            text: format!("(_ bv{n} {})", kind.bits()),
            fields: Names::new(),
        }
    }

    // The parser also emits widen_<k> for a suffixed literal of kind k.
    pub fn widen(&self, target: IntegerKind) -> Result<Self> {
        let Sort::Bits(source) = self.sort else {
            return Err("expected an integer to widen");
        };
        if !source.widens_to(target) {
            return Err("invalid refinement widening");
        }
        let extension = target.bits() - source.bits();
        let text = if extension == 0 {
            self.text.clone()
        } else {
            let op = if source.signed() {
                "sign_extend"
            } else {
                "zero_extend"
            };
            format!("((_ {op} {extension}) {})", self.text)
        };
        Ok(Self {
            sort: Sort::Bits(target),
            fields: Names::new(),
            text,
        })
    }
}

#[derive(Clone, Default)]
pub(super) struct Query {
    declarations: String,
    next: usize,
}

impl Query {
    // A fixed-length array is a tuple in Place IR. Model its normal,
    // bounds-checked successor by a finite set of mutually exclusive cases.
    // No SMT array theory or quantifiers are needed.
    pub fn indices(&mut self, array: &Term, index: &Term) -> Result<Vec<(String, String)>> {
        let Sort::Bits(kind) = index.sort else {
            return Err("invalid refinement index");
        };
        let mut choices = Vec::new();
        let mut bounds = String::from("(or");
        for i in 0..array.fields.len() {
            let key = i.to_string();
            if !array.fields.contains_key(&key) {
                return Err("incomplete array in refinement");
            }
            if !kind.fits(i as i128) {
                break;
            }
            let literal = Term::literal(kind, i as i128)?;
            let guard = format!("(= {} {})", index.text, literal.text);
            bounds.push(' ');
            bounds.push_str(&guard);
            choices.push((key, guard));
        }
        if choices.is_empty() {
            return Err("empty array in refinement");
        }
        bounds.push(')');
        self.assume(&bounds);
        self.bounded()?;
        Ok(choices)
    }

    pub fn choose(&mut self, guard: &str, yes: &Term, no: &Term) -> Result<Term> {
        if yes.sort != no.sort {
            return Err("incompatible array element types");
        }
        if matches!(yes.sort, Sort::Product | Sort::Boxed) {
            let mut fields = Names::new();
            for (name, left) in &yes.fields {
                let right = no.fields.get(name).ok_or("incomplete array element")?;
                fields.insert(name.clone(), self.choose(guard, left, right)?);
            }
            return Ok(Term {
                sort: yes.sort,
                fields,
                text: String::new(),
            });
        }
        let value = self.bind(Term {
            sort: yes.sort,
            text: format!("(ite {guard} {} {})", yes.text, no.text),
            fields: Names::new(),
        });
        self.bounded()?;
        Ok(value)
    }

    pub fn read_index(&mut self, array: &Term, index: &Term) -> Result<Term> {
        let mut cases = self.indices(array, index)?.into_iter();
        let (first, _) = cases.next().unwrap();
        let mut value = array.fields[&first].clone();
        for (key, guard) in cases {
            value = self.choose(&guard, &array.fields[&key], &value)?;
        }
        Ok(value)
    }

    pub fn fresh(&mut self, sort: Sort) -> Term {
        let text = format!("v{}", self.next);
        self.next += 1;
        let ty = match sort {
            Sort::Product | Sort::Boxed => {
                unreachable!("products are allocated one scalar field at a time")
            }
            Sort::Bool => "Bool".into(),
            Sort::Bits(kind) => format!("(_ BitVec {})", kind.bits()),
        };
        self.declarations
            .push_str(&format!("(declare-const {text} {ty})\n"));
        Term {
            text,
            sort,
            fields: Names::new(),
        }
    }

    pub fn assume(&mut self, condition: &str) {
        self.declarations
            .push_str(&format!("(assert {condition})\n"));
    }

    pub fn bind(&mut self, term: Term) -> Term {
        let name = self.fresh(term.sort);
        self.assume(&format!("(= {} {})", name.text, term.text));
        name
    }

    pub fn bounded(&self) -> Result<()> {
        if self.declarations.len() > MAX_QUERY_BYTES {
            Err("refinement query size limit exceeded")
        } else {
            Ok(())
        }
    }

    pub fn prove(&self, goal: &str) -> Result<()> {
        let script = format!(
            "(set-logic QF_UFBV)\n{}(assert (not {goal}))\n(check-sat)\n(exit)\n",
            self.declarations
        );
        if script.len() > MAX_QUERY_BYTES {
            return Err("refinement query size limit exceeded");
        }
        solve(script)
    }
}

fn solve(script: String) -> Result<()> {
    let mut child = Command::new(SOLVER)
        .args(["--time-limit", &SOLVER_LIMIT.as_millis().to_string()])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| "Bitwuzla unavailable on PATH")?;
    // Include parsing and pipe I/O in the wall deadline. A wedged solver
    // must not block the compiler on a full pipe.
    let start = Instant::now();
    let mut input = child.stdin.take().unwrap();
    let writer = std::thread::spawn(move || input.write_all(script.as_bytes()));
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if start.elapsed() < WALL_LIMIT => std::thread::sleep(POLL),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("Bitwuzla timed out or failed");
            }
        }
    }
    let output = child.wait_with_output().map_err(|_| "Bitwuzla failed")?;
    if !output.status.success() || !matches!(writer.join(), Ok(Ok(()))) {
        return Err("Bitwuzla failed");
    }
    match std::str::from_utf8(&output.stdout).map(str::trim) {
        Ok(UNSAT) => Ok(()),
        Ok(SAT) => Err("refinement does not hold for all inputs"),
        _ => Err("Bitwuzla returned unknown or invalid output"),
    }
}

// The second result is the definedness condition for checked arithmetic.
// A predicate must prove it, while execution may only reach its normal
// successor when the condition holds.
pub(super) fn unary(op: &str, a: &Term) -> Result<(Term, Option<String>)> {
    let opcode = match (op, a.sort) {
        ("!", Sort::Bool) => "not",
        ("~", Sort::Bits(_)) => "bvnot",
        ("-", Sort::Bits(kind)) => return binary("-", &Term::literal(kind, 0)?, a),
        _ => return Err("unsupported unary refinement operator"),
    };
    Ok((
        Term {
            sort: a.sort,
            text: format!("({opcode} {})", a.text),
            fields: Names::new(),
        },
        None,
    ))
}

pub(super) fn binary(op: &str, a: &Term, b: &Term) -> Result<(Term, Option<String>)> {
    if matches!(a.sort, Sort::Product | Sort::Boxed)
        || matches!(b.sort, Sort::Product | Sort::Boxed)
    {
        return Err("select scalar fields before comparing refined aggregates");
    }
    if a.sort != b.sort {
        return Err("mixed refinement operand types");
    }
    let (x, y) = (&a.text, &b.text);
    if matches!(op, "==" | "!=") {
        let cmp = if op == "==" { "=" } else { "distinct" };
        return Ok((Term::boolean(format!("({cmp} {x} {y})")), None));
    }
    let Sort::Bits(kind) = a.sort else {
        let op = match op {
            "&&" => "and",
            "||" => "or",
            _ => return Err("invalid Boolean operator"),
        };
        return Ok((Term::boolean(format!("({op} {x} {y})")), None));
    };
    let sign = if kind.signed() { 's' } else { 'u' };
    let cmp = match op {
        "<" => "lt",
        "<=" => "le",
        ">" => "gt",
        ">=" => "ge",
        _ => "",
    };
    if !cmp.is_empty() {
        return Ok((Term::boolean(format!("(bv{sign}{cmp} {x} {y})")), None));
    }
    let wrapping = numeric::wrapping_intrinsic(op)
        .or_else(|| numeric::wrapping_operator(op).and_then(numeric::wrapping_intrinsic));
    let base = wrapping.unwrap_or(op);
    let mut defined = None;
    let opcode = match base {
        "+" | "-" | "*" => {
            let opcode = match base {
                "+" => "add",
                "-" => "sub",
                _ => "mul",
            };
            if wrapping.is_none() {
                defined = Some(format!("(not (bv{sign}{opcode}o {x} {y}))"));
            }
            format!("bv{opcode}")
        }
        "/" | "%" => {
            let zero = Term::literal(kind, 0)?.text;
            let ok = format!("(distinct {y} {zero})");
            defined = Some(if base == "/" && kind.signed() {
                format!("(and {ok} (not (bvsdivo {x} {y})))")
            } else {
                ok
            });
            let opcode = if base == "/" { "div" } else { "rem" };
            format!("bv{sign}{opcode}")
        }
        "&" => "bvand".into(),
        "|" => "bvor".into(),
        "^" => "bvxor".into(),
        _ => return Err("unsupported refinement operator"),
    };
    Ok((
        Term {
            sort: a.sort,
            text: format!("({opcode} {x} {y})"),
            fields: Names::new(),
        },
        defined,
    ))
}

pub(super) fn predicate(pred: &Predicate, value: &Term, old: &Names) -> Result<String> {
    fn place<'a>(e: &Expr, pred: &Predicate, value: &'a Term, old: &'a Names) -> Option<&'a Term> {
        let mut fields = vec![];
        let mut base = e;
        while let ExprKind::Field(..) | ExprKind::Index(..) = &base.kind {
            if fields.len() >= MAX_PREDICATE_NODES {
                return None;
            }
            match &base.kind {
                ExprKind::Field(inner, name) => {
                    fields.push(name.clone());
                    base = inner;
                }
                ExprKind::Index(inner, index)
                    if let ExprKind::Literal(Literal::Int(n)) = index.kind =>
                {
                    fields.push(usize::try_from(n).ok()?.to_string());
                    base = inner;
                }
                _ => return None,
            }
        }
        let ExprKind::Name(n) = &base.kind else {
            return None;
        };
        let root = if n == &pred.binder {
            value
        } else {
            old.get(n)?
        };
        fields.into_iter().rev().try_fold(root, |t, field| {
            (t.sort == Sort::Product)
                .then(|| t.fields.get(&field))
                .flatten()
        })
    }
    fn encode(
        e: &Expr,
        pred: &Predicate,
        value: &Term,
        old: &Names,
        expected: Option<IntegerKind>,
        fuel: &mut usize,
    ) -> Result<(Term, String)> {
        *fuel = fuel
            .checked_sub(1)
            .ok_or("refinement predicate exceeds work limit")?;
        let term = match &e.kind {
            ExprKind::Literal(Literal::Bool(v)) => Term::boolean(v.to_string()),
            ExprKind::Literal(Literal::Int(n)) => {
                Term::literal(expected.ok_or("ambiguous integer width")?, *n)?
            }
            ExprKind::Literal(Literal::WideInt(n)) if expected == Some(IntegerKind::U128) => {
                Term::wide(*n)
            }
            ExprKind::Name(_) | ExprKind::Field(..) | ExprKind::Index(..) => {
                place(e, pred, value, old)
                    .ok_or("unknown refinement place")?
                    .clone()
            }
            ExprKind::Match {
                value: subject,
                arms,
            } if let Some(boxed) = place(subject, pred, value, old)
                && boxed.sort == Sort::Boxed
                && let [(pattern, body)] = arms.as_slice()
                && let PatternKind::Constructor {
                    name,
                    fields,
                    named: false,
                } = &pattern.kind
                && name == crate::fip::BOX_TYPE
                && let [(field, binding)] = fields.as_slice()
                && field == crate::fip::BOX_FIELD
                && let PatternKind::Bind(local) = &binding.kind
                && local != &pred.binder =>
            {
                let mut scope = old.clone();
                scope.insert(local.clone(), boxed.fields[field].clone());
                return encode(body, pred, value, &scope, expected, fuel);
            }
            ExprKind::Unary(op, a) => {
                let (a, ok) = encode(a, pred, value, old, expected, fuel)?;
                let (term, defined) = unary(op, &a)?;
                let ok = match defined {
                    Some(defined) => format!("(and {ok} {defined})"),
                    None => ok,
                };
                return Ok((term, ok));
            }
            ExprKind::Binary(op, l, r) => {
                let width = [l, r]
                    .iter()
                    .find_map(|e| match place(e, pred, value, old)?.sort {
                        Sort::Bits(kind) => Some(kind),
                        _ => None,
                    })
                    .or(expected);
                let (l, left_ok) = encode(l, pred, value, old, width, fuel)?;
                let width = if let Sort::Bits(kind) = l.sort {
                    Some(kind)
                } else {
                    width
                };
                let (r, right_ok) = encode(r, pred, value, old, width, fuel)?;
                let (term, defined) = binary(op, &l, &r)?;
                let rhs = match op.as_str() {
                    "&&" => format!("(=> {} {right_ok})", l.text),
                    "||" => format!("(=> (not {}) {right_ok})", l.text),
                    _ => right_ok,
                };
                let ok = format!(
                    "(and {left_ok} {rhs} {})",
                    defined.as_deref().unwrap_or("true")
                );
                if ok.len() + term.text.len() > MAX_QUERY_BYTES {
                    return Err("refinement predicate too large");
                }
                return Ok((term, ok));
            }
            _ => return Err("unsupported refinement predicate"),
        };
        Ok((term, "true".into()))
    }

    let kind = IntegerKind::from_type(&pred.base);
    let expected = if pred.base.name() == crate::fip::BOX_TYPE {
        Sort::Boxed
    } else if pred.base.name() == "bool" {
        Sort::Bool
    } else {
        kind.map_or(Sort::Product, Sort::Bits)
    };
    if value.sort != expected {
        return Err("refinement width mismatch");
    }
    let mut fuel = MAX_PREDICATE_NODES;
    let (term, defined) = encode(&pred.expr, pred, value, old, kind, &mut fuel)?;
    if term.sort != Sort::Bool {
        return Err("refinement predicate must be Boolean");
    }
    Ok(format!("(and {defined} {})", term.text))
}
