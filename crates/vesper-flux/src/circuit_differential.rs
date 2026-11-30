//! Differential test of the Vesper circuit planner against the Rust planner
//! it replaced (`circuit_reference.rs`). Each case builds a seeded circuit
//! with the builder, then differentiates it and plans it for seeded
//! partition columns (valid and invalid) under seeded limits with both,
//! comparing the circuits, partition keys or errors.
use super::{Circuit, CircuitBuilder, Field, Node, Predicate};
use crate::{Limits, NodeId};

const CASES: u64 = 3000;
const MAX_BUILD_STEPS: u64 = 40;
const MAX_INPUTS: u64 = 4;
const MAX_WIDTH: u64 = 4;
const MAX_LIMIT_NODES: u64 = 40;
const MAX_LIMIT_DEPTH: u64 = 12;
/// One case in this many gets limits tight enough to fail.
const TIGHT_ONE_IN: u64 = 3;
const SEED_STEP: u64 = 0x9E37_79B9_7F4A_7C15;
const MIX_A: u64 = 0xBF58_476D_1CE4_E5B9;
const MIX_B: u64 = 0x94D0_49BB_1331_11EB;
const COUNT_FAULT_ONE_IN: u64 = 20;
const RANGE_FAULT_ONE_IN: u64 = 20;
const MIN_CONSTANT_ONE_IN: u64 = 10;

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(SEED_STEP);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(MIX_A);
        z = (z ^ (z >> 27)).wrapping_mul(MIX_B);
        z ^ (z >> 31)
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n.max(1)
    }
    fn value(&mut self) -> i64 {
        match self.below(MIN_CONSTANT_ONE_IN) {
            0 => i64::MIN,
            1 => i64::MAX,
            2 => -1,
            _ => self.below(5) as i64,
        }
    }
}

/// A seeded builder with its node list, inputs and output.
fn circuit(rng: &mut Rng, limits: Limits) -> Option<(Vec<Node>, Vec<usize>, usize)> {
    let mut b = CircuitBuilder::new(Limits::default()).ok()?;
    let mut nodes: Vec<(NodeId, usize)> = Vec::new();
    for _ in 0..1 + rng.below(MAX_INPUTS) {
        let w = 1 + rng.below(MAX_WIDTH) as usize;
        nodes.push((b.input(w).ok()?, w));
    }
    for _ in 0..rng.below(MAX_BUILD_STEPS) {
        let (a, wa) = nodes[rng.below(nodes.len() as u64) as usize];
        let (c, wc) = nodes[rng.below(nodes.len() as u64) as usize];
        let next = match rng.below(4) {
            0 => {
                let column = rng.below(wa as u64) as usize;
                let value = rng.value();
                let p = if rng.below(2) == 0 {
                    Predicate::Equal { column, value }
                } else {
                    Predicate::AtLeast { column, value }
                };
                b.filter(a, p).map(|n| (n, wa))
            }
            1 => {
                let fields: Vec<Field> = (0..1 + rng.below(MAX_WIDTH))
                    .map(|_| {
                        if rng.below(3) == 0 {
                            Field::Constant(rng.value())
                        } else {
                            Field::Column(rng.below(wa as u64) as usize)
                        }
                    })
                    .collect();
                let width = fields.len();
                b.map(a, fields).map(|n| (n, width))
            }
            2 if wa == wc => b.union(a, c).map(|n| (n, wa)),
            _ => {
                let (ka, kc) = (rng.below(wa as u64) as usize, rng.below(wc as u64) as usize);
                b.equijoin(a, c, ka, kc).map(|n| (n, wa + wc))
            }
        };
        if let Ok(n) = next {
            nodes.push(n);
        }
    }
    let (out, _) = nodes[rng.below(nodes.len() as u64) as usize];
    let _ = limits;
    Some((b.nodes.clone(), b.inputs.clone(), out.index))
}

fn limits(rng: &mut Rng) -> Limits {
    if rng.below(TIGHT_ONE_IN) == 0 {
        Limits {
            max_nodes: 1 + rng.below(MAX_LIMIT_NODES) as usize,
            max_depth: 1 + rng.below(MAX_LIMIT_DEPTH) as usize,
            ..Limits::default()
        }
    } else {
        Limits::default()
    }
}

#[test]
fn assemble_and_plan_match_the_rust_planner() {
    let (mut tight, mut planned_ok) = (0, 0);
    for seed in 0..CASES {
        let mut rng = Rng(seed);
        let lim = limits(&mut rng);
        let Some((nodes, inputs, output)) = circuit(&mut rng, lim) else {
            continue;
        };
        let rust = Circuit::assemble_ref(nodes.clone(), inputs.clone(), output, lim);
        let vesper = Circuit::assemble(nodes.clone(), inputs.clone(), output, lim);
        assert_eq!(
            format!("{rust:?}"),
            format!("{vesper:?}"),
            "assemble {seed}"
        );
        tight += usize::from(rust.is_err());
        let Ok(c) = vesper else { continue };
        let mut cols: Vec<usize> = inputs
            .iter()
            .map(|w| rng.below(*w as u64) as usize)
            .collect();
        if rng.below(COUNT_FAULT_ONE_IN) == 0 {
            cols.pop();
        }
        if rng.below(RANGE_FAULT_ONE_IN) == 0
            && let Some(first) = cols.first_mut()
        {
            *first = inputs[0] + rng.below(2) as usize;
        }
        let rust = c.plan_ref(&cols);
        let vesper = c.plan(&cols);
        assert_eq!(format!("{rust:?}"), format!("{vesper:?}"), "plan {seed}");
        planned_ok += usize::from(rust.is_ok());
    }
    assert!(tight > 50, "too few limit failures: {tight}");
    assert!(planned_ok > 500, "too few plans: {planned_ok}");
}
