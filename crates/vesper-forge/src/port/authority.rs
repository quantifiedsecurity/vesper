//! The Vesper build of the authority checks: adapters from the trusted
//! graph, the policies and a resolved fragment to the kernels
//! `fg_requirements` (transitive requirements, `authority.ves`) and
//! `fg_gate` (the emitted-code authority gate, `gate.ves`) of the Vesper
//! library `forge` (self-hosting wave SH1 lane 14, #1157).
//!
//! The adapters number what the kernels compare (authorities, effects,
//! policies, ceilings and expansions) and turn the kernels' records back
//! into the crate's types. The graph's table is built once per graph and
//! cached on it ([`GraphCache`]), so a call marshals only the policies and
//! the fragment. `fg_gate` decides every denial; the adapter only collects
//! its records the way `check_authority` collects its own (violations in a
//! sorted set, stamps by expansion).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;

use super::{binding, def, u, w};
use crate::authority::{
    AUTHORITY_SCHEMA_VERSION, AcceptedExpansion, Authority, AuthorityAudit, AuthorityGrant,
    AuthorityGraph, AuthorityRejection, CallerCeiling, Denial, EffectId, GraphEdge, GraphFault,
    MacroPolicy, OperationAudit, PolicySet, PolicyStamp, Requirements, Violation,
};
use crate::host::{ExpansionRecord, InvocationSite};
use crate::identity::{ExpansionId, SessionId};
use crate::registry::{DefId, PackageId};
use crate::resolve::{OperationKind, ResolvedFragment};
use crate::token::Origin;

// The operation kinds the kernels take (`Op`) and the edge tags of the
// graph table (`Edge` in authority.ves).
const AUTH_OP_USE: u64 = 0;
const AUTH_OP_HANDLER: u64 = 1;
const AUTH_OP_INDIRECT: u64 = 2;
const EDGE_CALL: u64 = 0;
const EDGE_HANDLER: u64 = 1;
const EDGE_UNRESOLVED: u64 = 2;
// A `requirements` result (`Req` and `ReqOut`): a code, then on success a
// count of (authority, path) records from `REQ_RECORDS`, or the faulting
// definition, the unresolved edge's note and the path to it (an
// unresolved edge, code 4, takes the last arm). A path is a count of
// (package, item) steps.
const REQ_CODE: usize = 0;
const REQ_OK: u64 = 0;
const REQ_UNKNOWN_CALLEE: u64 = 1;
const REQ_MISSING_NODE: u64 = 2;
const REQ_MISSING_HANDLER_RULE: u64 = 3;
const REQ_COUNT: usize = 1;
const REQ_RECORDS: usize = 2;
const FAULT_PACKAGE: usize = 1;
const FAULT_ITEM: usize = 2;
const FAULT_PATH: usize = 3;
const UNRESOLVED_NOTE: usize = 3;
const UNRESOLVED_PATH: usize = 4;
const PATH_STEP_WORDS: usize = 2;

/// The graph table of `fg_requirements` and `fg_gate` (layout in
/// authority.ves): the authorities it names, numbered in their sorted
/// order, the effects of those authorities, numbered the same way, and
/// the notes of its unresolved edges.
#[derive(Clone, Debug)]
pub(crate) struct GraphTable {
    words: Vec<u64>,
    auths: Vec<Authority>,
    /// The effect number of each authority.
    auth_effects: Vec<u64>,
    effects: Vec<EffectId>,
    notes: Vec<String>,
}

impl GraphTable {
    fn new(graph: &AuthorityGraph) -> Self {
        let (nodes, handler_rules) = graph.raw_tables();
        let mut all: BTreeSet<&Authority> = BTreeSet::new();
        for node in nodes.values() {
            all.extend(&node.direct);
        }
        for auths in handler_rules.values() {
            all.extend(auths);
        }
        let auths: Vec<Authority> = all.into_iter().cloned().collect();
        let effects: Vec<EffectId> = auths
            .iter()
            .map(|a| &a.effect)
            .collect::<BTreeSet<_>>()
            .into_iter()
            .cloned()
            .collect();
        let mut table = Self {
            words: vec![w(nodes.len()), w(handler_rules.len())],
            auth_effects: Vec::with_capacity(auths.len()),
            auths,
            effects,
            notes: Vec::new(),
        };
        for a in &table.auths {
            let e = table
                .effect_id(&a.effect)
                .expect("every effect is numbered");
            table.auth_effects.push(e);
        }
        let mut words = std::mem::take(&mut table.words);
        for (&def_id, node) in nodes {
            push_def(def_id, &mut words);
            words.push(w(node.direct.len()));
            for a in &node.direct {
                words.push(table.graph_id(a));
            }
            words.push(w(node.edges.len()));
            for e in &node.edges {
                match e {
                    GraphEdge::Call(c) => {
                        words.push(EDGE_CALL);
                        push_def(*c, &mut words);
                    }
                    GraphEdge::Handler { effect, handler } => {
                        words.push(EDGE_HANDLER);
                        push_def(*effect, &mut words);
                        push_def(*handler, &mut words);
                    }
                    GraphEdge::Unresolved { note } => {
                        words.push(EDGE_UNRESOLVED);
                        words.push(w(table.notes.len()));
                        table.notes.push(note.clone());
                    }
                }
            }
        }
        for (&eff_id, auths) in handler_rules {
            push_def(eff_id, &mut words);
            words.push(w(auths.len()));
            for a in auths {
                words.push(table.graph_id(a));
            }
        }
        table.words = words;
        table
    }

    /// The number of an authority the graph names, or `None`.
    fn id(&self, a: &Authority) -> Option<u64> {
        self.auths.binary_search(a).ok().map(w)
    }

    /// The number of an authority of the graph itself.
    fn graph_id(&self, a: &Authority) -> u64 {
        self.id(a).expect("every graph authority is numbered")
    }

    /// The number of an effect of the graph's authorities, or `None`.
    fn effect_id(&self, e: &EffectId) -> Option<u64> {
        self.effects.binary_search(e).ok().map(w)
    }

    /// The requirements or the graph fault in a `requirements` result.
    fn decode(&self, out: &[u64]) -> Result<Requirements, GraphFault> {
        let read_path = |at: &mut usize| -> Vec<DefId> {
            let len = u(out[*at]);
            *at += 1;
            let mut p = Vec::with_capacity(len);
            for _ in 0..len {
                p.push(def(out[*at], out[*at + 1]));
                *at += PATH_STEP_WORDS;
            }
            p
        };
        match out[REQ_CODE] {
            REQ_OK => {
                let n = u(out[REQ_COUNT]);
                let mut at = REQ_RECORDS;
                let mut reqs = Requirements::new();
                for _ in 0..n {
                    let aid = u(out[at]);
                    at += 1;
                    let path = read_path(&mut at);
                    reqs.insert(self.auths[aid].clone(), path);
                }
                Ok(reqs)
            }
            REQ_UNKNOWN_CALLEE => Err(GraphFault::UnknownCallee),
            REQ_MISSING_NODE => {
                let d = def(out[FAULT_PACKAGE], out[FAULT_ITEM]);
                let mut at = FAULT_PATH;
                Err(GraphFault::MissingNode {
                    def: d,
                    path: read_path(&mut at),
                })
            }
            REQ_MISSING_HANDLER_RULE => {
                let eff = def(out[FAULT_PACKAGE], out[FAULT_ITEM]);
                let mut at = FAULT_PATH;
                Err(GraphFault::MissingHandlerRule {
                    effect: eff,
                    path: read_path(&mut at),
                })
            }
            _ => {
                let d = def(out[FAULT_PACKAGE], out[FAULT_ITEM]);
                let nid = u(out[UNRESOLVED_NOTE]);
                let mut at = UNRESOLVED_PATH;
                Err(GraphFault::Unresolved {
                    at: d,
                    note: self.notes[nid].clone(),
                    path: read_path(&mut at),
                })
            }
        }
    }
}

/// The graph table of an `AuthorityGraph`, built the first time a kernel
/// needs it. Mutating the graph empties it; it takes no part in the
/// graph's equality or its debug form.
#[derive(Clone, Default)]
pub(crate) struct GraphCache(OnceLock<GraphTable>);

impl GraphCache {
    pub(crate) fn table(&self, graph: &AuthorityGraph) -> &GraphTable {
        self.0.get_or_init(|| GraphTable::new(graph))
    }
}

impl PartialEq for GraphCache {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl Eq for GraphCache {}

fn push_def(d: DefId, words: &mut Vec<u64>) {
    words.push(u64::from(d.package.0));
    words.push(u64::from(d.item));
}

/// An operation as the kernels take it: the kind, then a definition (a
/// use) or an effect and its handler (a handler construction).
fn op_words(op: &OperationKind) -> [u64; 5] {
    match *op {
        OperationKind::Use { def } => [
            AUTH_OP_USE,
            u64::from(def.package.0),
            u64::from(def.item),
            0,
            0,
        ],
        OperationKind::Handler { effect, handler } => [
            AUTH_OP_HANDLER,
            u64::from(effect.package.0),
            u64::from(effect.item),
            u64::from(handler.package.0),
            u64::from(handler.item),
        ],
        OperationKind::IndirectCall => [AUTH_OP_INDIRECT, 0, 0, 0, 0],
    }
}

/// `AuthorityGraph::requirements` on the port.
pub(crate) fn graph_requirements(
    graph: &AuthorityGraph,
    op: &OperationKind,
) -> Result<Requirements, GraphFault> {
    if let OperationKind::IndirectCall = op {
        return Err(GraphFault::UnknownCallee);
    }
    let table = graph.port_table();
    let [op_kind, op_a, op_b, op_c, op_d] = op_words(op);
    let out = binding::fg_requirements(&table.words, op_kind, op_a, op_b, op_c, op_d);
    table.decode(&out)
}

// The gate table of `fg_gate` (`X`, `Expansion` and `Grant` in gate.ves):
// its header words and the grant kinds. `GATE_NONE` is `NONE` of
// authority.ves: an absent policy, ceiling or expansion, and an authority
// or effect the graph does not name (which no requirement can be).
const GATE_AUTHS: usize = 0;
const GATE_AUTH_BASE: usize = 1;
const GATE_POLICIES: usize = 2;
const GATE_POLICY_BASE: usize = 3;
const GATE_CEILINGS: usize = 4;
const GATE_CEILING_BASE: usize = 5;
const GATE_EXPANSIONS: usize = 6;
const GATE_EXPANSION_BASE: usize = 7;
const GATE_OPS: usize = 8;
const GATE_OP_BASE: usize = 9;
const GATE_HEADER_WORDS: usize = 10;
const GATE_NONE: u64 = u32::MAX as u64;
const GRANT_EXACT: u64 = 0;
const GRANT_ANY_ARGUMENTS: u64 = 1;
// The records of its result (`Rec`) and the denial kinds (`Denial`).
const REC_MISSING_POLICY: u64 = 1;
const REC_MISSING_CEILING: u64 = 2;
const REC_STAMP: u64 = 3;
const REC_SOURCE: u64 = 4;
const REC_FAULT: u64 = 5;
const REC_EXCEEDS: u64 = 6;
const REC_AUDIT: u64 = 7;
const DENIAL_MACRO_EMITS: u64 = 0;

/// The index of `key` among the sorted `keys`, or `GATE_NONE`.
fn index_of<K: Ord>(keys: &[&K], key: &K) -> u64 {
    keys.binary_search(&key).map_or(GATE_NONE, w)
}

/// What the gate table numbers: the policies and ceilings in key order
/// and the expansions in id order, with the graph's table, which numbers
/// the authorities and effects.
struct GateTables<'a> {
    graph: &'a GraphTable,
    macro_keys: Vec<&'a DefId>,
    macros: Vec<&'a MacroPolicy>,
    ceiling_keys: Vec<&'a PackageId>,
    ceilings: Vec<&'a CallerCeiling>,
    expansion_keys: Vec<&'a ExpansionId>,
    expansions: Vec<&'a ExpansionRecord>,
    /// The expansions among each operation's origins, in origin order.
    op_expansions: Vec<Vec<ExpansionId>>,
}

impl<'a> GateTables<'a> {
    fn new(
        fragment: &'a ResolvedFragment,
        graph: &'a AuthorityGraph,
        policies: &'a PolicySet,
    ) -> Self {
        let (macros, ceilings) = policies.raw_tables();
        Self {
            graph: graph.port_table(),
            macro_keys: macros.keys().collect(),
            macros: macros.values().collect(),
            ceiling_keys: ceilings.keys().collect(),
            ceilings: ceilings.values().collect(),
            expansion_keys: fragment.expansions.keys().collect(),
            expansions: fragment.expansions.values().collect(),
            op_expansions: fragment
                .operations
                .iter()
                .map(|op| {
                    op.origins
                        .iter()
                        .filter_map(|o| match o {
                            Origin::Expansion(x) => Some(*x),
                            Origin::Source { .. } => None,
                        })
                        .collect()
                })
                .collect(),
        }
    }
}

/// Writes a run of grants: a count, then (kind, authority or effect).
fn push_grants(grants: &[AuthorityGrant], t: &GateTables<'_>, x: &mut Vec<u64>) {
    x.push(w(grants.len()));
    for g in grants {
        match g {
            AuthorityGrant::Exact(a) => {
                x.push(GRANT_EXACT);
                x.push(t.graph.id(a).unwrap_or(GATE_NONE));
            }
            AuthorityGrant::AnyArguments(e) => {
                x.push(GRANT_ANY_ARGUMENTS);
                x.push(t.graph.effect_id(e).unwrap_or(GATE_NONE));
            }
        }
    }
}

/// Writes `runs` as a table of offsets at header words `count` and `base`,
/// each offset pointing at a run written by `push`.
fn push_runs<T>(
    x: &mut Vec<u64>,
    count: usize,
    base: usize,
    runs: &[T],
    mut push: impl FnMut(&T, &mut Vec<u64>),
) {
    x[count] = w(runs.len());
    let offsets = x.len();
    x[base] = w(offsets);
    x.resize(offsets + runs.len(), 0);
    for (i, run) in runs.iter().enumerate() {
        x[offsets + i] = w(x.len());
        push(run, x);
    }
}

/// The gate table of `fg_gate` (layout in gate.ves).
fn gate_words(fragment: &ResolvedFragment, t: &GateTables<'_>) -> Vec<u64> {
    let mut x = vec![0; GATE_HEADER_WORDS];
    x[GATE_AUTHS] = w(t.graph.auths.len());
    x[GATE_AUTH_BASE] = w(x.len());
    x.extend(&t.graph.auth_effects);
    push_runs(
        &mut x,
        GATE_POLICIES,
        GATE_POLICY_BASE,
        &t.macros,
        |m, x| push_grants(&m.emits, t, x),
    );
    push_runs(
        &mut x,
        GATE_CEILINGS,
        GATE_CEILING_BASE,
        &t.ceilings,
        |c, x| push_grants(&c.grants, t, x),
    );
    x[GATE_EXPANSIONS] = w(t.expansions.len());
    x[GATE_EXPANSION_BASE] = w(x.len());
    for rec in &t.expansions {
        x.push(index_of(&t.macro_keys, &rec.macro_def));
        x.push(index_of(&t.ceiling_keys, &rec.root_caller));
        x.push(match rec.site {
            InvocationSite::Expansion(p) => index_of(&t.expansion_keys, &p),
            InvocationSite::Source(_) => GATE_NONE,
        });
    }
    let ops: Vec<usize> = (0..fragment.operations.len()).collect();
    push_runs(&mut x, GATE_OPS, GATE_OP_BASE, &ops, |&i, x| {
        x.extend(op_words(&fragment.operations[i].kind));
        let expansions = &t.op_expansions[i];
        x.push(w(expansions.len()));
        for e in expansions {
            x.push(index_of(&t.expansion_keys, e));
        }
    });
    x
}

/// Reads `fg_gate`'s result word by word.
struct Cursor<'w> {
    words: &'w [u64],
    at: usize,
}

impl<'w> Cursor<'w> {
    fn next(&mut self) -> u64 {
        self.at += 1;
        self.words[self.at - 1]
    }

    fn index(&mut self) -> usize {
        u(self.next())
    }

    fn take(&mut self, n: usize) -> &'w [u64] {
        self.at += n;
        &self.words[self.at - n..self.at]
    }

    fn done(&self) -> bool {
        self.at >= self.words.len()
    }
}

/// `check_authority` on the port: `fg_gate` decides, and its records are
/// collected into the rejection or the audit.
pub(crate) fn check_authority(
    session: SessionId,
    fragment: ResolvedFragment,
    graph: &AuthorityGraph,
    policies: &PolicySet,
) -> Result<AcceptedExpansion, AuthorityRejection> {
    let (macro_map, ceiling_map) = policies.raw_tables();
    let t = GateTables::new(&fragment, graph, policies);
    let out = binding::fg_gate(&t.graph.words, &gate_words(&fragment, &t));
    let mut violations = BTreeSet::new();
    let mut stamps = BTreeMap::new();
    let mut audits = Vec::new();
    let mut source_operations = Vec::new();
    let mut c = Cursor { words: &out, at: 0 };
    while !c.done() {
        match c.next() {
            REC_MISSING_POLICY => {
                let rec = t.expansions[c.index()];
                violations.insert(Violation::MissingMacroPolicy {
                    expansion: rec.id,
                    macro_def: rec.macro_def,
                });
            }
            REC_MISSING_CEILING => {
                let rec = t.expansions[c.index()];
                violations.insert(Violation::MissingCeiling {
                    package: rec.root_caller,
                });
            }
            REC_STAMP => {
                let rec = t.expansions[c.index()];
                stamps.insert(
                    rec.id,
                    PolicyStamp {
                        expansion: rec.id,
                        macro_def: rec.macro_def,
                        macro_policy_version: macro_map[&rec.macro_def].version,
                        caller: rec.root_caller,
                        caller_ceiling_version: ceiling_map[&rec.root_caller].version,
                    },
                );
            }
            REC_SOURCE => source_operations.push(fragment.operations[c.index()].kind),
            REC_FAULT => {
                let i = c.index();
                let n = c.index();
                let Err(fault) = t.graph.decode(c.take(n)) else {
                    unreachable!("a fault record holds a graph fault");
                };
                let op = &fragment.operations[i];
                for &expansion in &t.op_expansions[i] {
                    violations.insert(Violation::Graph {
                        token: op.token,
                        expansion,
                        operation: op.kind,
                        fault: fault.clone(),
                    });
                }
            }
            REC_EXCEEDS => {
                let i = c.index();
                let expansion = t.op_expansions[i][c.index()];
                let requirement = t.graph.auths[c.index()].clone();
                let steps = c.index();
                let witness = c
                    .take(steps * PATH_STEP_WORDS)
                    .chunks(PATH_STEP_WORDS)
                    .map(|s| def(s[0], s[1]))
                    .collect();
                let denials = c.index();
                let denied_by = (0..denials)
                    .map(|_| {
                        let kind = c.next();
                        let index = c.index();
                        if kind == DENIAL_MACRO_EMITS {
                            let m = t.macros[index];
                            Denial::MacroEmits {
                                macro_def: m.macro_def,
                                version: m.version,
                            }
                        } else {
                            let ceiling = t.ceilings[index];
                            Denial::CallerCeiling {
                                package: ceiling.package,
                                version: ceiling.version,
                            }
                        }
                    })
                    .collect();
                let op = &fragment.operations[i];
                violations.insert(Violation::Exceeds {
                    token: op.token,
                    expansion,
                    operation: op.kind,
                    requirement,
                    witness,
                    denied_by,
                });
            }
            REC_AUDIT => {
                let i = c.index();
                let n = c.index();
                let requirements = (0..n).map(|_| t.graph.auths[c.index()].clone()).collect();
                let op = &fragment.operations[i];
                audits.push(OperationAudit {
                    token: op.token,
                    operation: op.kind,
                    expansions: t.op_expansions[i].clone(),
                    requirements,
                });
            }
            tag => unreachable!("fg_gate wrote an unknown record {tag}"),
        }
    }
    if !violations.is_empty() {
        return Err(AuthorityRejection {
            violations: violations.into_iter().collect(),
        });
    }
    let audit = AuthorityAudit {
        schema_version: AUTHORITY_SCHEMA_VERSION,
        session,
        graph_version: graph.graph_version().to_owned(),
        policies: stamps.into_values().collect(),
        operations: audits,
        source_operations,
    };
    drop(t);
    Ok(AcceptedExpansion { audit, fragment })
}
