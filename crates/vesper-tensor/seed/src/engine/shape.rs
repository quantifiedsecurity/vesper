//! The frozen Rust dimension normalizer (bug fixes only until self-hosting
//! Stage 2). The package vesper-tensor normalizes with the Vesper port
//! (vesper/src/shape.ves); this seed copy, which the compiler links, keeps
//! the Rust code. Moved here from src/shape.rs by the shape flip (#3913).
use crate::shape::{CanonicalDim, DimId, Dimensions, Environment, Expr};

use crate::Error;

pub(crate) fn normalize(
    dims: &Dimensions,
    id: DimId,
    env: &Environment,
) -> Result<CanonicalDim, Error> {
    if id.1 != dims.owner || id.0 >= dims.nodes.len() {
        return Err(Error::InvalidId);
    }
    // Evaluate each DAG node once. Unreachable expressions cannot reject a
    // requested expression, but are never recursively traversed.
    let mut needed = vec![false; id.0 + 1];
    needed[id.0] = true;
    for i in (0..=id.0).rev() {
        if needed[i] {
            if let Expr::Mul(a, b) = dims.nodes[i].0 {
                needed[a.0] = true;
                needed[b.0] = true;
            }
        }
    }
    let mut out: Vec<Option<CanonicalDim>> = vec![None; id.0 + 1];
    for i in 0..=id.0 {
        if !needed[i] {
            continue;
        }
        let value = match &dims.nodes[i].0 {
            Expr::Const(n) => CanonicalDim {
                coefficient: *n,
                symbols: vec![],
            },
            Expr::Symbol(s) => match env.get(s) {
                Some(n) => CanonicalDim {
                    coefficient: *n,
                    symbols: vec![],
                },
                None => CanonicalDim {
                    coefficient: 1,
                    symbols: vec![s.clone()],
                },
            },
            Expr::Mul(a, b) => {
                let a = out[a.0].as_ref().ok_or(Error::InvalidId)?;
                let b = out[b.0].as_ref().ok_or(Error::InvalidId)?;
                let coefficient = a
                    .coefficient
                    .checked_mul(b.coefficient)
                    .ok_or(Error::Overflow)?;
                let count = a
                    .symbols
                    .len()
                    .checked_add(b.symbols.len())
                    .ok_or(Error::Overflow)?;
                if count > dims.max_factors {
                    return Err(Error::Limit("symbol factors"));
                }
                let mut symbols = a.symbols.clone();
                symbols.extend(b.symbols.iter().cloned());
                symbols.sort();
                // Keep zero's symbolic factors: binding can still make a
                // nested subexpression overflow. Do not erase that domain.
                CanonicalDim {
                    coefficient,
                    symbols,
                }
            }
        };
        out[i] = Some(value);
    }
    out[id.0].take().ok_or(Error::InvalidId)
}
