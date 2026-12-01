//! Tensor graph fusion (design §28.1 item 4 and §28.5).
//!
//! A [`TensorGraph`] is a DAG of vector operations over named inputs and
//! declared weight matrices. [`TensorGraph::evaluate`] is the unfused
//! reference: every node writes a whole intermediate vector, matrix-vector
//! products and RMSNorm go through `vesper-tensor`, and a quantized matrix is
//! dequantized into a full FP32 matrix before its product.
//! [`TensorGraph::fuse`] saturates the graph with [`RULES`] and extracts the
//! cheapest equivalent term, which [`FusedTensor::evaluate`] runs: a `Fuse`
//! node is one pass that computes its whole elementwise body per output lane,
//! with a matrix row dot product as a possible leaf.
//!
//! Exactness: every rule except `rmsnorm-prologue` keeps each lane's sequence
//! of FP32 (or checked `i32`) operations, so fused and unfused results are
//! bit-identical. `rmsnorm-prologue` factors the inverse RMS out of the dot
//! product, `inv * sum(W[c] * (w[c] * x[c]))` instead of
//! `sum(W[c] * (w[c] * (inv * x[c])))`; see [`rmsnorm_tolerance`].
use crate::engine::{self, Extracted, Node};
use crate::witness::{RuleSet, Summary, Witness};
use crate::{Error, MAX_ELEMENTS, MAX_NODES, NO_CHILD, UNIT_ROUNDOFF, next_owner, valid_name};
use std::collections::HashMap;
use std::fmt::Write as _;
use std::sync::OnceLock;
use vesper_tensor::quant::{Matrix, WeightFormat};

/// The tensor rule set. `:cost` is the cost model: a node that writes a
/// whole intermediate vector costs 16 (one memory round trip), a materialized
/// dequantized matrix 64, and work inside a fused lane 1-2.
pub const RULES: &str = r#"
(sort M)
(sort T)
(sort E)
(constructor Mat (String) M)
(constructor Deq (String) M :cost 64)
(constructor QView (String) M)
(constructor In (String) T)
(constructor MatVec (M T) T :cost 16)
(constructor RmsNorm (T T i64) T :cost 16)
(constructor RmsMatVec (M T T i64) T :cost 14)
(constructor Act (i64 T) T :cost 16)
(constructor Add (T T) T :cost 16)
(constructor Mul (T T) T :cost 16)
(constructor Scale (i64 T) T :cost 16)
(constructor Fuse (E) T :cost 16)
(constructor Lane (T) E)
(constructor Dot (M T) E :cost 2)
(constructor EAct (i64 E) E)
(constructor EAdd (E E) E)
(constructor EMul (E E) E)
(constructor EScale (i64 E) E)
; ew-act / ew-add / ew-mul / ew-scale: an elementwise node is a one-op kernel.
(rewrite (Act a x) (Fuse (EAct a (Lane x))))
(rewrite (Add x y) (Fuse (EAdd (Lane x) (Lane y))))
(rewrite (Mul x y) (Fuse (EMul (Lane x) (Lane y))))
(rewrite (Scale c x) (Fuse (EScale c (Lane x))))
; ew-inline: reading lane i of a fused kernel is computing its body at i.
(rewrite (Lane (Fuse e)) e)
; matvec-epilogue: lane i of a matvec is the dot product of row i.
(rewrite (Lane (MatVec m x)) (Dot m x))
; dequant-into-matmul: every consumer of a matrix may dequantize it in place.
(rewrite (Deq q) (QView q))
; rmsnorm-prologue: the inverse RMS factors out of each row dot product.
(rewrite (MatVec m (RmsNorm x w e)) (RmsMatVec m x w e))
"#;

/// Constructor names of [`RULES`], as extracted terms carry them.
mod ctor {
    pub(super) const MAT: &str = "Mat";
    pub(super) const DEQ: &str = "Deq";
    pub(super) const Q_VIEW: &str = "QView";
    pub(super) const IN: &str = "In";
    pub(super) const MAT_VEC: &str = "MatVec";
    pub(super) const RMS_NORM: &str = "RmsNorm";
    pub(super) const RMS_MAT_VEC: &str = "RmsMatVec";
    pub(super) const ACT: &str = "Act";
    pub(super) const ADD: &str = "Add";
    pub(super) const MUL: &str = "Mul";
    pub(super) const SCALE: &str = "Scale";
    pub(super) const FUSE: &str = "Fuse";
    pub(super) const LANE: &str = "Lane";
    pub(super) const DOT: &str = "Dot";
    pub(super) const E_ACT: &str = "EAct";
    pub(super) const E_ADD: &str = "EAdd";
    pub(super) const E_MUL: &str = "EMul";
    pub(super) const E_SCALE: &str = "EScale";
}

/// Prefix of the binding that names graph node `i` (`t{i}`).
const NODE_PREFIX: &str = "t";

/// Names of the rewrites of [`RULES`], in order (each has a lemma in
/// [`crate::RULE_LEMMAS`]).
pub const REWRITE_NAMES: &[&str] = &[
    "ew-act",
    "ew-add",
    "ew-mul",
    "ew-scale",
    "ew-inline",
    "matvec-epilogue",
    "dequant-into-matmul",
    "rmsnorm-prologue",
];

/// [`RULES`] parsed for the witness checker.
pub fn rule_set() -> Result<&'static RuleSet, Error> {
    static SET: OnceLock<Result<RuleSet, Error>> = OnceLock::new();
    SET.get_or_init(|| RuleSet::parse(RULES, REWRITE_NAMES))
        .as_ref()
        .map_err(Clone::clone)
}

/// Elementwise activation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Activation {
    /// `max(v, 0)` (FP32 and `i32`).
    Relu,
    /// `v * sigmoid(v)` via `vesper_tensor::ops::silu` (FP32 only).
    Silu,
}

// An activation's integer argument in the `Act` and `EAct` constructors.
const ACT_CODE_RELU: i64 = 0;
const ACT_CODE_SILU: i64 = 1;

impl Activation {
    fn code(self) -> i64 {
        match self {
            Activation::Relu => ACT_CODE_RELU,
            Activation::Silu => ACT_CODE_SILU,
        }
    }
    fn from_code(code: i64) -> Result<Self, Error> {
        match code {
            ACT_CODE_RELU => Ok(Activation::Relu),
            ACT_CODE_SILU => Ok(Activation::Silu),
            _ => Err(Error::Extraction(format!("unknown activation {code}"))),
        }
    }
}

/// Element type of a vector.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DType {
    /// IEEE binary32, evaluated in program order without `mul_add`.
    F32,
    /// Checked two's-complement `i32`; overflow is [`Error::Overflow`].
    I32,
}

// An element type's code for the Vesper shape checks (`DTYPE_I32` in
// `vesper/src/lib.ves`).
const DTYPE_CODE_F32: u64 = 0;
const DTYPE_CODE_I32: u64 = 1;

fn dtype_code(d: DType) -> u64 {
    match d {
        DType::F32 => DTYPE_CODE_F32,
        DType::I32 => DTYPE_CODE_I32,
    }
}

// `fusion_check_binary_shape` results (`vesper/src/lib.ves`).
const SHAPE_OK: u64 = 0;
const SHAPE_DTYPE_MISMATCH: u64 = 1;
const SHAPE_LEN_MISMATCH: u64 = 2;

/// A vector value.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    /// FP32 lanes.
    F32(Vec<f32>),
    /// `i32` lanes.
    I32(Vec<i32>),
}

impl Value {
    fn len(&self) -> usize {
        match self {
            Value::F32(v) => v.len(),
            Value::I32(v) => v.len(),
        }
    }
    fn f32(&self) -> Result<&[f32], Error> {
        match self {
            Value::F32(v) => Ok(v),
            Value::I32(_) => Err(Error::Shape("expected an FP32 vector")),
        }
    }
    fn lane(&self, i: usize) -> Lane {
        match self {
            Value::F32(v) => Lane::F(v[i]),
            Value::I32(v) => Lane::I(v[i]),
        }
    }
}

/// A node handle of one [`TensorGraph`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Tensor {
    owner: u64,
    index: u32,
}

/// A declared weight matrix of one [`TensorGraph`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct MatrixRef {
    owner: u64,
    index: u32,
}

#[derive(Clone, Debug, PartialEq)]
enum Op {
    Input(String),
    MatVec(usize, usize),
    RmsNorm(usize, usize, usize),
    Act(Activation, usize),
    Add(usize, usize),
    Mul(usize, usize),
    Scale(usize, usize),
}

#[derive(Clone, Debug, PartialEq)]
struct NodeInfo {
    op: Op,
    dtype: DType,
    len: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct MatrixDecl {
    name: String,
    rows: usize,
    cols: usize,
    format: WeightFormat,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Scalar {
    F32(f32),
    I32(i32),
}

/// Shared declarations a fused term is evaluated against.
#[derive(Clone, Debug, PartialEq)]
struct Decls {
    inputs: HashMap<String, (DType, usize)>,
    matrices: HashMap<String, MatrixDecl>,
    params: Vec<Scalar>,
}

/// Named input vectors and weight matrices.
#[derive(Clone, Debug, Default)]
pub struct TensorEnv {
    vectors: HashMap<String, Value>,
    matrices: HashMap<String, Matrix>,
}

impl TensorEnv {
    /// An empty environment.
    pub fn new() -> Self {
        Self::default()
    }
    /// Binds an FP32 input vector.
    pub fn vector_f32(&mut self, name: &str, data: Vec<f32>) -> &mut Self {
        self.vectors.insert(name.to_owned(), Value::F32(data));
        self
    }
    /// Binds an `i32` input vector.
    pub fn vector_i32(&mut self, name: &str, data: Vec<i32>) -> &mut Self {
        self.vectors.insert(name.to_owned(), Value::I32(data));
        self
    }
    /// Binds a weight matrix (FP32, Q8_0 or Q4_0).
    pub fn matrix(&mut self, name: &str, matrix: Matrix) -> &mut Self {
        self.matrices.insert(name.to_owned(), matrix);
        self
    }
}

/// A tensor dataflow graph.
#[derive(Debug)]
pub struct TensorGraph {
    owner: u64,
    nodes: Vec<NodeInfo>,
    matrices: Vec<MatrixDecl>,
    decls: Decls,
}

/// A clone is a new graph: it gets a fresh owner tag, so handles of the
/// original are `InvalidNode` on the copy once the two can diverge.
impl Clone for TensorGraph {
    fn clone(&self) -> Self {
        Self {
            owner: next_owner(),
            nodes: self.nodes.clone(),
            matrices: self.matrices.clone(),
            decls: self.decls.clone(),
        }
    }
}

impl Default for TensorGraph {
    fn default() -> Self {
        Self::new()
    }
}

impl TensorGraph {
    /// An empty graph.
    pub fn new() -> Self {
        Self {
            owner: next_owner(),
            nodes: Vec::new(),
            matrices: Vec::new(),
            decls: Decls {
                inputs: HashMap::new(),
                matrices: HashMap::new(),
                params: Vec::new(),
            },
        }
    }

    fn node(&self, t: Tensor) -> Result<&NodeInfo, Error> {
        if !crate::binding::fusion_check_handle(
            t.owner,
            self.owner,
            u64::from(t.index),
            self.nodes.len() as u64,
        ) {
            return Err(Error::InvalidNode);
        }
        Ok(&self.nodes[t.index as usize])
    }

    fn push(&mut self, op: Op, dtype: DType, len: usize) -> Result<Tensor, Error> {
        if !crate::binding::fusion_has_capacity(self.nodes.len() as u64, MAX_NODES as u64) {
            return Err(Error::Limit("graph nodes"));
        }
        self.nodes.push(NodeInfo { op, dtype, len });
        Ok(Tensor {
            owner: self.owner,
            index: (self.nodes.len() - 1) as u32,
        })
    }

    fn param(&mut self, s: Scalar) -> Result<usize, Error> {
        if !crate::binding::fusion_has_capacity(self.decls.params.len() as u64, MAX_NODES as u64) {
            return Err(Error::Limit("graph parameters"));
        }
        self.decls.params.push(s);
        Ok(self.decls.params.len() - 1)
    }

    /// Declares a named input vector.
    pub fn input(&mut self, name: &str, dtype: DType, len: usize) -> Result<Tensor, Error> {
        valid_name(name)?;
        if !crate::binding::fusion_valid_dim(len as u64, MAX_ELEMENTS as u64) {
            return Err(Error::Limit("vector length"));
        }
        if self.decls.inputs.contains_key(name) {
            return Err(Error::InvalidName(name.to_owned()));
        }
        self.decls.inputs.insert(name.to_owned(), (dtype, len));
        self.push(Op::Input(name.to_owned()), dtype, len)
    }

    /// Declares a named `[rows, cols]` weight matrix.
    pub fn matrix(
        &mut self,
        name: &str,
        rows: usize,
        cols: usize,
        format: WeightFormat,
    ) -> Result<MatrixRef, Error> {
        const MATRIX_OK: u64 = 0;
        const MATRIX_LIMIT: u64 = 1;
        const MATRIX_QUANT_SHAPE: u64 = 2;
        valid_name(name)?;
        match crate::binding::fusion_valid_matrix_dims(
            rows as u64,
            cols as u64,
            MAX_ELEMENTS as u64,
            vesper_tensor::quant::BLOCK as u64,
            format != WeightFormat::F32,
        ) {
            MATRIX_OK => {}
            MATRIX_LIMIT => return Err(Error::Limit("matrix size")),
            MATRIX_QUANT_SHAPE => {
                return Err(Error::Shape(
                    "quantized matrix needs whole 32-element row blocks",
                ));
            }
            _ => unreachable!("unexpected matrix dim code"),
        }
        if self.decls.matrices.contains_key(name)
            || !crate::binding::fusion_has_capacity(self.matrices.len() as u64, MAX_NODES as u64)
        {
            return Err(Error::InvalidName(name.to_owned()));
        }
        let decl = MatrixDecl {
            name: name.to_owned(),
            rows,
            cols,
            format,
        };
        self.decls.matrices.insert(name.to_owned(), decl.clone());
        self.matrices.push(decl);
        Ok(MatrixRef {
            owner: self.owner,
            index: (self.matrices.len() - 1) as u32,
        })
    }

    /// `out[r] = sum_c W[r, c] * x[c]` (FP32 activations).
    pub fn matvec(&mut self, m: MatrixRef, x: Tensor) -> Result<Tensor, Error> {
        if !crate::binding::fusion_check_handle(
            m.owner,
            self.owner,
            u64::from(m.index),
            self.matrices.len() as u64,
        ) {
            return Err(Error::InvalidNode);
        }
        let decl = self.matrices[m.index as usize].clone();
        let xi = self.node(x)?;
        if xi.dtype != DType::F32 {
            return Err(Error::Unsupported("matvec over i32 activations"));
        }
        if xi.len != decl.cols {
            return Err(Error::Shape("matvec inner dimension"));
        }
        self.push(
            Op::MatVec(m.index as usize, x.index as usize),
            DType::F32,
            decl.rows,
        )
    }

    /// `vesper_tensor::ops::rms_norm(x, weight, epsilon)`.
    pub fn rms_norm(&mut self, x: Tensor, weight: Tensor, epsilon: f32) -> Result<Tensor, Error> {
        let (xi, wi) = (self.node(x)?.clone(), self.node(weight)?.clone());
        if xi.dtype != DType::F32 || wi.dtype != DType::F32 {
            return Err(Error::Unsupported("rms_norm over i32"));
        }
        if crate::binding::fusion_check_binary_shape(
            DTYPE_CODE_F32,
            xi.len as u64,
            DTYPE_CODE_F32,
            wi.len as u64,
        ) != SHAPE_OK
        {
            return Err(Error::Shape("rms_norm weight length"));
        }
        if !(epsilon.is_finite() && epsilon > 0.0) {
            return Err(Error::Parameter("rms_norm epsilon"));
        }
        let e = self.param(Scalar::F32(epsilon))?;
        self.push(
            Op::RmsNorm(x.index as usize, weight.index as usize, e),
            DType::F32,
            xi.len,
        )
    }

    fn binary(&mut self, a: Tensor, b: Tensor, mul: bool) -> Result<Tensor, Error> {
        let (ai, bi) = (self.node(a)?.clone(), self.node(b)?.clone());
        match crate::binding::fusion_check_binary_shape(
            dtype_code(ai.dtype),
            ai.len as u64,
            dtype_code(bi.dtype),
            bi.len as u64,
        ) {
            SHAPE_OK => {}
            SHAPE_DTYPE_MISMATCH => return Err(Error::Shape("elementwise operand types")),
            SHAPE_LEN_MISMATCH => return Err(Error::Shape("elementwise operand lengths")),
            _ => unreachable!("unexpected binary shape code"),
        }
        let (a, b) = (a.index as usize, b.index as usize);
        self.push(
            if mul { Op::Mul(a, b) } else { Op::Add(a, b) },
            ai.dtype,
            ai.len,
        )
    }

    /// Elementwise `a + b`.
    pub fn add(&mut self, a: Tensor, b: Tensor) -> Result<Tensor, Error> {
        self.binary(a, b, false)
    }

    /// Elementwise `a * b`.
    pub fn mul(&mut self, a: Tensor, b: Tensor) -> Result<Tensor, Error> {
        self.binary(a, b, true)
    }

    /// Elementwise `c * x` for an FP32 vector.
    pub fn scale_f32(&mut self, c: f32, x: Tensor) -> Result<Tensor, Error> {
        let xi = self.node(x)?.clone();
        if xi.dtype != DType::F32 {
            return Err(Error::Shape("scale_f32 of an i32 vector"));
        }
        if !c.is_finite() {
            return Err(Error::NonFinite);
        }
        let p = self.param(Scalar::F32(c))?;
        self.push(Op::Scale(p, x.index as usize), DType::F32, xi.len)
    }

    /// Elementwise checked `c * x` for an `i32` vector.
    pub fn scale_i32(&mut self, c: i32, x: Tensor) -> Result<Tensor, Error> {
        let xi = self.node(x)?.clone();
        if xi.dtype != DType::I32 {
            return Err(Error::Shape("scale_i32 of an FP32 vector"));
        }
        let p = self.param(Scalar::I32(c))?;
        self.push(Op::Scale(p, x.index as usize), DType::I32, xi.len)
    }

    /// Elementwise activation.
    pub fn activation(&mut self, act: Activation, x: Tensor) -> Result<Tensor, Error> {
        let xi = self.node(x)?.clone();
        if !crate::binding::fusion_check_activation(act == Activation::Silu, dtype_code(xi.dtype)) {
            return Err(Error::Unsupported("silu over i32"));
        }
        self.push(Op::Act(act, x.index as usize), xi.dtype, xi.len)
    }

    /// Element type and length of `t`.
    pub fn shape(&self, t: Tensor) -> Result<(DType, usize), Error> {
        let n = self.node(t)?;
        Ok((n.dtype, n.len))
    }

    fn reachable(&self, root: usize) -> Vec<bool> {
        let n = self.nodes.len();
        let mut c0 = Vec::with_capacity(n);
        let mut c1 = Vec::with_capacity(n);
        for node in &self.nodes {
            let (a, b) = match node.op {
                Op::Input(_) => (NO_CHILD, NO_CHILD),
                Op::MatVec(_, x) | Op::Act(_, x) | Op::Scale(_, x) => (x as u64, NO_CHILD),
                Op::Add(a, b) | Op::Mul(a, b) | Op::RmsNorm(a, b, _) => (a as u64, b as u64),
            };
            c0.push(a);
            c1.push(b);
        }
        let mut seen = vec![0u8; n];
        crate::binding::fusion_reachable(&c0, &c1, root as u64, &mut seen);
        seen.into_iter().map(|b| b != 0).collect()
    }

    fn bindings(&self, root: usize) -> String {
        let live = self.reachable(root);
        let mut out = String::new();
        // Node operands always precede the node, so index order is a valid
        // definition order.
        for (i, n) in self.nodes.iter().enumerate() {
            if !live[i] {
                continue;
            }
            let body = match &n.op {
                Op::Input(name) => format!("({} \"{name}\")", ctor::IN),
                Op::MatVec(m, x) => {
                    let d = &self.matrices[*m];
                    let head = if d.format == WeightFormat::F32 {
                        ctor::MAT
                    } else {
                        ctor::DEQ
                    };
                    format!(
                        "({} ({head} \"{}\") {NODE_PREFIX}{x})",
                        ctor::MAT_VEC,
                        d.name
                    )
                }
                Op::RmsNorm(x, w, e) => {
                    format!("({} {NODE_PREFIX}{x} {NODE_PREFIX}{w} {e})", ctor::RMS_NORM)
                }
                Op::Act(a, x) => format!("({} {} {NODE_PREFIX}{x})", ctor::ACT, a.code()),
                Op::Add(a, b) => format!("({} {NODE_PREFIX}{a} {NODE_PREFIX}{b})", ctor::ADD),
                Op::Mul(a, b) => format!("({} {NODE_PREFIX}{a} {NODE_PREFIX}{b})", ctor::MUL),
                Op::Scale(p, x) => format!("({} {p} {NODE_PREFIX}{x})", ctor::SCALE),
            };
            let _ = writeln!(out, "(let {NODE_PREFIX}{i} {body})");
        }
        out
    }

    /// Kernel count of the unfused graph rooted at `root`: every reachable
    /// non-input node writes one intermediate vector.
    pub fn kernels(&self, root: Tensor) -> Result<usize, Error> {
        self.node(root)?;
        let live: Vec<u8> = self
            .reachable(root.index as usize)
            .into_iter()
            .map(u8::from)
            .collect();
        let is_input: Vec<u8> = self
            .nodes
            .iter()
            .map(|n| u8::from(matches!(n.op, Op::Input(_))))
            .collect();
        Ok(crate::binding::fusion_count_live_non_inputs(&live, &is_input) as usize)
    }

    /// Saturates the graph rooted at `root` with [`RULES`] and extracts the
    /// cheapest equivalent term.
    pub fn fuse(&self, root: Tensor) -> Result<FusedTensor, Error> {
        self.node(root)?;
        let r = root.index as usize;
        let bindings = self.bindings(r);
        let fusion = engine::fuse(RULES, rule_set()?, &bindings, &format!("{NODE_PREFIX}{r}"))?;
        let fused = FusedTensor {
            decls: self.decls.clone(),
            unfused_cost: fusion.before.cost,
            unfused_kernels: self.kernels(root)?,
            term: fusion.term,
            source: fusion.source,
            witness: fusion.witness,
            summary: fusion.summary,
        };
        // Reject a term outside the grammar now rather than at evaluation.
        fused.lengths()?;
        Ok(fused)
    }

    /// Unfused reference evaluation of `root`.
    pub fn evaluate(&self, root: Tensor, env: &TensorEnv) -> Result<Value, Error> {
        self.node(root)?;
        let live = self.reachable(root.index as usize);
        let mut values: Vec<Option<Value>> = vec![None; self.nodes.len()];
        for (i, n) in self.nodes.iter().enumerate() {
            if !live[i] {
                continue;
            }
            let get = |j: usize| values[j].as_ref().expect("operands precede nodes");
            let v = match &n.op {
                Op::Input(name) => input(&self.decls, env, name)?,
                Op::MatVec(m, x) => {
                    let matrix = matrix(&self.decls, env, &self.matrices[*m].name)?;
                    let dense = materialize(matrix)?;
                    let mut out = vec![0.0; dense.rows()];
                    dense.matvec(get(*x).f32()?, &mut out)?;
                    finite(Value::F32(out))?
                }
                Op::RmsNorm(x, w, e) => {
                    let x = get(*x).f32()?;
                    let mut out = vec![0.0; x.len()];
                    vesper_tensor::ops::rms_norm(
                        &mut out,
                        x,
                        get(*w).f32()?,
                        f32_param(&self.decls, *e)?,
                    )?;
                    finite(Value::F32(out))?
                }
                Op::Act(a, x) => map1(get(*x), |l| act(*a, l))?,
                Op::Scale(p, x) => {
                    let c = self.decls.params[*p];
                    map1(get(*x), |l| scale(c, l))?
                }
                Op::Add(a, b) => map2(get(*a), get(*b), add)?,
                Op::Mul(a, b) => map2(get(*a), get(*b), mul)?,
            };
            values[i] = Some(v);
        }
        Ok(values[root.index as usize].take().expect("root evaluated"))
    }
}

fn input(decls: &Decls, env: &TensorEnv, name: &str) -> Result<Value, Error> {
    let &(dtype, len) = decls
        .inputs
        .get(name)
        .ok_or_else(|| Error::Extraction(format!("undeclared input {name}")))?;
    let v = env
        .vectors
        .get(name)
        .ok_or_else(|| Error::Missing(name.to_owned()))?;
    match (dtype, v) {
        (DType::F32, Value::F32(data)) if data.len() == len => {
            if data.iter().any(|x| !x.is_finite()) {
                return Err(Error::NonFinite);
            }
        }
        (DType::I32, Value::I32(data)) if data.len() == len => {}
        _ => return Err(Error::Shape("input does not match its declaration")),
    }
    Ok(v.clone())
}

fn matrix<'a>(decls: &Decls, env: &'a TensorEnv, name: &str) -> Result<&'a Matrix, Error> {
    let d = decls
        .matrices
        .get(name)
        .ok_or_else(|| Error::Extraction(format!("undeclared matrix {name}")))?;
    let m = env
        .matrices
        .get(name)
        .ok_or_else(|| Error::Missing(name.to_owned()))?;
    if m.rows() != d.rows || m.cols() != d.cols || m.format() != d.format {
        return Err(Error::Shape("matrix does not match its declaration"));
    }
    Ok(m)
}

/// The unfused dequantization step: a whole FP32 copy of the matrix.
fn materialize(m: &Matrix) -> Result<Matrix, Error> {
    if m.format() == WeightFormat::F32 {
        return Ok(m.clone());
    }
    let (rows, cols) = (m.rows(), m.cols());
    let mut data = vec![0.0; rows * cols];
    for (r, row) in data.chunks_exact_mut(cols).enumerate() {
        m.dequantize_row(r, row)?;
    }
    Ok(Matrix::f32(rows, cols, data)?)
}

fn f32_param(decls: &Decls, p: usize) -> Result<f32, Error> {
    match decls.params.get(p) {
        Some(Scalar::F32(v)) => Ok(*v),
        _ => Err(Error::Extraction(format!("parameter {p} is not FP32"))),
    }
}

fn finite(v: Value) -> Result<Value, Error> {
    if let Value::F32(data) = &v
        && data.iter().any(|x| !x.is_finite())
    {
        return Err(Error::NonFinite);
    }
    Ok(v)
}

/// One lane of a vector.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Lane {
    F(f32),
    I(i32),
}

fn lane_f(v: f32) -> Result<Lane, Error> {
    if v.is_finite() {
        Ok(Lane::F(v))
    } else {
        Err(Error::NonFinite)
    }
}

// The scalar semantics shared by both evaluators: fusion changes which pass
// computes a lane, never the operation applied to it.
fn act(a: Activation, l: Lane) -> Result<Lane, Error> {
    match (a, l) {
        (Activation::Relu, Lane::F(v)) => Ok(Lane::F(if v > 0.0 { v } else { 0.0 })),
        (Activation::Relu, Lane::I(v)) => Ok(Lane::I(v.max(0))),
        (Activation::Silu, Lane::F(v)) => lane_f(vesper_tensor::ops::silu(v)),
        (Activation::Silu, Lane::I(_)) => Err(Error::Unsupported("silu over i32")),
    }
}
fn scale(c: Scalar, l: Lane) -> Result<Lane, Error> {
    match (c, l) {
        (Scalar::F32(c), Lane::F(v)) => lane_f(c * v),
        (Scalar::I32(c), Lane::I(v)) => c.checked_mul(v).map(Lane::I).ok_or(Error::Overflow),
        _ => Err(Error::Shape("scale parameter type")),
    }
}
fn add(a: Lane, b: Lane) -> Result<Lane, Error> {
    match (a, b) {
        (Lane::F(a), Lane::F(b)) => lane_f(a + b),
        (Lane::I(a), Lane::I(b)) => a.checked_add(b).map(Lane::I).ok_or(Error::Overflow),
        _ => Err(Error::Shape("elementwise operand types")),
    }
}
fn mul(a: Lane, b: Lane) -> Result<Lane, Error> {
    match (a, b) {
        (Lane::F(a), Lane::F(b)) => lane_f(a * b),
        (Lane::I(a), Lane::I(b)) => a.checked_mul(b).map(Lane::I).ok_or(Error::Overflow),
        _ => Err(Error::Shape("elementwise operand types")),
    }
}

fn collect(
    lanes: impl Iterator<Item = Result<Lane, Error>>,
    dtype_of: &Value,
) -> Result<Value, Error> {
    match dtype_of {
        Value::F32(_) => lanes
            .map(|l| match l? {
                Lane::F(v) => Ok(v),
                Lane::I(_) => Err(Error::Shape("lane type")),
            })
            .collect::<Result<Vec<_>, _>>()
            .map(Value::F32),
        Value::I32(_) => lanes
            .map(|l| match l? {
                Lane::I(v) => Ok(v),
                Lane::F(_) => Err(Error::Shape("lane type")),
            })
            .collect::<Result<Vec<_>, _>>()
            .map(Value::I32),
    }
}
fn map1(x: &Value, f: impl Fn(Lane) -> Result<Lane, Error>) -> Result<Value, Error> {
    collect((0..x.len()).map(|i| f(x.lane(i))), x)
}
fn map2(
    a: &Value,
    b: &Value,
    f: impl Fn(Lane, Lane) -> Result<Lane, Error>,
) -> Result<Value, Error> {
    if a.len() != b.len() {
        return Err(Error::Shape("elementwise operand lengths"));
    }
    collect((0..a.len()).map(|i| f(a.lane(i), b.lane(i))), a)
}

/// Fusion statistics.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Report {
    /// egglog cost of the input graph.
    pub cost_before: u64,
    /// egglog cost of the extracted term.
    pub cost_after: u64,
    /// Passes that write a vector in the unfused graph.
    pub kernels_before: usize,
    /// Passes that write a vector in the fused term.
    pub kernels_after: usize,
    /// Dequantized FP32 matrices the fused term still materializes.
    pub materialized_dequant: usize,
}

/// The extracted fused term of a [`TensorGraph`].
#[derive(Clone, Debug)]
pub struct FusedTensor {
    decls: Decls,
    unfused_cost: u64,
    unfused_kernels: usize,
    term: Extracted,
    source: (Vec<Node>, usize),
    witness: Witness,
    summary: Summary,
}

impl FusedTensor {
    /// The rewrite witness from the input graph to the fused term; it was
    /// checked by [`crate::witness::check`] before this value was returned.
    pub fn witness(&self) -> &Witness {
        &self.witness
    }

    /// What checking the witness established (steps and rules used).
    pub fn witness_summary(&self) -> &Summary {
        &self.summary
    }

    /// Checks `witness` against this fusion's source and fused terms.
    pub fn check_witness(&self, witness: &Witness) -> Result<Summary, Error> {
        crate::witness::check(
            rule_set()?,
            (&self.source.0, self.source.1),
            (&self.term.nodes, self.term.root),
            witness,
        )
    }

    /// The fused term as an s-expression.
    pub fn term(&self) -> &str {
        &self.term.text
    }

    /// Number of `name` constructor nodes in the fused term.
    pub fn count(&self, name: &str) -> usize {
        self.term.count(name)
    }

    /// Fusion statistics.
    pub fn report(&self) -> Report {
        const PASSES: [&str; 8] = [
            ctor::MAT_VEC,
            ctor::RMS_NORM,
            ctor::RMS_MAT_VEC,
            ctor::ACT,
            ctor::ADD,
            ctor::MUL,
            ctor::SCALE,
            ctor::FUSE,
        ];
        Report {
            cost_before: self.unfused_cost,
            cost_after: self.term.cost,
            kernels_before: self.unfused_kernels,
            kernels_after: PASSES.iter().map(|p| self.term.count(p)).sum(),
            materialized_dequant: self.term.count(ctor::DEQ),
        }
    }

    /// Length of every `T`/`E` node (and checks the grammar).
    fn lengths(&self) -> Result<Vec<Option<usize>>, Error> {
        let t = &self.term;
        let mut len: Vec<Option<usize>> = vec![None; t.nodes.len()];
        let rows = |m: usize| -> Result<(usize, usize), Error> {
            let (head, kids) = t.app(m)?;
            if !matches!(head, ctor::MAT | ctor::DEQ | ctor::Q_VIEW) || kids.len() != 1 {
                return Err(Error::Extraction(format!("not a matrix: {head}")));
            }
            let d = self
                .decls
                .matrices
                .get(t.str(kids[0])?)
                .ok_or_else(|| Error::Extraction("undeclared matrix".into()))?;
            Ok((d.rows, d.cols))
        };
        // Children precede parents in the arena.
        for id in 0..t.nodes.len() {
            let crate::engine::Node::App(head, kids) = &t.nodes[id] else {
                continue;
            };
            let k = |i: usize| -> Result<usize, Error> {
                kids.get(i)
                    .and_then(|&c| len[c])
                    .ok_or_else(|| Error::Extraction(format!("malformed {head}")))
            };
            let same = |a: usize, b: usize| -> Result<usize, Error> {
                if a == b {
                    Ok(a)
                } else {
                    Err(Error::Shape("fused operand lengths"))
                }
            };
            len[id] = match head.as_str() {
                ctor::MAT | ctor::DEQ | ctor::Q_VIEW => None,
                ctor::IN => Some(
                    self.decls
                        .inputs
                        .get(t.str(kids[0])?)
                        .ok_or_else(|| Error::Extraction("undeclared input".into()))?
                        .1,
                ),
                ctor::MAT_VEC | ctor::DOT => {
                    let (r, c) = rows(kids[0])?;
                    same(k(1)?, c)?;
                    Some(r)
                }
                ctor::RMS_MAT_VEC => {
                    let (r, c) = rows(kids[0])?;
                    same(same(k(1)?, k(2)?)?, c)?;
                    Some(r)
                }
                ctor::RMS_NORM => Some(same(k(0)?, k(1)?)?),
                ctor::ACT | ctor::SCALE | ctor::E_ACT | ctor::E_SCALE => Some(k(1)?),
                ctor::ADD | ctor::MUL | ctor::E_ADD | ctor::E_MUL => Some(same(k(0)?, k(1)?)?),
                ctor::FUSE | ctor::LANE => Some(k(0)?),
                other => return Err(Error::Extraction(format!("unknown constructor {other}"))),
            };
        }
        if len[t.root].is_none() {
            return Err(Error::Extraction("root is not a tensor".into()));
        }
        Ok(len)
    }

    /// Evaluates the fused term.
    pub fn evaluate(&self, env: &TensorEnv) -> Result<Value, Error> {
        let len = self.lengths()?;
        let mut eval = FusedEval {
            fused: self,
            env,
            values: HashMap::new(),
            len,
            row: Vec::new(),
        };
        eval.tensor(self.term.root)
    }
}

struct FusedEval<'a> {
    fused: &'a FusedTensor,
    env: &'a TensorEnv,
    values: HashMap<usize, Value>,
    len: Vec<Option<usize>>,
    row: Vec<f32>,
}

impl<'a> FusedEval<'a> {
    fn matrix(&self, m: usize) -> Result<(&'a str, &'a Matrix), Error> {
        let (fused, env): (&'a FusedTensor, &'a TensorEnv) = (self.fused, self.env);
        let (head, kids) = fused.term.app(m)?;
        Ok((head, matrix(&fused.decls, env, fused.term.str(kids[0])?)?))
    }

    fn tensor(&mut self, id: usize) -> Result<Value, Error> {
        if let Some(v) = self.values.get(&id) {
            return Ok(v.clone());
        }
        let fused = self.fused;
        let t = &fused.term;
        let (head, kids) = t.app(id)?;
        let v = match head {
            ctor::IN => input(&self.fused.decls, self.env, t.str(kids[0])?)?,
            ctor::MAT_VEC => {
                let x = self.tensor(kids[1])?;
                let (kind, m) = self.matrix(kids[0])?;
                let mut out = vec![0.0; m.rows()];
                if kind == ctor::DEQ {
                    materialize(m)?.matvec(x.f32()?, &mut out)?;
                } else {
                    // `Mat` or `QView`: dequantization happens inside the
                    // row loop, element by element.
                    m.matvec(x.f32()?, &mut out)?;
                }
                finite(Value::F32(out))?
            }
            ctor::RMS_NORM => {
                let (x, w) = (self.tensor(kids[0])?, self.tensor(kids[1])?);
                let x = x.f32()?;
                let mut out = vec![0.0; x.len()];
                let e = f32_param(&self.fused.decls, param_index(t, kids[2])?)?;
                vesper_tensor::ops::rms_norm(&mut out, x, w.f32()?, e)?;
                finite(Value::F32(out))?
            }
            ctor::RMS_MAT_VEC => {
                let (x, w) = (self.tensor(kids[1])?, self.tensor(kids[2])?);
                let e = f32_param(&self.fused.decls, param_index(t, kids[3])?)?;
                let (_, m) = self.matrix(kids[0])?;
                finite(Value::F32(rms_matvec(
                    m,
                    x.f32()?,
                    w.f32()?,
                    e,
                    &mut self.row,
                )?))?
            }
            ctor::ACT => {
                let a = Activation::from_code(t.int(kids[0])?)?;
                map1(&self.tensor(kids[1])?, |l| act(a, l))?
            }
            ctor::SCALE => {
                let c = self.scalar(kids[0])?;
                map1(&self.tensor(kids[1])?, |l| scale(c, l))?
            }
            ctor::ADD => map2(&self.tensor(kids[0])?, &self.tensor(kids[1])?, add)?,
            ctor::MUL => map2(&self.tensor(kids[0])?, &self.tensor(kids[1])?, mul)?,
            ctor::FUSE => {
                let n = self.len[id].ok_or_else(|| Error::Extraction("Fuse length".into()))?;
                self.prepare(kids[0])?;
                let mut lanes = Vec::with_capacity(n);
                for i in 0..n {
                    lanes.push(self.lane(kids[0], i)?);
                }
                match lanes.first() {
                    Some(Lane::I(_)) => {
                        collect(lanes.into_iter().map(Ok), &Value::I32(Vec::new()))?
                    }
                    _ => collect(lanes.into_iter().map(Ok), &Value::F32(Vec::new()))?,
                }
            }
            other => return Err(Error::Extraction(format!("{other} is not a tensor"))),
        };
        self.values.insert(id, v.clone());
        Ok(v)
    }

    fn scalar(&self, id: usize) -> Result<Scalar, Error> {
        let p = param_index(&self.fused.term, id)?;
        self.fused
            .decls
            .params
            .get(p)
            .copied()
            .ok_or_else(|| Error::Extraction(format!("unknown parameter {p}")))
    }

    /// Evaluates every tensor a fused body reads, once, before the lane loop.
    fn prepare(&mut self, e: usize) -> Result<(), Error> {
        let fused = self.fused;
        let t = &fused.term;
        let (head, kids) = t.app(e)?;
        match head {
            ctor::LANE => self.tensor(kids[0]).map(drop),
            ctor::DOT => self.tensor(kids[1]).map(drop),
            ctor::E_ACT | ctor::E_SCALE => self.prepare(kids[1]),
            ctor::E_ADD | ctor::E_MUL => {
                self.prepare(kids[0])?;
                self.prepare(kids[1])
            }
            other => Err(Error::Extraction(format!(
                "{other} is not a lane expression"
            ))),
        }
    }

    fn lane(&mut self, e: usize, i: usize) -> Result<Lane, Error> {
        let fused = self.fused;
        let t = &fused.term;
        let (head, kids) = t.app(e)?;
        match head {
            ctor::LANE => Ok(self.values[&kids[0]].lane(i)),
            ctor::DOT => {
                let (_, m) = self.matrix(kids[0])?;
                let x = &self.values[&kids[1]];
                // One row is dequantized into an L1 scratch row and consumed
                // immediately (`Mat`, `QView`; `Deq` never survives
                // extraction because `QView` is cheaper).
                self.row.resize(m.cols(), 0.0);
                m.dequantize_row(i, &mut self.row)?;
                let mut sum = 0.0f32;
                for (w, x) in self.row.iter().zip(x.f32()?) {
                    sum += w * x;
                }
                lane_f(sum)
            }
            ctor::E_ACT => {
                let a = Activation::from_code(t.int(kids[0])?)?;
                act(a, self.lane(kids[1], i)?)
            }
            ctor::E_SCALE => {
                let c = self.scalar(kids[0])?;
                scale(c, self.lane(kids[1], i)?)
            }
            ctor::E_ADD => add(self.lane(kids[0], i)?, self.lane(kids[1], i)?),
            ctor::E_MUL => mul(self.lane(kids[0], i)?, self.lane(kids[1], i)?),
            other => Err(Error::Extraction(format!(
                "{other} is not a lane expression"
            ))),
        }
    }
}

fn param_index(t: &Extracted, id: usize) -> Result<usize, Error> {
    usize::try_from(t.int(id)?).map_err(|_| Error::Extraction("negative parameter".into()))
}

/// The fused RMSNorm-prologue matvec:
/// `out[r] = inv * sum_c W[r, c] * (w[c] * x[c])` with
/// `inv = 1 / sqrt(sum(x^2) / n + eps)` computed exactly as
/// `vesper_tensor::ops::rms_norm` does.
fn rms_matvec(
    m: &Matrix,
    x: &[f32],
    w: &[f32],
    eps: f32,
    row: &mut Vec<f32>,
) -> Result<Vec<f32>, Error> {
    if x.is_empty() || x.len() != w.len() || x.len() != m.cols() {
        return Err(Error::Shape("rms_matvec lengths"));
    }
    if !(eps.is_finite() && eps > 0.0) {
        return Err(Error::Parameter("rms_norm epsilon"));
    }
    let mut ss = 0.0f32;
    for v in x {
        ss += v * v;
    }
    ss /= x.len() as f32;
    ss += eps;
    let inv = 1.0 / ss.sqrt();
    let wx: Vec<f32> = w.iter().zip(x).map(|(w, x)| w * x).collect();
    row.resize(m.cols(), 0.0);
    let mut out = Vec::with_capacity(m.rows());
    for r in 0..m.rows() {
        m.dequantize_row(r, row)?;
        let mut sum = 0.0f32;
        for (a, b) in row.iter().zip(&wx) {
            sum += a * b;
        }
        out.push(inv * sum);
    }
    Ok(out)
}

/// Error bound used by the tests for `rmsnorm-prologue`: for output row `r`,
/// `|fused - unfused| <= 4 (n + 4) u * inv * sum_c |W[r,c]| |w[c]| |x[c]|`
/// with `u = 2^-24` (FP32 unit roundoff) and `n` the row length. Both sides
/// are within `(n + 3) u` relative of the exact real value of that sum
/// (standard recursive-summation bound, Higham §3.1), so their difference is
/// within twice that; the factor 4 leaves slack for the rounded `inv`.
pub fn rmsnorm_tolerance(abs_sum: f32, inv: f32, n: usize) -> f32 {
    4.0 * (n as f32 + 4.0) * UNIT_ROUNDOFF * inv * abs_sum
}
