//! Resonance stereo chain fusion (design §32.1 item 4).
//!
//! A [`DspGraph`] is a DAG of stereo stages over named sources: gain, pan
//! (constant-power law), a biquad section applied to both channels, and mix.
//! [`DspGraph::evaluate`] is the unfused reference: every stage is one pass
//! over a whole block that writes a new stereo buffer. [`DspGraph::fuse`]
//! saturates the graph with [`RULES`]; [`FusedDsp::evaluate`] runs the
//! extracted term, where a chain of unary stages above a source or mix is one
//! loop that carries each sample through every stage in registers.
//!
//! Exactness: `gain-stereo`, `pan-stereo`, `biquad-cascade`, `cascade-merge`
//! and the list rules keep each sample's FP32 operation sequence, so their
//! fused results are bit-identical. `stereo-compose` and `mix-sends`
//! reassociate products and sums of gains, and the two `gain-*-biquad` rules
//! scale a section's feed-forward coefficients instead of the signal; those
//! hold exactly over the reals (`lean/FusionRules.lean`) and within
//! [`gain_tolerance`] / [`filter_tolerance`] in FP32. Biquads start from zero
//! state on every evaluation, which the gain-folding rules require (a linear
//! time-invariant section commutes with a gain only from a scaled state).
use crate::engine::{self, Extracted, Node};
use crate::witness::{RuleSet, Summary, Witness};
use crate::{Error, MAX_ELEMENTS, MAX_NODES, NO_CHILD, next_owner, valid_name};
use std::collections::HashMap;
use std::fmt::Write as _;
use std::sync::OnceLock;
use vesper_resonance::pdc::{self, Input, NodeId, NodeSpec};

/// The DSP rule set. A stage that writes a stereo buffer costs 16; a fused
/// per-sample stage 4; list cells and gain expressions 1-2.
pub const RULES: &str = r#"
(sort S)
(sort G)
(sort C)
(sort Q)
(constructor Src (String) S)
(constructor Gain (i64 S) S :cost 16)
(constructor Pan (i64 S) S :cost 16)
(constructor Biquad (i64 S) S :cost 16)
(constructor Mix (S S) S :cost 16)
(constructor Stereo (G G S) S :cost 4)
(constructor Cascade (Q S) S :cost 4)
(constructor GP (i64) G)
(constructor PanL (i64) G)
(constructor PanR (i64) G)
(constructor GMul (G G) G)
(constructor GAdd (G G) G)
(constructor Coef (i64) C)
(constructor CScale (G C) C)
(constructor SNil () Q)
(constructor SCons (C Q) Q :cost 2)
(constructor QApp (Q Q) Q :cost 8)
; gain-stereo / pan-stereo: per-channel gain stages.
(rewrite (Gain g s) (Stereo (GP g) (GP g) s))
(rewrite (Pan p s) (Stereo (PanL p) (PanR p) s))
; stereo-compose: two gain stages are one.
(rewrite (Stereo a b (Stereo c d s)) (Stereo (GMul a c) (GMul b d) s))
; biquad-cascade / cascade-merge: sections run sample by sample in one loop.
(rewrite (Biquad c s) (Cascade (SCons (Coef c) (SNil)) s))
(rewrite (Cascade q2 (Cascade q1 s)) (Cascade (QApp q1 q2) s))
; cascade-append-nil / cascade-append-cons.
(rewrite (QApp (SNil) q) q)
(rewrite (QApp (SCons c r) q) (SCons c (QApp r q)))
; gain-into-biquad / gain-before-biquad: a uniform gain scales b0, b1, b2
; of the first section (zero initial state).
(rewrite (Stereo g g (Cascade (SCons c r) s)) (Cascade (SCons (CScale g c) r) s))
(rewrite (Cascade (SCons c r) (Stereo g g s)) (Cascade (SCons (CScale g c) r) s))
; mix-sends: two gain sends of one source mix into one gain stage.
(rewrite (Mix (Stereo a b s) (Stereo c d s)) (Stereo (GAdd a c) (GAdd b d) s))
"#;

/// Constructor names of [`RULES`], as extracted terms carry them.
mod ctor {
    pub(super) const SRC: &str = "Src";
    pub(super) const GAIN: &str = "Gain";
    pub(super) const PAN: &str = "Pan";
    pub(super) const BIQUAD: &str = "Biquad";
    pub(super) const MIX: &str = "Mix";
    pub(super) const STEREO: &str = "Stereo";
    pub(super) const CASCADE: &str = "Cascade";
    pub(super) const GP: &str = "GP";
    pub(super) const PAN_L: &str = "PanL";
    pub(super) const PAN_R: &str = "PanR";
    pub(super) const G_MUL: &str = "GMul";
    pub(super) const G_ADD: &str = "GAdd";
    pub(super) const COEF: &str = "Coef";
    pub(super) const C_SCALE: &str = "CScale";
    pub(super) const S_NIL: &str = "SNil";
    pub(super) const S_CONS: &str = "SCons";
}

/// Prefix of the binding that names graph node `i` (`s{i}`).
const NODE_PREFIX: &str = "s";

/// `fusion_dsp_biquad_check`'s answers (dsp.ves).
const BIQUAD_NON_FINITE: u64 = 1;
const BIQUAD_OK: u64 = 0;

/// `fusion_dsp_run_chain`'s answers and the stage encoding of its words
/// (dsp.ves): `(kind, a, b)` per stage; a `Gains` stage's `a` left then `b`
/// right multipliers, a `Cascade` stage's `a` sections of `b0 b1 b2 a1 a2`.
const CHAIN_OK: u64 = 0;
const CHAIN_NON_FINITE: u64 = 1;
const STAGE_GAINS: u64 = 0;
const STAGE_CASCADE: u64 = 1;

/// `fusion_dsp_plan` node tags, constructor codes, pass kinds and status codes (dsp.ves).
const PLAN_NODE_INT: u64 = 0;
const PLAN_NODE_STR: u64 = 1;
const PLAN_NODE_APP: u64 = 2;
const PLAN_HEAD_SRC: u64 = 0;
const PLAN_HEAD_GAIN: u64 = 1;
const PLAN_HEAD_PAN: u64 = 2;
const PLAN_HEAD_BIQUAD: u64 = 3;
const PLAN_HEAD_MIX: u64 = 4;
const PLAN_HEAD_STEREO: u64 = 5;
const PLAN_HEAD_CASCADE: u64 = 6;
const PLAN_HEAD_GP: u64 = 7;
const PLAN_HEAD_PAN_L: u64 = 8;
const PLAN_HEAD_PAN_R: u64 = 9;
const PLAN_HEAD_G_MUL: u64 = 10;
const PLAN_HEAD_G_ADD: u64 = 11;
const PLAN_HEAD_COEF: u64 = 12;
const PLAN_HEAD_C_SCALE: u64 = 13;
const PLAN_HEAD_S_NIL: u64 = 14;
const PLAN_HEAD_S_CONS: u64 = 15;
const PLAN_HEAD_OTHER: u64 = 16;
const PLAN_OK: u64 = 0;
const PLAN_ERR_UNSUPPORTED: u64 = 2;
const PLAN_PASS_SOURCE: u64 = 0;
const PLAN_PASS_MIX: u64 = 1;
const PLAN_PASS_CHAIN: u64 = 2;
const PLAN_SECTION_WORDS: usize = 5;
const PLAN_BITS_MASK: u64 = 0xFFFF_FFFF;
const PLAN_HIGH_SHIFT: u64 = 32;

/// Names of the rewrites of [`RULES`], in order (each has a lemma in
/// [`crate::RULE_LEMMAS`]).
pub const REWRITE_NAMES: &[&str] = &[
    "gain-stereo",
    "pan-stereo",
    "stereo-compose",
    "biquad-cascade",
    "cascade-merge",
    "cascade-append-nil",
    "cascade-append-cons",
    "gain-into-biquad",
    "gain-before-biquad",
    "mix-sends",
];

/// [`RULES`] parsed for the witness checker.
pub fn rule_set() -> Result<&'static RuleSet, Error> {
    static SET: OnceLock<Result<RuleSet, Error>> = OnceLock::new();
    SET.get_or_init(|| RuleSet::parse(RULES, REWRITE_NAMES))
        .as_ref()
        .map_err(Clone::clone)
}

/// Normalized biquad coefficients (`a0 = 1`), transposed direct form II:
/// `y = b0 x + s1; s1 = b1 x - a1 y + s2; s2 = b2 x - a2 y`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Biquad {
    /// Feed-forward coefficients.
    pub b: [f32; 3],
    /// Feedback coefficients `a1`, `a2`.
    pub a: [f32; 2],
}

impl Biquad {
    /// Validates finiteness and the stability triangle
    /// `|a2| < 1`, `|a1| < 1 + a2` (both poles strictly inside the unit circle).
    pub fn new(b: [f32; 3], a: [f32; 2]) -> Result<Self, Error> {
        match crate::binding::fusion_dsp_biquad_check(
            b[0].to_bits(),
            b[1].to_bits(),
            b[2].to_bits(),
            a[0].to_bits(),
            a[1].to_bits(),
        ) {
            BIQUAD_OK => Ok(Self { b, a }),
            BIQUAD_NON_FINITE => Err(Error::NonFinite),
            _ => Err(Error::Parameter("biquad poles outside the unit circle")),
        }
    }
}

/// A stereo block.
#[derive(Clone, Debug, PartialEq)]
pub struct Stereo {
    /// Left channel.
    pub left: Vec<f32>,
    /// Right channel.
    pub right: Vec<f32>,
}

/// Named stereo sources.
#[derive(Clone, Debug, Default)]
pub struct DspEnv {
    sources: HashMap<String, Stereo>,
}

impl DspEnv {
    /// An empty environment.
    pub fn new() -> Self {
        Self::default()
    }
    /// Binds a source block.
    pub fn source(&mut self, name: &str, block: Stereo) -> &mut Self {
        self.sources.insert(name.to_owned(), block);
        self
    }
}

/// A node handle of one [`DspGraph`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Signal {
    owner: u64,
    index: u32,
}

#[derive(Clone, Debug, PartialEq)]
enum Op {
    Source(String),
    Gain(usize, usize),
    Pan(usize, usize),
    Biquad(usize, usize),
    Mix(usize, usize),
}

#[derive(Clone, Debug, Default, PartialEq)]
struct Params {
    gains: Vec<f32>,
    pans: Vec<f32>,
    sections: Vec<Biquad>,
}

/// Constant-power pan law: position `p` in `[-1, 1]` gives
/// `(cos t, sin t)` with `t = (p + 1) pi / 4`.
pub fn pan_gains(p: f32) -> (f32, f32) {
    let packed = crate::binding::fusion_dsp_pan_gains(p.to_bits());
    (
        f32::from_bits((packed & PLAN_BITS_MASK) as u32),
        f32::from_bits((packed >> PLAN_HIGH_SHIFT) as u32),
    )
}

/// A stereo DSP graph.
#[derive(Debug)]
pub struct DspGraph {
    owner: u64,
    nodes: Vec<Op>,
    params: Params,
}

/// A clone is a new graph: it gets a fresh owner tag, so handles of the
/// original are `InvalidNode` on the copy once the two can diverge.
impl Clone for DspGraph {
    fn clone(&self) -> Self {
        Self {
            owner: next_owner(),
            nodes: self.nodes.clone(),
            params: self.params.clone(),
        }
    }
}

impl Default for DspGraph {
    fn default() -> Self {
        Self::new()
    }
}

impl DspGraph {
    /// An empty graph.
    pub fn new() -> Self {
        Self {
            owner: next_owner(),
            nodes: Vec::new(),
            params: Params::default(),
        }
    }

    fn index(&self, s: Signal) -> Result<usize, Error> {
        if !crate::binding::fusion_check_handle(
            s.owner,
            self.owner,
            u64::from(s.index),
            self.nodes.len() as u64,
        ) {
            return Err(Error::InvalidNode);
        }
        Ok(s.index as usize)
    }

    fn push(&mut self, op: Op) -> Result<Signal, Error> {
        if !crate::binding::fusion_has_capacity(self.nodes.len() as u64, MAX_NODES as u64) {
            return Err(Error::Limit("graph nodes"));
        }
        self.nodes.push(op);
        Ok(Signal {
            owner: self.owner,
            index: (self.nodes.len() - 1) as u32,
        })
    }

    fn param<T>(list: &mut Vec<T>, v: T) -> Result<usize, Error> {
        if !crate::binding::fusion_has_capacity(list.len() as u64, MAX_NODES as u64) {
            return Err(Error::Limit("graph parameters"));
        }
        list.push(v);
        Ok(list.len() - 1)
    }

    /// A named source.
    pub fn source(&mut self, name: &str) -> Result<Signal, Error> {
        valid_name(name)?;
        if self
            .nodes
            .iter()
            .any(|n| matches!(n, Op::Source(s) if s == name))
        {
            return Err(Error::InvalidName(name.to_owned()));
        }
        self.push(Op::Source(name.to_owned()))
    }

    /// Both channels times `g`.
    pub fn gain(&mut self, g: f32, s: Signal) -> Result<Signal, Error> {
        let s = self.index(s)?;
        if !g.is_finite() {
            return Err(Error::NonFinite);
        }
        let p = Self::param(&mut self.params.gains, g)?;
        self.push(Op::Gain(p, s))
    }

    /// Left times `pan_gains(p).0`, right times `pan_gains(p).1`.
    pub fn pan(&mut self, position: f32, s: Signal) -> Result<Signal, Error> {
        let s = self.index(s)?;
        if !(-1.0..=1.0).contains(&position) {
            return Err(Error::Parameter("pan position outside [-1, 1]"));
        }
        let p = Self::param(&mut self.params.pans, position)?;
        self.push(Op::Pan(p, s))
    }

    /// One biquad section on each channel (zero initial state).
    pub fn biquad(&mut self, c: Biquad, s: Signal) -> Result<Signal, Error> {
        let s = self.index(s)?;
        Biquad::new(c.b, c.a)?;
        let p = Self::param(&mut self.params.sections, c)?;
        self.push(Op::Biquad(p, s))
    }

    /// Channel-wise `a + b`.
    pub fn mix(&mut self, a: Signal, b: Signal) -> Result<Signal, Error> {
        let (a, b) = (self.index(a)?, self.index(b)?);
        self.push(Op::Mix(a, b))
    }

    fn reachable(&self, root: usize) -> Vec<bool> {
        let n = self.nodes.len();
        let mut c0 = Vec::with_capacity(n);
        let mut c1 = Vec::with_capacity(n);
        for op in &self.nodes {
            let (a, b) = match *op {
                Op::Source(_) => (NO_CHILD, NO_CHILD),
                Op::Gain(_, s) | Op::Pan(_, s) | Op::Biquad(_, s) => (s as u64, NO_CHILD),
                Op::Mix(a, b) => (a as u64, b as u64),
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
        for (i, n) in self.nodes.iter().enumerate() {
            if !live[i] {
                continue;
            }
            let body = match n {
                Op::Source(name) => format!("({} \"{name}\")", ctor::SRC),
                Op::Gain(p, s) => format!("({} {p} {NODE_PREFIX}{s})", ctor::GAIN),
                Op::Pan(p, s) => format!("({} {p} {NODE_PREFIX}{s})", ctor::PAN),
                Op::Biquad(p, s) => format!("({} {p} {NODE_PREFIX}{s})", ctor::BIQUAD),
                Op::Mix(a, b) => format!("({} {NODE_PREFIX}{a} {NODE_PREFIX}{b})", ctor::MIX),
            };
            let _ = writeln!(out, "(let {NODE_PREFIX}{i} {body})");
        }
        out
    }

    /// Saturates the graph rooted at `root` with [`RULES`] and extracts the
    /// cheapest equivalent term.
    pub fn fuse(&self, root: Signal) -> Result<FusedDsp, Error> {
        let r = self.index(root)?;
        let bindings = self.bindings(r);
        let fusion = engine::fuse(RULES, rule_set()?, &bindings, &format!("{NODE_PREFIX}{r}"))?;
        let live: Vec<u8> = self.reachable(r).into_iter().map(u8::from).collect();
        let is_source: Vec<u8> = self
            .nodes
            .iter()
            .map(|n| u8::from(matches!(n, Op::Source(_))))
            .collect();
        let fused = FusedDsp {
            params: self.params.clone(),
            unfused_cost: fusion.before.cost,
            unfused_passes: crate::binding::fusion_count_live_non_inputs(&live, &is_source)
                as usize,
            term: fusion.term,
            source: fusion.source,
            witness: fusion.witness,
            summary: fusion.summary,
        };
        fused.plan()?;
        Ok(fused)
    }

    /// Unfused reference evaluation of `root`.
    pub fn evaluate(&self, root: Signal, env: &DspEnv) -> Result<Stereo, Error> {
        let r = self.index(root)?;
        let live = self.reachable(r);
        let mut values: Vec<Option<Stereo>> = vec![None; self.nodes.len()];
        for (i, n) in self.nodes.iter().enumerate() {
            if !live[i] {
                continue;
            }
            let get = |j: usize| values[j].as_ref().expect("operands precede nodes");
            let v = match n {
                Op::Source(name) => source(env, name)?,
                Op::Gain(p, s) => {
                    let g = self.params.gains[*p];
                    map(get(*s), |l, r| (g * l, g * r))?
                }
                Op::Pan(p, s) => {
                    let (gl, gr) = pan_gains(self.params.pans[*p]);
                    map(get(*s), |l, r| (gl * l, gr * r))?
                }
                Op::Biquad(p, s) => {
                    let c = self.params.sections[*p];
                    run_chain(get(*s), &[Stage::Cascade(vec![c])])?
                }
                Op::Mix(a, b) => {
                    let (a, b) = (get(*a), get(*b));
                    if a.left.len() != b.left.len() {
                        return Err(Error::Shape("mix block lengths"));
                    }
                    let left = a.left.iter().zip(&b.left).map(|(x, y)| x + y).collect();
                    let right = a.right.iter().zip(&b.right).map(|(x, y)| x + y).collect();
                    finite(Stereo { left, right })?
                }
            };
            values[i] = Some(v);
        }
        Ok(values[r].take().expect("root evaluated"))
    }

    /// Delay-compensated Resonance schedule of the unfused graph: one PDC node
    /// (and buffer) per reachable stage.
    pub fn schedule(&self, root: Signal) -> Result<pdc::Schedule, Error> {
        let r = self.index(root)?;
        let live = self.reachable(r);
        let specs = self
            .nodes
            .iter()
            .enumerate()
            .filter(|(i, _)| live[*i])
            .map(|(i, n)| NodeSpec {
                id: NodeId(i as u32),
                latency: 0,
                inputs: match *n {
                    Op::Source(_) => vec![],
                    Op::Gain(_, s) | Op::Pan(_, s) | Op::Biquad(_, s) => {
                        vec![Input::Forward(NodeId(s as u32))]
                    }
                    Op::Mix(a, b) => vec![
                        Input::Forward(NodeId(a as u32)),
                        Input::Forward(NodeId(b as u32)),
                    ],
                },
            })
            .collect::<Vec<_>>();
        pdc::compile_schedule(&specs).map_err(Error::Schedule)
    }
}

fn source(env: &DspEnv, name: &str) -> Result<Stereo, Error> {
    let s = env
        .sources
        .get(name)
        .ok_or_else(|| Error::Missing(name.to_owned()))?;
    if s.left.len() != s.right.len() || s.left.is_empty() || s.left.len() > MAX_ELEMENTS {
        return Err(Error::Shape("source channel lengths"));
    }
    finite(s.clone())
}

fn finite(s: Stereo) -> Result<Stereo, Error> {
    if s.left.iter().chain(&s.right).any(|v| !v.is_finite()) {
        return Err(Error::NonFinite);
    }
    Ok(s)
}

fn map(s: &Stereo, mut f: impl FnMut(f32, f32) -> (f32, f32)) -> Result<Stereo, Error> {
    let (left, right) = s.left.iter().zip(&s.right).map(|(l, r)| f(*l, *r)).unzip();
    finite(Stereo { left, right })
}

/// One per-sample stage of a fused loop.
#[derive(Clone, Debug, PartialEq)]
enum Stage {
    /// Left and right multipliers, each list applied in order.
    Gains(Vec<f32>, Vec<f32>),
    Cascade(Vec<Biquad>),
}

/// How the fused term computes one materialized buffer.
#[derive(Clone, Debug, PartialEq)]
enum Pass {
    Source(String),
    Mix(usize, usize),
    /// Stages applied innermost first to the buffer of node `base`.
    Chain {
        base: usize,
        stages: Vec<Stage>,
    },
}

/// Fusion statistics.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Report {
    /// egglog cost of the input graph.
    pub cost_before: u64,
    /// egglog cost of the extracted term.
    pub cost_after: u64,
    /// Buffer-writing passes of the unfused graph (sources excluded).
    pub passes_before: usize,
    /// Buffer-writing passes of the fused term (sources excluded).
    pub passes_after: usize,
}

/// The extracted fused term of a [`DspGraph`].
#[derive(Clone, Debug)]
pub struct FusedDsp {
    params: Params,
    unfused_cost: u64,
    unfused_passes: usize,
    term: Extracted,
    source: (Vec<Node>, usize),
    witness: Witness,
    summary: Summary,
}

impl FusedDsp {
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
    pub fn report(&self) -> Result<Report, Error> {
        let plan = self.plan()?;
        let live = vec![u8::from(true); plan.len()];
        let is_source: Vec<u8> = plan
            .values()
            .map(|p| u8::from(matches!(p, Pass::Source(_))))
            .collect();
        Ok(Report {
            cost_before: self.unfused_cost,
            cost_after: self.term.cost,
            passes_before: self.unfused_passes,
            passes_after: crate::binding::fusion_count_live_non_inputs(&live, &is_source) as usize,
        })
    }

    /// Splits the term into materialized passes keyed by arena node.
    fn plan(&self) -> Result<std::collections::BTreeMap<usize, Pass>, Error> {
        fn head_code(head: &str) -> u64 {
            match head {
                ctor::SRC => PLAN_HEAD_SRC,
                ctor::GAIN => PLAN_HEAD_GAIN,
                ctor::PAN => PLAN_HEAD_PAN,
                ctor::BIQUAD => PLAN_HEAD_BIQUAD,
                ctor::MIX => PLAN_HEAD_MIX,
                ctor::STEREO => PLAN_HEAD_STEREO,
                ctor::CASCADE => PLAN_HEAD_CASCADE,
                ctor::GP => PLAN_HEAD_GP,
                ctor::PAN_L => PLAN_HEAD_PAN_L,
                ctor::PAN_R => PLAN_HEAD_PAN_R,
                ctor::G_MUL => PLAN_HEAD_G_MUL,
                ctor::G_ADD => PLAN_HEAD_G_ADD,
                ctor::COEF => PLAN_HEAD_COEF,
                ctor::C_SCALE => PLAN_HEAD_C_SCALE,
                ctor::S_NIL => PLAN_HEAD_S_NIL,
                ctor::S_CONS => PLAN_HEAD_S_CONS,
                _ => PLAN_HEAD_OTHER,
            }
        }
        let mut node_words = Vec::with_capacity(self.term.nodes.len() * 4);
        let mut kids_words = Vec::new();
        for node in &self.term.nodes {
            match node {
                Node::Int(v) => node_words.extend([PLAN_NODE_INT, *v as u64, 0, 0]),
                Node::Str(_) => node_words.extend([PLAN_NODE_STR, 0, 0, 0]),
                Node::App(head, kids) => {
                    let start = kids_words.len() as u64;
                    kids_words.extend(kids.iter().map(|&k| k as u64));
                    node_words.extend([PLAN_NODE_APP, head_code(head), start, kids.len() as u64]);
                }
            }
        }
        let gains: Vec<u32> = self.params.gains.iter().map(|v| v.to_bits()).collect();
        let pans: Vec<u32> = self.params.pans.iter().map(|v| v.to_bits()).collect();
        let mut sections = Vec::with_capacity(self.params.sections.len() * PLAN_SECTION_WORDS);
        for s in &self.params.sections {
            sections.extend(s.b.iter().chain(&s.a).map(|v| v.to_bits()));
        }
        let words = crate::binding::fusion_dsp_plan(
            &node_words,
            &kids_words,
            self.term.root as u64,
            &gains,
            &pans,
            &sections,
        );
        if words.first().copied() != Some(PLAN_OK) {
            let status = words.first().copied().unwrap_or(0);
            if status == PLAN_ERR_UNSUPPORTED {
                return Err(Error::Unsupported(
                    "merged send gains outside the FP32 range",
                ));
            }
            let at = words.get(1).copied().unwrap_or(0) as usize;
            return Err(Error::Extraction(format!("invalid node {at} in DSP plan")));
        }
        let mut pos = 1;
        let next = |pos: &mut usize| -> u64 {
            let v = words[*pos];
            *pos += 1;
            v
        };
        let pass_count = next(&mut pos) as usize;
        let mut plan = std::collections::BTreeMap::new();
        for _ in 0..pass_count {
            let id = next(&mut pos) as usize;
            let pass = match next(&mut pos) {
                PLAN_PASS_SOURCE => {
                    let s_id = next(&mut pos) as usize;
                    Pass::Source(self.term.str(s_id)?.to_owned())
                }
                PLAN_PASS_MIX => {
                    let a = next(&mut pos) as usize;
                    let b = next(&mut pos) as usize;
                    Pass::Mix(a, b)
                }
                PLAN_PASS_CHAIN => {
                    let base = next(&mut pos) as usize;
                    let n_stages = next(&mut pos) as usize;
                    let mut stages = Vec::with_capacity(n_stages);
                    for _ in 0..n_stages {
                        let kind = next(&mut pos);
                        let a = next(&mut pos) as usize;
                        let b = next(&mut pos) as usize;
                        if kind == STAGE_GAINS {
                            let gl = (0..a)
                                .map(|_| f32::from_bits(next(&mut pos) as u32))
                                .collect();
                            let gr = (0..b)
                                .map(|_| f32::from_bits(next(&mut pos) as u32))
                                .collect();
                            stages.push(Stage::Gains(gl, gr));
                        } else {
                            let mut cs = Vec::with_capacity(a);
                            for _ in 0..a {
                                let f = |p: &mut usize| f32::from_bits(next(p) as u32);
                                cs.push(Biquad {
                                    b: [f(&mut pos), f(&mut pos), f(&mut pos)],
                                    a: [f(&mut pos), f(&mut pos)],
                                });
                            }
                            stages.push(Stage::Cascade(cs));
                        }
                    }
                    Pass::Chain { base, stages }
                }
                other => return Err(Error::Extraction(format!("invalid pass kind {other}"))),
            };
            plan.insert(id, pass);
        }
        Ok(plan)
    }

    /// Evaluates the fused term.
    pub fn evaluate(&self, env: &DspEnv) -> Result<Stereo, Error> {
        let plan = self.plan()?;
        let mut done: HashMap<usize, Stereo> = HashMap::new();
        let mut stack = vec![(self.term.root, false)];
        while let Some((id, ready)) = stack.pop() {
            if done.contains_key(&id) {
                continue;
            }
            let pass = &plan[&id];
            let deps: Vec<usize> = match pass {
                Pass::Source(_) => vec![],
                Pass::Mix(a, b) => vec![*a, *b],
                Pass::Chain { base, .. } => vec![*base],
            };
            if !ready {
                stack.push((id, true));
                stack.extend(
                    deps.iter()
                        .filter(|d| !done.contains_key(d))
                        .map(|d| (*d, false)),
                );
                continue;
            }
            let out = match pass {
                Pass::Source(name) => source(env, name)?,
                Pass::Mix(a, b) => {
                    let (a, b) = (&done[a], &done[b]);
                    if a.left.len() != b.left.len() {
                        return Err(Error::Shape("mix block lengths"));
                    }
                    let left = a.left.iter().zip(&b.left).map(|(x, y)| x + y).collect();
                    let right = a.right.iter().zip(&b.right).map(|(x, y)| x + y).collect();
                    finite(Stereo { left, right })?
                }
                Pass::Chain { base, stages } => run_chain(&done[base], stages)?,
            };
            done.insert(id, out);
        }
        Ok(done.remove(&self.term.root).expect("root evaluated"))
    }

    /// Delay-compensated Resonance schedule of the fused term: one PDC node
    /// (and buffer) per materialized pass.
    pub fn schedule(&self) -> Result<pdc::Schedule, Error> {
        let plan = self.plan()?;
        let specs = plan
            .iter()
            .map(|(id, pass)| NodeSpec {
                id: NodeId(*id as u32),
                latency: 0,
                inputs: match pass {
                    Pass::Source(_) => vec![],
                    Pass::Mix(a, b) => vec![
                        Input::Forward(NodeId(*a as u32)),
                        Input::Forward(NodeId(*b as u32)),
                    ],
                    Pass::Chain { base, .. } => vec![Input::Forward(NodeId(*base as u32))],
                },
            })
            .collect::<Vec<_>>();
        pdc::compile_schedule(&specs).map_err(Error::Schedule)
    }
}

/// One loop over the block; each sample passes through every stage before
/// the next sample is read.
fn run_chain(input: &Stereo, stages: &[Stage]) -> Result<Stereo, Error> {
    let mut words: Vec<u64> = Vec::new();
    let mut params: Vec<u32> = Vec::new();
    for stage in stages {
        match stage {
            Stage::Gains(gl, gr) => {
                words.extend([STAGE_GAINS, gl.len() as u64, gr.len() as u64]);
                params.extend(gl.iter().chain(gr).map(|g| g.to_bits()));
            }
            Stage::Cascade(cs) => {
                words.extend([STAGE_CASCADE, cs.len() as u64, 0]);
                for c in cs {
                    params.extend(c.b.iter().chain(&c.a).map(|v| v.to_bits()));
                }
            }
        }
    }
    let bits = |s: &[f32]| s.iter().map(|v| v.to_bits()).collect::<Vec<u32>>();
    let (left_in, right_in) = (bits(&input.left), bits(&input.right));
    let n = input.left.len();
    let (mut left_out, mut right_out) = (vec![0u32; n], vec![0u32; n]);
    let status = crate::binding::fusion_dsp_run_chain(
        &left_in,
        &right_in,
        &words,
        &params,
        &mut left_out,
        &mut right_out,
    );
    match status {
        CHAIN_OK => {}
        CHAIN_NON_FINITE => return Err(Error::NonFinite),
        other => panic!("fusion_dsp_run_chain: malformed chain ({other})"),
    }
    let floats = |s: Vec<u32>| s.into_iter().map(f32::from_bits).collect::<Vec<f32>>();
    Ok(Stereo {
        left: floats(left_out),
        right: floats(right_out),
    })
}

/// Tolerance for chains of gain, pan and mix stages only: with `k` rounded
/// products/sums on the longest path, `|fused - unfused| <= 2 k u M` where
/// `M` bounds the magnitudes of the partial products (`u = 2^-24`). The
/// tests pass `M` as the sum of absolute contributions to the sample.
pub fn gain_tolerance(k: usize, magnitude: f32) -> f32 {
    f32::from_bits(crate::binding::fusion_dsp_gain_tolerance(
        k as u64,
        magnitude.to_bits(),
    ))
}

/// Engineering tolerance for chains containing biquads whose gains were
/// folded into coefficients: `1e-4 * max(1, peak)`, where `peak` is the
/// largest unfused output magnitude. Rounding differences enter the
/// recursive state and are amplified by the filter's noise gain, so this is
/// stated for stable sections with pole radius at most 0.99 and blocks of at
/// most 4096 samples, the regime the tests exercise, not derived in general.
pub fn filter_tolerance(peak: f32) -> f32 {
    f32::from_bits(crate::binding::fusion_dsp_filter_tolerance(peak.to_bits()))
}

/// The Rust evaluator `run_chain` replaced, as the differential reference
/// and the ABBA baseline of `fusion_dsp_run_chain`.
#[cfg(test)]
mod port_differential {
    use super::*;
    use std::hint::black_box;
    use std::time::Instant;

    #[derive(Clone, Copy, Debug, Default)]
    struct RefSection {
        s1: f32,
        s2: f32,
    }

    impl RefSection {
        fn tick(&mut self, c: &Biquad, x: f32) -> f32 {
            let y = c.b[0] * x + self.s1;
            self.s1 = c.b[1] * x - c.a[0] * y + self.s2;
            self.s2 = c.b[2] * x - c.a[1] * y;
            y
        }
    }

    fn reference_run_chain(input: &Stereo, stages: &[Stage]) -> Result<Stereo, Error> {
        let mut state: Vec<Vec<(RefSection, RefSection)>> = stages
            .iter()
            .map(|s| match s {
                Stage::Cascade(cs) => {
                    vec![(RefSection::default(), RefSection::default()); cs.len()]
                }
                Stage::Gains(..) => Vec::new(),
            })
            .collect();
        let n = input.left.len();
        let (mut left, mut right) = (Vec::with_capacity(n), Vec::with_capacity(n));
        for t in 0..n {
            let (mut l, mut r) = (input.left[t], input.right[t]);
            for (stage, state) in stages.iter().zip(&mut state) {
                match stage {
                    Stage::Gains(gl, gr) => {
                        for g in gl {
                            l *= g;
                        }
                        for g in gr {
                            r *= g;
                        }
                    }
                    Stage::Cascade(cs) => {
                        for (c, (sl, sr)) in cs.iter().zip(state.iter_mut()) {
                            l = sl.tick(c, l);
                            r = sr.tick(c, r);
                        }
                    }
                }
                if !(l.is_finite() && r.is_finite()) {
                    return Err(Error::NonFinite);
                }
            }
            left.push(l);
            right.push(r);
        }
        Ok(Stereo { left, right })
    }

    fn in_range(p: f32, factors: &[f32]) -> bool {
        let bits: Vec<u32> = factors.iter().map(|f| f.to_bits()).collect();
        crate::binding::fusion_dsp_in_range(p.to_bits(), &bits)
    }

    fn reference_in_range(p: f32, factors: &[f32]) -> bool {
        p.is_finite() && (p.is_normal() || (p == 0.0 && factors.contains(&0.0)))
    }

    fn reference_biquad(b: [f32; 3], a: [f32; 2]) -> Result<(), Error> {
        if b.iter().chain(&a).any(|v| !v.is_finite()) {
            return Err(Error::NonFinite);
        }
        if !(a[1].abs() < 1.0 && a[0].abs() < 1.0 + a[1]) {
            return Err(Error::Parameter("biquad poles outside the unit circle"));
        }
        Ok(())
    }

    /// A deterministic generator (xorshift64*), so a failing case replays.
    struct Rng(u64);
    const RNG_MUL: u64 = 0x2545_F491_4F6C_DD1D;
    const RNG_SEED: u64 = 0x9E37_79B9_7F4A_7C15;
    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 >> 12;
            self.0 ^= self.0 << 25;
            self.0 ^= self.0 >> 27;
            self.0.wrapping_mul(RNG_MUL)
        }
        fn below(&mut self, n: u64) -> u64 {
            self.next() % n
        }
        /// An f32 from the interesting classes: ordinary, tiny, huge,
        /// zero, subnormal, infinite and NaN values.
        fn float(&mut self) -> f32 {
            match self.below(FLOAT_CLASSES) {
                0 => 0.0,
                1 => -0.0,
                2 => f32::from_bits(self.next() as u32 & SUBNORMAL_MASK),
                3 => f32::MAX / (1 + self.below(4)) as f32,
                4 => f32::INFINITY,
                5 => f32::NAN,
                6 => f32::MIN_POSITIVE * (1 + self.below(8)) as f32,
                _ => (self.next() as i32 as f32) / (i32::MAX as f32),
            }
        }
    }
    const FLOAT_CLASSES: u64 = 12;
    const SUBNORMAL_MASK: u32 = 0x807F_FFFF;
    const MAX_BLOCK: u64 = 40;
    const MAX_STAGES: u64 = 5;
    const MAX_FACTORS: u64 = 3;
    const MAX_SECTIONS: u64 = 3;
    const CASES: usize = 20_000;

    fn random_stages(rng: &mut Rng) -> Vec<Stage> {
        (0..=rng.below(MAX_STAGES))
            .map(|_| {
                if rng.below(2) == 0 {
                    let gl = (0..rng.below(MAX_FACTORS + 1))
                        .map(|_| rng.float())
                        .collect();
                    let gr = (0..rng.below(MAX_FACTORS + 1))
                        .map(|_| rng.float())
                        .collect();
                    Stage::Gains(gl, gr)
                } else {
                    let sections = (0..rng.below(MAX_SECTIONS + 1))
                        .map(|_| {
                            // Stable-ish coefficients, with the occasional wild one.
                            let wild = rng.below(8) == 0;
                            let a2 = if wild {
                                rng.float()
                            } else {
                                rng.float().clamp(-0.9, 0.9)
                            };
                            let a1 = if wild {
                                rng.float()
                            } else {
                                rng.float().clamp(-0.9, 0.9) * (1.0 + a2).abs()
                            };
                            Biquad {
                                b: [rng.float(), rng.float(), rng.float()],
                                a: [a1, a2],
                            }
                        })
                        .collect();
                    Stage::Cascade(sections)
                }
            })
            .collect()
    }

    fn same_bits(a: &Stereo, b: &Stereo) -> bool {
        let bits = |v: &[f32]| v.iter().map(|x| x.to_bits()).collect::<Vec<_>>();
        bits(&a.left) == bits(&b.left) && bits(&a.right) == bits(&b.right)
    }

    #[test]
    fn run_chain_matches_the_rust_evaluator_bit_for_bit() {
        let mut rng = Rng(RNG_SEED);
        let mut errors = 0usize;
        for case in 0..CASES {
            let n = rng.below(MAX_BLOCK + 1) as usize;
            let input = Stereo {
                left: (0..n).map(|_| rng.float()).collect(),
                right: (0..n).map(|_| rng.float()).collect(),
            };
            let stages = random_stages(&mut rng);
            let want = reference_run_chain(&input, &stages);
            let got = run_chain(&input, &stages);
            match (&want, &got) {
                (Ok(w), Ok(g)) => assert!(same_bits(w, g), "case {case}: {stages:?}"),
                (Err(w), Err(g)) => {
                    errors += 1;
                    assert_eq!(w, g, "case {case}");
                }
                _ => panic!("case {case}: rust {want:?}, vesper {got:?}, {stages:?}"),
            }
        }
        assert!(errors > 0 && errors < CASES, "{errors} errors of {CASES}");
        println!("flip-gate differential differences=0 cases={CASES}");
    }

    #[test]
    fn biquad_and_in_range_match_the_rust_checks() {
        let mut rng = Rng(RNG_SEED ^ 1);
        for case in 0..CASES {
            let b = [rng.float(), rng.float(), rng.float()];
            let a = [rng.float(), rng.float()];
            let want = reference_biquad(b, a);
            let got = Biquad::new(b, a).map(|_| ());
            assert_eq!(want, got, "case {case}: {b:?} {a:?}");
            let factors: Vec<f32> = (0..rng.below(MAX_FACTORS + 1))
                .map(|_| rng.float())
                .collect();
            let p = if factors.is_empty() || rng.below(2) == 0 {
                rng.float()
            } else {
                factors.iter().product()
            };
            assert_eq!(
                reference_in_range(p, &factors),
                in_range(p, &factors),
                "case {case}: {p:?} {factors:?}"
            );
        }
    }

    const ABBA_WARMUP_EPOCHS: usize = 2;
    const ABBA_EPOCHS: usize = 30;
    const ABBA_OPS: usize = 8;
    const ABBA_BLOCK: usize = 4096;
    const ABBA_SECTIONS: usize = 4;

    #[test]
    #[ignore = "benchmark; run in release with --ignored --nocapture"]
    fn abba_run_chain() {
        let mut rng = Rng(RNG_SEED ^ 2);
        let wave = |rng: &mut Rng| -> Vec<f32> {
            (0..ABBA_BLOCK)
                .map(|_| (rng.next() as i32 as f32) / (i32::MAX as f32))
                .collect()
        };
        let input = Stereo {
            left: wave(&mut rng),
            right: wave(&mut rng),
        };
        let section = Biquad {
            b: [0.2, 0.4, 0.2],
            a: [-0.3, 0.1],
        };
        let stages = vec![
            Stage::Gains(vec![0.5], vec![0.25]),
            Stage::Cascade(vec![section; ABBA_SECTIONS]),
            Stage::Gains(vec![0.9], vec![0.9]),
        ];
        let rust = || {
            for _ in 0..ABBA_OPS {
                black_box(reference_run_chain(black_box(&input), black_box(&stages)).unwrap());
            }
        };
        let vesper = || {
            for _ in 0..ABBA_OPS {
                black_box(run_chain(black_box(&input), black_box(&stages)).unwrap());
            }
        };
        for _ in 0..ABBA_WARMUP_EPOCHS {
            rust();
            vesper();
            vesper();
            rust();
        }
        let mut pairs = Vec::with_capacity(ABBA_EPOCHS);
        for _ in 0..ABBA_EPOCHS {
            let t0 = Instant::now();
            rust();
            let a1 = t0.elapsed().as_nanos().max(1);
            let t1 = Instant::now();
            vesper();
            let b1 = t1.elapsed().as_nanos().max(1);
            let t2 = Instant::now();
            vesper();
            let b2 = t2.elapsed().as_nanos().max(1);
            let t3 = Instant::now();
            rust();
            let a2 = t3.elapsed().as_nanos().max(1);
            pairs.push(format!("{}:{}", a1 + a2, b1 + b2));
        }
        println!("flip-gate pairs dsp_run_chain {}", pairs.join(" "));
    }

    const REF_FILTER_TOLERANCE: f32 = 1e-4;

    fn reference_pan_gains(p: f32) -> (f32, f32) {
        let t = (p + 1.0) * std::f32::consts::FRAC_PI_4;
        (t.cos(), t.sin())
    }

    fn reference_gain_tolerance(k: usize, magnitude: f32) -> f32 {
        2.0 * k as f32 * crate::UNIT_ROUNDOFF * magnitude
    }

    fn reference_filter_tolerance(peak: f32) -> f32 {
        REF_FILTER_TOLERANCE * peak.max(1.0)
    }

    fn reference_scaled(b: Biquad, g: f32) -> Biquad {
        Biquad {
            b: [b.b[0] * g, b.b[1] * g, b.b[2] * g],
            a: b.a,
        }
    }

    fn reference_gain(fused: &FusedDsp, g: usize) -> Result<Vec<f32>, Error> {
        let t = &fused.term;
        let (head, kids) = t.app(g)?;
        let idx = |k: usize| -> Result<usize, Error> {
            usize::try_from(t.int(k)?).map_err(|_| Error::Extraction("negative parameter".into()))
        };
        let missing = || Error::Extraction(format!("unknown {head} parameter"));
        Ok(match head {
            ctor::GP => vec![*fused.params.gains.get(idx(kids[0])?).ok_or_else(missing)?],
            ctor::PAN_L => vec![
                reference_pan_gains(*fused.params.pans.get(idx(kids[0])?).ok_or_else(missing)?).0,
            ],
            ctor::PAN_R => vec![
                reference_pan_gains(*fused.params.pans.get(idx(kids[0])?).ok_or_else(missing)?).1,
            ],
            ctor::G_MUL => {
                let (outer, inner) = (
                    reference_gain(fused, kids[0])?,
                    reference_gain(fused, kids[1])?,
                );
                match (outer.as_slice(), inner.as_slice()) {
                    ([a], [c]) if reference_in_range(a * c, &[*a, *c]) => vec![a * c],
                    _ => inner.into_iter().chain(outer).collect(),
                }
            }
            ctor::G_ADD => match (
                reference_gain(fused, kids[0])?.as_slice(),
                reference_gain(fused, kids[1])?.as_slice(),
            ) {
                ([a], [c]) if (a + c).is_finite() => vec![a + c],
                _ => {
                    return Err(Error::Unsupported(
                        "merged send gains outside the FP32 range",
                    ));
                }
            },
            other => return Err(Error::Extraction(format!("{other} is not a gain"))),
        })
    }

    fn reference_coef(fused: &FusedDsp, c: usize) -> Result<(Biquad, Vec<f32>), Error> {
        let t = &fused.term;
        let (head, kids) = t.app(c)?;
        match head {
            ctor::COEF => {
                let i = usize::try_from(t.int(kids[0])?)
                    .map_err(|_| Error::Extraction("negative section".into()))?;
                let b = fused
                    .params
                    .sections
                    .get(i)
                    .copied()
                    .ok_or_else(|| Error::Extraction("unknown section".into()))?;
                Ok((b, Vec::new()))
            }
            ctor::C_SCALE => {
                let (b, mut pre) = reference_coef(fused, kids[1])?;
                let g = reference_gain(fused, kids[0])?;
                if let ([g], true) = (g.as_slice(), pre.is_empty()) {
                    let scaled = reference_scaled(b, *g);
                    if scaled
                        .b
                        .iter()
                        .zip(&b.b)
                        .all(|(s, b)| reference_in_range(*s, &[*b, *g]))
                    {
                        return Ok((scaled, pre));
                    }
                }
                pre.extend(g);
                Ok((b, pre))
            }
            other => Err(Error::Extraction(format!("{other} is not a section"))),
        }
    }

    fn reference_sections(
        fused: &FusedDsp,
        mut q: usize,
    ) -> Result<(Vec<Biquad>, Vec<f32>), Error> {
        let (mut out, mut pre) = (Vec::new(), Vec::new());
        loop {
            let (head, kids) = fused.term.app(q)?;
            match head {
                ctor::S_NIL => return Ok((out, pre)),
                ctor::S_CONS => {
                    let (b, p) = reference_coef(fused, kids[0])?;
                    out.push(b);
                    pre.extend(p);
                    q = kids[1];
                }
                other => return Err(Error::Extraction(format!("{other} is not a section list"))),
            }
        }
    }

    fn reference_plan(fused: &FusedDsp) -> Result<std::collections::BTreeMap<usize, Pass>, Error> {
        let mut plan = std::collections::BTreeMap::new();
        let mut todo = vec![fused.term.root];
        while let Some(id) = todo.pop() {
            if plan.contains_key(&id) {
                continue;
            }
            let mut stages = Vec::new();
            let mut cur = id;
            let pass = loop {
                let (head, kids) = fused.term.app(cur)?;
                match head {
                    ctor::SRC => break Pass::Source(fused.term.str(kids[0])?.to_owned()),
                    ctor::MIX => break Pass::Mix(kids[0], kids[1]),
                    ctor::STEREO => {
                        stages.push(Stage::Gains(
                            reference_gain(fused, kids[0])?,
                            reference_gain(fused, kids[1])?,
                        ));
                        cur = kids[2];
                    }
                    ctor::CASCADE => {
                        let (sections, pre) = reference_sections(fused, kids[0])?;
                        stages.push(Stage::Cascade(sections));
                        if !pre.is_empty() {
                            stages.push(Stage::Gains(pre.clone(), pre));
                        }
                        cur = kids[1];
                    }
                    ctor::GAIN | ctor::PAN | ctor::BIQUAD => {
                        let p = usize::try_from(fused.term.int(kids[0])?)
                            .map_err(|_| Error::Extraction("negative parameter".into()))?;
                        let missing = || Error::Extraction(format!("unknown {head} parameter"));
                        stages.push(match head {
                            ctor::GAIN => {
                                let g = *fused.params.gains.get(p).ok_or_else(missing)?;
                                Stage::Gains(vec![g], vec![g])
                            }
                            ctor::PAN => {
                                let (l, r) = reference_pan_gains(
                                    *fused.params.pans.get(p).ok_or_else(missing)?,
                                );
                                Stage::Gains(vec![l], vec![r])
                            }
                            _ => Stage::Cascade(vec![
                                *fused.params.sections.get(p).ok_or_else(missing)?,
                            ]),
                        });
                        cur = kids[1];
                    }
                    other => return Err(Error::Extraction(format!("{other} is not a signal"))),
                }
            };
            if stages.is_empty() {
                if let Pass::Mix(a, b) = pass {
                    todo.extend([a, b]);
                }
                plan.insert(id, pass);
            } else {
                stages.reverse();
                todo.push(cur);
                plan.insert(id, Pass::Chain { base: cur, stages });
            }
        }
        Ok(plan)
    }

    fn build_sample_fused() -> FusedDsp {
        let mut g = DspGraph::new();
        let a = g.source("a").unwrap();
        let b = g.source("b").unwrap();
        let sec = Biquad::new([0.2, 0.4, 0.2], [-0.3, 0.1]).unwrap();
        let g1 = g.gain(0.5, a).unwrap();
        let p1 = g.pan(0.25, g1).unwrap();
        let b1 = g.biquad(sec, p1).unwrap();
        let b2 = g.biquad(sec, b1).unwrap();
        let g2 = g.gain(0.8, b).unwrap();
        let m = g.mix(b2, g2).unwrap();
        let root = g.gain(0.75, m).unwrap();
        g.fuse(root).unwrap()
    }

    #[test]
    fn pan_and_tolerances_match_rust() {
        let mut rng = Rng(RNG_SEED ^ 3);
        for case in 0..CASES {
            let p = ((rng.next() % 2001) as f32 / 1000.0) - 1.0;
            let (wl, wr) = reference_pan_gains(p);
            let (gl, gr) = pan_gains(p);
            assert!(
                (wl - gl).abs() <= f32::EPSILON && (wr - gr).abs() <= f32::EPSILON,
                "pan case {case}: p={p} want=({wl},{wr}) got=({gl},{gr})"
            );
            let k = rng.below(10_000) as usize;
            let mag = rng.float();
            assert_eq!(
                reference_gain_tolerance(k, mag).to_bits(),
                gain_tolerance(k, mag).to_bits(),
                "gain_tolerance case {case}: k={k} mag={mag}"
            );
            let peak = rng.float();
            assert_eq!(
                reference_filter_tolerance(peak).to_bits(),
                filter_tolerance(peak).to_bits(),
                "filter_tolerance case {case}: peak={peak}"
            );
        }
    }

    #[test]
    fn plan_matches_the_rust_extractor() {
        let fused = build_sample_fused();
        let want = reference_plan(&fused).unwrap();
        let got = fused.plan().unwrap();
        assert_eq!(want, got);
    }

    const ABBA_PLAN_OPS: usize = 32;

    #[test]
    #[ignore = "benchmark; run in release with --ignored --nocapture"]
    fn abba_plan() {
        let fused = build_sample_fused();
        let rust = || {
            for _ in 0..ABBA_PLAN_OPS {
                black_box(reference_plan(black_box(&fused)).unwrap());
            }
        };
        let vesper = || {
            for _ in 0..ABBA_PLAN_OPS {
                black_box(fused.plan().unwrap());
            }
        };
        for _ in 0..ABBA_WARMUP_EPOCHS {
            rust();
            vesper();
            vesper();
            rust();
        }
        let mut pairs = Vec::with_capacity(ABBA_EPOCHS);
        for _ in 0..ABBA_EPOCHS {
            let t0 = Instant::now();
            rust();
            let a1 = t0.elapsed().as_nanos().max(1);
            let t1 = Instant::now();
            vesper();
            let b1 = t1.elapsed().as_nanos().max(1);
            let t2 = Instant::now();
            vesper();
            let b2 = t2.elapsed().as_nanos().max(1);
            let t3 = Instant::now();
            rust();
            let a2 = t3.elapsed().as_nanos().max(1);
            pairs.push(format!("{}:{}", a1 + a2, b1 + b2));
        }
        println!("flip-gate pairs dsp_plan {}", pairs.join(" "));
    }
}
