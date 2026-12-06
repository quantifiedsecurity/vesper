//! Random authority graphs and policies for the authority gate
//! differential (tests/port_differential.rs). A `GateSpec` names
//! definitions, authorities and effects by their index in the pools of
//! `gate_world!`, so one spec builds the same graph and policies with
//! either build of the crate.

use super::Rng;

/// An edge of a graph node: indices into the definition pool, or a note.
#[derive(Debug)]
pub enum Edge {
    Call(usize),
    Handler(usize, usize),
    Unresolved(usize),
}

#[derive(Debug)]
pub struct Node {
    pub def: usize,
    pub direct: Vec<usize>,
    pub edges: Vec<Edge>,
}

/// A grant: an authority, or any arguments of an effect.
#[derive(Debug)]
pub enum Grant {
    Exact(usize),
    AnyArguments(usize),
}

#[derive(Debug)]
pub struct Policy {
    pub version: u64,
    pub grants: Vec<Grant>,
}

#[derive(Debug, Default)]
pub struct GateSpec {
    pub nodes: Vec<Node>,
    /// Handler-construction rules: an effect definition and its authorities.
    pub rules: Vec<(usize, Vec<usize>)>,
    /// `emits` policies by index into the macro pool.
    pub macros: Vec<(usize, Policy)>,
    /// Caller ceilings by index into the package pool.
    pub ceilings: Vec<(usize, Policy)>,
}

// The pool sizes of `gate_world!` (definitions, authorities, effects,
// macros, packages, unresolved-edge notes) and the definition pool's
// index of the `Net` effect, which most handler rules are for.
pub const DEFS: u64 = 12;
pub const AUTHS: u64 = 8;
pub const EFFECTS: u64 = 5;
pub const MACROS: u64 = 3;
pub const PACKAGES: u64 = 3;
pub const NOTES: u64 = 2;
const NET_EFFECT: usize = 8;

fn policy(r: &mut Rng) -> Policy {
    let mut grants = Vec::new();
    if r.below(4) == 0 {
        // Every effect with any arguments: nothing exceeds this bound.
        grants.extend((0..EFFECTS as usize).map(Grant::AnyArguments));
    } else {
        for _ in 0..r.below(4) {
            grants.push(if r.below(5) < 3 {
                Grant::Exact(r.below(AUTHS) as usize)
            } else {
                Grant::AnyArguments(r.below(EFFECTS) as usize)
            });
        }
    }
    Policy {
        version: r.below(20),
        grants,
    }
}

/// The spec of `seed`.
pub fn gate_spec(seed: u64) -> GateSpec {
    let mut r = Rng(seed.wrapping_mul(0xD1B5_4A32_D192_ED03) | 1);
    let mut spec = GateSpec::default();
    for def in 0..DEFS as usize {
        if r.below(8) == 0 {
            continue;
        }
        let mut node = Node {
            def,
            direct: (0..r.below(3)).map(|_| r.below(AUTHS) as usize).collect(),
            edges: Vec::new(),
        };
        for _ in 0..r.below(4) {
            node.edges.push(match r.below(20) {
                0 => Edge::Unresolved(r.below(NOTES) as usize),
                1..=4 => Edge::Handler(
                    if r.below(4) == 0 {
                        r.below(DEFS) as usize
                    } else {
                        NET_EFFECT
                    },
                    r.below(DEFS) as usize,
                ),
                _ => Edge::Call(r.below(DEFS) as usize),
            });
        }
        spec.nodes.push(node);
    }
    for def in 0..DEFS as usize {
        let odds = if def == NET_EFFECT { 5 } else { 1 };
        if r.below(6) < odds {
            let auths = (0..r.below(3)).map(|_| r.below(AUTHS) as usize).collect();
            spec.rules.push((def, auths));
        }
    }
    for m in 0..MACROS as usize {
        if r.below(7) != 0 {
            let p = policy(&mut r);
            spec.macros.push((m, p));
        }
    }
    for p in 0..PACKAGES as usize {
        if r.below(7) != 0 {
            let c = policy(&mut r);
            spec.ceilings.push((p, c));
        }
    }
    spec
}

// The gate run with the crate at `$f` on the fragments of the corpus
// world `$world`. Only the differential runs the gate.
#[allow(unused_macros)]
macro_rules! gate_world {
    ($m:ident, $world:ident, $f:path) => {
        #[allow(dead_code)]
        mod $m {
            use f::*;
            use $f as f;

            use crate::corpus::gate::{Edge, GateSpec, Grant, Policy};

            const fn d(package: u32, item: u32) -> DefId {
                DefId {
                    package: PackageId(package),
                    item,
                }
            }

            // The definitions of the corpus registry and a few more, with
            // the `Net` effect at `gate::NET_EFFECT`.
            const DEFS: [DefId; crate::corpus::gate::DEFS as usize] = [
                d(0, 0),
                d(1, 0),
                d(2, 1),
                d(3, 0),
                d(3, 2),
                d(5, 0),
                d(5, 9),
                d(6, 0),
                d(3, 1),
                d(5, 1),
                d(5, 2),
                d(2, 0),
            ];
            // The two macros of the corpus and one it never expands.
            const MACROS: [DefId; crate::corpus::gate::MACROS as usize] =
                [d(2, 0), d(2, 2), d(6, 0)];
            // The corpus's root caller, the macro package and another.
            const PACKAGES: [PackageId; crate::corpus::gate::PACKAGES as usize] =
                [PackageId(0), PackageId(2), PackageId(6)];
            const NOTES: [&str; crate::corpus::gate::NOTES as usize] = ["late-bound", "dyn"];

            fn effects() -> Vec<EffectId> {
                vec![
                    EffectId::new(PackageId(3), "Net"),
                    EffectId::new(PackageId(0), "Fs"),
                    EffectId::new(PackageId(5), "Ffi"),
                    // Another package's `Net` is another effect.
                    EffectId::new(PackageId(2), "Net"),
                    EffectId::new(PackageId(6), "Unused"),
                ]
            }

            fn auths() -> Vec<Authority> {
                let e = effects();
                vec![
                    Authority::new(e[0].clone()),
                    Authority::new(e[0].clone()).with_arg(AuthorityArg::Text("a".into())),
                    Authority::new(e[0].clone()).with_arg(AuthorityArg::Int(7)),
                    Authority::new(e[1].clone()),
                    Authority::new(e[1].clone()).with_arg(AuthorityArg::Def(d(5, 0))),
                    Authority::new(e[2].clone()).with_arg(AuthorityArg::Def(d(3, 0))),
                    Authority::new(e[2].clone()),
                    Authority::new(e[3].clone()),
                ]
            }

            pub fn graph(spec: &GateSpec) -> AuthorityGraph {
                let a = auths();
                let mut g = AuthorityGraph::new("graph-v7");
                for n in &spec.nodes {
                    let mut node = AuthorityNode::new(DEFS[n.def]);
                    for &i in &n.direct {
                        node = node.direct(a[i].clone());
                    }
                    for e in &n.edges {
                        node = node.edge(match *e {
                            Edge::Call(t) => GraphEdge::Call(DEFS[t]),
                            Edge::Handler(effect, handler) => GraphEdge::Handler {
                                effect: DEFS[effect],
                                handler: DEFS[handler],
                            },
                            Edge::Unresolved(note) => GraphEdge::Unresolved {
                                note: NOTES[note].into(),
                            },
                        });
                    }
                    g.add_node(node).unwrap();
                }
                for (effect, requires) in &spec.rules {
                    g.add_handler_rule(HandlerRule {
                        effect: DEFS[*effect],
                        requires: requires.iter().map(|&i| a[i].clone()).collect(),
                    })
                    .unwrap();
                }
                g
            }

            fn grants(p: &Policy) -> Vec<AuthorityGrant> {
                let (a, e) = (auths(), effects());
                p.grants
                    .iter()
                    .map(|g| match *g {
                        Grant::Exact(i) => AuthorityGrant::Exact(a[i].clone()),
                        Grant::AnyArguments(i) => AuthorityGrant::AnyArguments(e[i].clone()),
                    })
                    .collect()
            }

            pub fn policies(spec: &GateSpec) -> PolicySet {
                let mut set = PolicySet::new();
                for (m, p) in &spec.macros {
                    set = set.macro_policy(MacroPolicy {
                        macro_def: MACROS[*m],
                        version: p.version,
                        emits: grants(p),
                    });
                }
                for (package, p) in &spec.ceilings {
                    set = set.ceiling(CallerCeiling {
                        package: PACKAGES[*package],
                        version: p.version,
                        grants: grants(p),
                    });
                }
                set
            }

            /// The gate's decision on the case's fragment under each spec,
            /// or `None` when the case does not resolve.
            pub fn run(case: &crate::Case, specs: &[GateSpec]) -> Option<Vec<String>> {
                let (mut h, program) = super::$world::prepare(case);
                let fragment = program.and_then(|p| h.resolve(p)).ok()?;
                let session = h.session();
                Some(
                    specs
                        .iter()
                        .map(|s| {
                            let r =
                                check_authority(session, fragment.clone(), &graph(s), &policies(s));
                            format!("{r:#?}")
                        })
                        .collect(),
                )
            }
        }
    };
}
