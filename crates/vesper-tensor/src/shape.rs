//! Bounded, nonrecursive dimension arena. Products are canonicalized only in
//! the nonnegative integer dimension algebra; never for floating-point data.
//! Equality is conservative: no cancellation or inferred bindings. Distinct
//! unresolved expressions become obligations that must be checked after binding.

use std::collections::BTreeMap;

use crate::Error;

pub type Environment = BTreeMap<String, u64>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DimId(pub(crate) usize, pub(crate) u64);

#[derive(Clone, Debug)]
// The port build reads the flat tables instead (see `Flat`).
#[cfg_attr(vesper_port, allow(dead_code))]
pub(crate) enum Expr {
    Const(u64),
    Symbol(String),
    Mul(DimId, DimId),
}

#[derive(Debug)]
pub struct Dimensions {
    pub(crate) owner: u64,
    pub(crate) nodes: Vec<(Expr, usize)>,
    max_nodes: usize,
    max_depth: usize,
    pub(crate) max_factors: usize,
    #[cfg(vesper_port)]
    flat: Flat,
    /// The port's work tables, kept between calls: `normalize` leaves `work`
    /// all zero.
    #[cfg(vesper_port)]
    scratch: std::sync::Mutex<Scratch>,
}

/// Words of work per node in `Scratch::work`.
#[cfg(vesper_port)]
const WORK_WORDS_PER_NODE: usize = 4;
/// Words of walk stack per node in `Scratch::stack`, and the slack beyond.
#[cfg(vesper_port)]
const STACK_WORDS_PER_NODE: usize = 3;
#[cfg(vesper_port)]
const STACK_SLACK_WORDS: usize = 4;
/// Words per node of the flat node table: the kind, then the constant, the
/// symbol index, or the two factor nodes (`nodes` in `vesper/src/shape.ves`).
#[cfg(vesper_port)]
const NODE_WORDS: usize = 3;
/// Node kinds of the flat node table.
#[cfg(vesper_port)]
mod node_kind {
    pub const CONSTANT: u64 = 0;
    pub const SYMBOL: u64 = 1;
    pub const PRODUCT: u64 = 2;
}
/// Words per symbol of the bindings table: bound (0 or 1), then its value.
#[cfg(vesper_port)]
const BOUND_WORDS: usize = 2;
/// Words before the factor ranks in the normal form the port writes: the
/// coefficient and the factor count.
#[cfg(vesper_port)]
const RESULT_HEADER_WORDS: usize = 2;
/// The result codes of `shape_normalize`; any other code is a factor limit.
#[cfg(vesper_port)]
mod normalize_code {
    pub const OK: u64 = 0;
    pub const OVERFLOW: u64 = 1;
}

/// The port's scratch tables, each as long as the arena has nodes.
#[cfg(vesper_port)]
#[derive(Debug, Default)]
struct Scratch {
    work: Vec<u64>,
    order: Vec<u64>,
    stack: Vec<u64>,
}

/// The port-backed build's copy of the arena, as `vesper/src/shape.ves`
/// reads it: three words per node (kind, then the constant, the symbol's
/// index, or the factor nodes), and each symbol name's index.
#[cfg(vesper_port)]
#[derive(Debug, Default)]
struct Flat {
    nodes: Vec<u64>,
    names: BTreeMap<String, u64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CanonicalDim {
    pub coefficient: u64,
    /// Sorted factors, retaining multiplicity.
    pub symbols: Vec<String>,
}
impl CanonicalDim {
    pub fn resolved(&self) -> Option<u64> {
        self.symbols.is_empty().then_some(self.coefficient)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Obligation {
    Equal(DimId, DimId),
    Positive(DimId),
    Divisible(DimId, u64),
    GqaRatio {
        query: DimId,
        kv: DimId,
    },
    /// Even a canonically equal product may overflow after future binding.
    Fits(DimId),
    ProductFits(DimId, DimId),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CheckedShape {
    obligations: Vec<Obligation>,
    // Recheck proven predicates too: callers may supply a changed environment.
    checks: Vec<Obligation>,
}
impl CheckedShape {
    pub fn obligations(&self) -> &[Obligation] {
        &self.obligations
    }

    /// Whether all predicates were resolved under the planning environment.
    /// `discharge` still rechecks proven predicates against its final bindings.
    pub fn is_resolved(&self) -> bool {
        self.obligations.is_empty()
    }

    /// Rechecks all obligations using the same arena and final bindings.
    /// Fails closed when any dimension still has unbound symbols.
    pub fn discharge(&self, dims: &Dimensions, env: &Environment) -> Result<(), Error> {
        for obligation in &self.checks {
            match *obligation {
                Obligation::Equal(a, b) => {
                    if dims.value(a, env)? != dims.value(b, env)? {
                        return Err(Error::Shape("contraction mismatch"));
                    }
                }
                Obligation::Positive(a) => {
                    if dims.value(a, env)? == 0 {
                        return Err(Error::Shape("zero dimension"));
                    }
                }
                Obligation::Divisible(a, block) => {
                    if block == 0 || dims.value(a, env)? % block != 0 {
                        return Err(Error::Shape("block alignment"));
                    }
                }
                Obligation::GqaRatio { query, kv } => {
                    gqa_ratio(dims.value(query, env)?, dims.value(kv, env)?)?;
                }
                Obligation::ProductFits(a, b) => {
                    dims.value(a, env)?
                        .checked_mul(dims.value(b, env)?)
                        .ok_or(Error::Overflow)?;
                }
                Obligation::Fits(a) => {
                    dims.value(a, env)?;
                }
            }
        }
        Ok(())
    }
}

/// Hard ceilings on [`Dimensions`] budgets.
const CEILING_MAX_NODES: usize = 4096;
const CEILING_MAX_DEPTH: usize = 128;
const CEILING_MAX_FACTORS: usize = 128;

impl Dimensions {
    /// Hard ceilings prevent caller budgets from enabling unbounded tree work.
    pub fn new(max_nodes: usize, max_depth: usize, max_factors: usize) -> Result<Self, Error> {
        if max_nodes == 0
            || max_nodes > CEILING_MAX_NODES
            || max_depth == 0
            || max_depth > CEILING_MAX_DEPTH
            || max_factors == 0
            || max_factors > CEILING_MAX_FACTORS
        {
            return Err(Error::Limit("dimension configuration"));
        }
        Ok(Self {
            owner: crate::next_owner()?,
            nodes: Vec::new(),
            max_nodes,
            max_depth,
            max_factors,
            #[cfg(vesper_port)]
            flat: Flat::default(),
            #[cfg(vesper_port)]
            scratch: std::sync::Mutex::default(),
        })
    }

    fn insert(&mut self, expr: Expr, depth: usize) -> Result<DimId, Error> {
        if self.nodes.len() >= self.max_nodes || depth > self.max_depth {
            return Err(Error::Limit("dimension nodes/depth"));
        }
        let id = DimId(self.nodes.len(), self.owner);
        #[cfg(vesper_port)]
        {
            let flat = &mut self.flat;
            let words = match &expr {
                Expr::Const(n) => [node_kind::CONSTANT, *n, 0],
                Expr::Symbol(name) => {
                    let next = flat.names.len() as u64;
                    [
                        node_kind::SYMBOL,
                        *flat.names.entry(name.clone()).or_insert(next),
                        0,
                    ]
                }
                Expr::Mul(a, b) => [node_kind::PRODUCT, a.0 as u64, b.0 as u64],
            };
            flat.nodes.extend(words);
        }
        self.nodes.push((expr, depth));
        Ok(id)
    }

    pub fn constant(&mut self, value: u64) -> Result<DimId, Error> {
        self.insert(Expr::Const(value), 1)
    }

    pub fn symbol(&mut self, name: &str) -> Result<DimId, Error> {
        if !crate::valid_name(name) {
            return Err(Error::InvalidName);
        }
        self.insert(Expr::Symbol(name.into()), 1)
    }

    pub fn multiply(&mut self, a: DimId, b: DimId) -> Result<DimId, Error> {
        if a.1 != self.owner || b.1 != self.owner {
            return Err(Error::InvalidId);
        }
        let da = self.nodes.get(a.0).ok_or(Error::InvalidId)?.1;
        let db = self.nodes.get(b.0).ok_or(Error::InvalidId)?.1;
        self.insert(Expr::Mul(a, b), da.max(db) + 1)
    }

    #[cfg(not(vesper_port))]
    pub fn normalize(&self, id: DimId, env: &Environment) -> Result<CanonicalDim, Error> {
        crate::engine::shape::normalize(self, id, env)
    }

    /// The port-backed build: `vesper/src/shape.ves` counts each node's
    /// factors instead of listing them, and returns the factors as ranks in
    /// name order, which one ordered pass over the names and `env` gives.
    #[cfg(vesper_port)]
    pub fn normalize(&self, id: DimId, env: &Environment) -> Result<CanonicalDim, Error> {
        if id.1 != self.owner || id.0 >= self.nodes.len() {
            return Err(Error::InvalidId);
        }
        let symbols = self.flat.names.len();
        let nodes = id.0 + 1;
        // One zeroed buffer: bindings, ranks and the result.
        let mut words =
            vec![0u64; BOUND_WORDS * symbols + symbols + RESULT_HEADER_WORDS + self.max_factors];
        let (bound, rest) = words.split_at_mut(BOUND_WORDS * symbols);
        let (ranks, out) = rest.split_at_mut(symbols);
        let mut by_rank = Vec::with_capacity(symbols);
        let mut bindings = env.iter().peekable();
        for (rank, (name, &index)) in self.flat.names.iter().enumerate() {
            while bindings
                .next_if(|(k, _)| k.as_str() < name.as_str())
                .is_some()
            {}
            let index = index as usize;
            if let Some((_, &value)) = bindings.next_if(|(k, _)| *k == name) {
                bound[BOUND_WORDS * index] = 1;
                bound[BOUND_WORDS * index + 1] = value;
            }
            ranks[index] = rank as u64;
            by_rank.push(name);
        }
        let mut guard = self
            .scratch
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let scratch = &mut *guard;
        if scratch.work.len() < WORK_WORDS_PER_NODE * nodes {
            scratch.work.resize(WORK_WORDS_PER_NODE * nodes, 0);
            scratch.order.resize(nodes, 0);
            scratch
                .stack
                .resize(STACK_WORDS_PER_NODE * nodes + STACK_SLACK_WORDS, 0);
        }
        let code = crate::port::must(crate::port::binding::shape_normalize(
            &self.flat.nodes[..NODE_WORDS * nodes],
            id.0 as u64,
            bound,
            ranks,
            self.max_factors as u64,
            &mut scratch.work,
            &mut scratch.order,
            &mut scratch.stack,
            out,
        ));
        drop(guard);
        match code {
            normalize_code::OK => Ok(CanonicalDim {
                coefficient: out[0],
                symbols: out[RESULT_HEADER_WORDS..RESULT_HEADER_WORDS + out[1] as usize]
                    .iter()
                    .map(|&r| by_rank[r as usize].clone())
                    .collect(),
            }),
            normalize_code::OVERFLOW => Err(Error::Overflow),
            _ => Err(Error::Limit("symbol factors")),
        }
    }

    pub fn value(&self, id: DimId, env: &Environment) -> Result<u64, Error> {
        self.normalize(id, env)?.resolved().ok_or(Error::Unresolved)
    }

    pub fn unify(&self, a: DimId, b: DimId, env: &Environment) -> Result<CheckedShape, Error> {
        let a_value = self.normalize(a, env)?;
        let b_value = self.normalize(b, env)?;
        let mut result = CheckedShape::default();
        result.checks.push(Obligation::Equal(a, b));
        match (a_value.resolved(), b_value.resolved()) {
            (Some(a), Some(b)) if a != b => return Err(Error::Shape("contraction mismatch")),
            (Some(_), Some(_)) => (),
            _ if a_value == b_value => {
                result
                    .obligations
                    .extend([Obligation::Fits(a), Obligation::Fits(b)]);
            }
            _ => result.obligations.push(Obligation::Equal(a, b)),
        }
        Ok(result)
    }

    fn positive(
        &self,
        id: DimId,
        env: &Environment,
        result: &mut CheckedShape,
    ) -> Result<(), Error> {
        result.checks.push(Obligation::Positive(id));
        match self.normalize(id, env)?.resolved() {
            Some(0) => Err(Error::Shape("zero dimension")),
            Some(_) => Ok(()),
            None => {
                result.obligations.push(Obligation::Positive(id));
                Ok(())
            }
        }
    }

    fn divisible(
        &self,
        id: DimId,
        block: u64,
        env: &Environment,
        result: &mut CheckedShape,
    ) -> Result<(), Error> {
        if block == 0 {
            return Err(Error::Shape("zero block size"));
        }
        result.checks.push(Obligation::Divisible(id, block));
        match self.normalize(id, env)?.resolved() {
            Some(n) if n % block != 0 => Err(Error::Shape("block alignment")),
            Some(_) => Ok(()),
            None => {
                result.obligations.push(Obligation::Divisible(id, block));
                Ok(())
            }
        }
    }

    /// Checks `[M,K] × [K,N]`; supported planning shapes must be positive.
    /// Input/output element products must fit u64; `resolved_matmul` also
    /// applies the caller's output element budget.
    pub fn matmul(
        &self,
        axes: [DimId; 4],
        block: Option<u64>,
        env: &Environment,
    ) -> Result<CheckedShape, Error> {
        let [m, left_k, right_k, n] = axes;
        let mut result = self.unify(left_k, right_k, env)?;
        for axis in axes {
            self.positive(axis, env, &mut result)?;
        }
        if let Some(block) = block {
            self.divisible(left_k, block, env, &mut result)?;
        }
        for (a, b) in [(m, left_k), (right_k, n), (m, n)] {
            result.checks.push(Obligation::ProductFits(a, b));
            match (
                self.normalize(a, env)?.resolved(),
                self.normalize(b, env)?.resolved(),
            ) {
                (Some(a), Some(b)) => {
                    a.checked_mul(b).ok_or(Error::Overflow)?;
                }
                _ => result.obligations.push(Obligation::ProductFits(a, b)),
            }
        }
        Ok(result)
    }

    pub fn resolved_matmul(
        &self,
        axes: [DimId; 4],
        block: Option<u64>,
        env: &Environment,
        max_elements: u64,
    ) -> Result<[u64; 2], Error> {
        self.matmul(axes, block, env)?.discharge(self, env)?;
        let [m, _, _, n] = axes;
        let m = self.value(m, env)?;
        let n = self.value(n, env)?;
        if m.checked_mul(n).ok_or(Error::Overflow)? > max_elements {
            return Err(Error::Limit("matmul output"));
        }
        Ok([m, n])
    }

    pub fn gqa_rope(
        &self,
        query: DimId,
        kv: DimId,
        width: DimId,
        env: &Environment,
    ) -> Result<CheckedShape, Error> {
        let mut result = CheckedShape::default();
        result.checks.push(Obligation::GqaRatio { query, kv });
        for axis in [query, kv, width] {
            self.positive(axis, env, &mut result)?;
        }
        self.divisible(width, 2, env, &mut result)?;
        match (
            self.normalize(query, env)?.resolved(),
            self.normalize(kv, env)?.resolved(),
        ) {
            (Some(q), Some(k)) => {
                gqa_ratio(q, k)?;
            }
            _ => result.obligations.push(Obligation::GqaRatio { query, kv }),
        }
        Ok(result)
    }
}

pub fn gqa_ratio(query_heads: u64, kv_heads: u64) -> Result<u64, Error> {
    match crate::port::must(crate::port::binding::shape_gqa_ratio(query_heads, kv_heads)) {
        0 => Err(Error::Shape("invalid GQA ratio")),
        group => Ok(group),
    }
}

pub fn gqa_kv_head(query_heads: u64, kv_heads: u64, query_index: u64) -> Result<u64, Error> {
    let group = gqa_ratio(query_heads, kv_heads)?;
    if query_index >= query_heads {
        return Err(Error::Shape("query head out of bounds"));
    }
    Ok(query_index / group)
}
