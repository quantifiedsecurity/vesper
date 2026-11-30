//! The Rust circuit planner that the Vesper `circuit.ves` replaced
//! (`Circuit::assemble` and `Circuit::plan`), kept as the differential
//! reference (see `circuit_differential.rs`).
use super::{Circuit, DNode, DOp, Field, Node, Op};
use crate::{Error, Limits};

fn emit(diff: &mut Vec<DNode>, op: DOp, limits: Limits) -> Result<usize, Error> {
    if diff.len() >= limits.max_nodes {
        return Err(Error::Limit("differentiated nodes"));
    }
    let parent_depth = match &op {
        DOp::Delta(_) | DOp::Previous(_) => 0,
        DOp::Apply(Op::Filter(a, _) | Op::Map(a, _) | Op::Exchange { a, .. }) => diff[*a].depth,
        DOp::Apply(Op::Union(a, b) | Op::Join { a, b, .. }) => diff[*a].depth.max(diff[*b].depth),
        DOp::Sum3(a, b, c) => diff[*a].depth.max(diff[*b].depth).max(diff[*c].depth),
        DOp::Apply(Op::Input(_)) => return Err(Error::InvalidNode),
    };
    let depth = parent_depth.checked_add(1).ok_or(Error::Overflow)?;
    if depth > limits.max_depth {
        return Err(Error::Limit("differentiated depth"));
    }
    let id = diff.len();
    diff.push(DNode { op, depth });
    Ok(id)
}

impl Circuit {
    /// Differentiate an append-only node list (shared by the builder and the
    /// cluster planner).
    #[cfg_attr(feature = "vesper-planner", allow(dead_code))]
    pub(super) fn assemble_ref(
        nodes: Vec<Node>,
        inputs: Vec<usize>,
        output: usize,
        limits: Limits,
    ) -> Result<Self, Error> {
        let mut diff = Vec::new();
        let mut delta: Vec<usize> = Vec::new();
        for node in &nodes {
            let id = match &node.op {
                Op::Input(slot) => emit(&mut diff, DOp::Delta(*slot), limits)?,
                Op::Filter(a, p) => emit(
                    &mut diff,
                    DOp::Apply(Op::Filter(delta[*a], p.clone())),
                    limits,
                )?,
                Op::Map(a, f) => {
                    emit(&mut diff, DOp::Apply(Op::Map(delta[*a], f.clone())), limits)?
                }
                Op::Union(a, b) => emit(
                    &mut diff,
                    DOp::Apply(Op::Union(delta[*a], delta[*b])),
                    limits,
                )?,
                // D(exchange) = exchange(D): it is linear.
                Op::Exchange { a, key } => emit(
                    &mut diff,
                    DOp::Apply(Op::Exchange {
                        a: delta[*a],
                        key: *key,
                    }),
                    limits,
                )?,
                Op::Join { a, b, ka, kb } => {
                    // D(join) = join(dA,prevB) + join(prevA,dB) + join(dA,dB).
                    // References share dA/dB even in deeply nested/shared joins.
                    let pa = emit(&mut diff, DOp::Previous(*a), limits)?;
                    let pb = emit(&mut diff, DOp::Previous(*b), limits)?;
                    let t1 = emit(
                        &mut diff,
                        DOp::Apply(Op::Join {
                            a: delta[*a],
                            b: pb,
                            ka: *ka,
                            kb: *kb,
                        }),
                        limits,
                    )?;
                    let t2 = emit(
                        &mut diff,
                        DOp::Apply(Op::Join {
                            a: pa,
                            b: delta[*b],
                            ka: *ka,
                            kb: *kb,
                        }),
                        limits,
                    )?;
                    let t3 = emit(
                        &mut diff,
                        DOp::Apply(Op::Join {
                            a: delta[*a],
                            b: delta[*b],
                            ka: *ka,
                            kb: *kb,
                        }),
                        limits,
                    )?;
                    emit(&mut diff, DOp::Sum3(t1, t2, t3), limits)?
                }
            };
            delta.push(id);
        }
        Ok(Circuit {
            nodes,
            inputs,
            output,
            limits,
            diff,
            delta,
        })
    }

    /// Plan this circuit for a cluster partitioned by `cols` (one key column
    /// per input): propagate partition keys and insert an [`Op::Exchange`]
    /// before every join input whose key is not its join key. Returns the
    /// planned circuit and every planned node's partition key.
    #[cfg_attr(feature = "vesper-planner", allow(dead_code))]
    pub(super) fn plan_ref(&self, cols: &[usize]) -> Result<(Circuit, Vec<Option<usize>>), Error> {
        if cols.len() != self.inputs.len() {
            return Err(Error::Partition("partition column count"));
        }
        for (col, width) in cols.iter().zip(&self.inputs) {
            if col >= width {
                return Err(Error::Partition("partition column out of range"));
            }
        }
        let mut nodes: Vec<Node> = Vec::with_capacity(self.nodes.len());
        let mut keys: Vec<Option<usize>> = Vec::with_capacity(self.nodes.len());
        let mut map: Vec<usize> = Vec::with_capacity(self.nodes.len());
        let limits = self.limits;
        fn push(
            nodes: &mut Vec<Node>,
            keys: &mut Vec<Option<usize>>,
            limits: Limits,
            op: Op,
            width: usize,
            key: Option<usize>,
        ) -> Result<usize, Error> {
            if nodes.len() >= limits.max_nodes {
                return Err(Error::Limit("nodes"));
            }
            let depth = match &op {
                Op::Input(_) => 0,
                Op::Filter(a, _) | Op::Map(a, _) | Op::Exchange { a, .. } => nodes[*a].depth,
                Op::Union(a, b) | Op::Join { a, b, .. } => nodes[*a].depth.max(nodes[*b].depth),
            }
            .checked_add(1)
            .ok_or(Error::Overflow)?;
            if depth > limits.max_depth {
                return Err(Error::Limit("depth"));
            }
            nodes.push(Node { op, width, depth });
            keys.push(key);
            Ok(nodes.len() - 1)
        }
        for n in &self.nodes {
            let id = match &n.op {
                Op::Input(slot) => push(
                    &mut nodes,
                    &mut keys,
                    limits,
                    Op::Input(*slot),
                    n.width,
                    Some(cols[*slot]),
                )?,
                Op::Filter(a, p) => {
                    let key = keys[map[*a]];
                    push(
                        &mut nodes,
                        &mut keys,
                        limits,
                        Op::Filter(map[*a], p.clone()),
                        n.width,
                        key,
                    )?
                }
                Op::Map(a, fields) => {
                    let key = keys[map[*a]].and_then(|k| {
                        fields
                            .iter()
                            .position(|f| matches!(f, Field::Column(c) if *c == k))
                    });
                    push(
                        &mut nodes,
                        &mut keys,
                        limits,
                        Op::Map(map[*a], fields.clone()),
                        n.width,
                        key,
                    )?
                }
                Op::Union(a, b) => {
                    let (a, b) = (map[*a], map[*b]);
                    let key = keys[a].filter(|k| keys[b] == Some(*k));
                    push(&mut nodes, &mut keys, limits, Op::Union(a, b), n.width, key)?
                }
                Op::Exchange { .. } => return Err(Error::InvalidNode),
                Op::Join { a, b, ka, kb } => {
                    let mut side = |side: usize, k: usize| -> Result<usize, Error> {
                        if keys[side] == Some(k) {
                            return Ok(side);
                        }
                        let width = nodes[side].width;
                        push(
                            &mut nodes,
                            &mut keys,
                            limits,
                            Op::Exchange { a: side, key: k },
                            width,
                            Some(k),
                        )
                    };
                    let a = side(map[*a], *ka)?;
                    let b = side(map[*b], *kb)?;
                    push(
                        &mut nodes,
                        &mut keys,
                        limits,
                        Op::Join {
                            a,
                            b,
                            ka: *ka,
                            kb: *kb,
                        },
                        n.width,
                        Some(*ka),
                    )?
                }
            };
            map.push(id);
        }
        let planned = Circuit::assemble_ref(nodes, self.inputs.clone(), map[self.output], limits)?;
        Ok((planned, keys))
    }
}
