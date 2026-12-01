//! Secondary indexes: one B+Tree per indexed column, keyed by
//! `(order-preserving 64-bit value prefix, row id)`.
//!
//! An index holds the key `(prefix(v), r)` exactly when some stored version
//! of row `r` has a non-null value `v` with that prefix in the column; the
//! commit group (and vacuum) that adds or removes such a version changes
//! the index in the same group, so table and index are atomic under crash
//! recovery. Entries are not versioned: a lookup reads candidate row ids
//! from the index and rechecks each against the row version its snapshot
//! sees. The prefix is monotone (`a <= b` implies `prefix(a) <=
//! prefix(b)`), so a value range maps to a key range; text and bytes
//! share a prefix when their first eight bytes agree, and the recheck
//! separates them.
use super::btree::{self, Pager, TreeCfg};
use super::error::{corrupt, StoreResult};
use super::pages::{Entry, Key};
use crate::{ScalarType, Value};
use std::cmp::Ordering;
use std::collections::BTreeMap;
#[cfg(test)]
use std::mem::size_of;

#[cfg(test)]
/// The sign bit of a 64-bit word.
const SIGN_BIT: u64 = 1 << (u64::BITS - 1);
#[cfg(test)]
/// Bytes of a prefix: the leading bytes of text and bytes values.
const PREFIX_BYTES: usize = size_of::<u64>();

const TAG_NULL: u64 = 0;
const TAG_U64: u64 = 1;
const TAG_I64: u64 = 2;
const TAG_F64: u64 = 3;
const TAG_BOOL: u64 = 4;
const TAG_TEXT: u64 = 5;
const TAG_BYTES: u64 = 6;
const CMP_LESS: u64 = 1;
const CMP_EQUAL: u64 = 2;
const CMP_GREATER: u64 = 3;

fn encode_value(v: &Value) -> (u64, u64, &[u8]) {
    match v {
        Value::Null => (TAG_NULL, 0, &[]),
        Value::U64(x) => (TAG_U64, *x, &[]),
        Value::I64(x) => (TAG_I64, *x as u64, &[]),
        Value::F64(x) => (TAG_F64, x.to_bits(), &[]),
        Value::Bool(b) => (TAG_BOOL, u64::from(*b), &[]),
        Value::Text(s) => (TAG_TEXT, 0, s.as_bytes()),
        Value::Bytes(b) => (TAG_BYTES, 0, b),
    }
}

/// Order-preserving 64-bit prefix of a non-null value.
pub(crate) fn prefix(v: &Value) -> Option<u64> {
    let (tag, word, bytes) = encode_value(v);
    let mut out = [0u64; 1];
    if crate::port::binding::index_prefix(tag, word, bytes, &mut out) != 0 {
        Some(out[0])
    } else {
        None
    }
}
#[cfg(test)]
fn bytes_prefix(b: &[u8]) -> u64 {
    let mut out = [0u8; PREFIX_BYTES];
    let n = b.len().min(PREFIX_BYTES);
    out[..n].copy_from_slice(&b[..n]);
    u64::from_be_bytes(out)
}

/// SQL order of two non-null values of one type (`None` otherwise).
pub(crate) fn compare(a: &Value, b: &Value) -> Option<Ordering> {
    let (tag_a, word_a, bytes_a) = encode_value(a);
    let (tag_b, word_b, bytes_b) = encode_value(b);
    match crate::port::binding::index_compare(tag_a, word_a, bytes_a, tag_b, word_b, bytes_b) {
        CMP_LESS => Some(Ordering::Less),
        CMP_EQUAL => Some(Ordering::Equal),
        CMP_GREATER => Some(Ordering::Greater),
        _ => None,
    }
}
/// `lo <= v <= hi`.
pub(crate) fn within(v: &Value, lo: &Value, hi: &Value) -> bool {
    compare(lo, v).is_some_and(|o| o != Ordering::Greater)
        && compare(v, hi).is_some_and(|o| o != Ordering::Greater)
}

pub(crate) fn key(prefix: u64, rowid: u64) -> Key {
    Key {
        rowid: prefix,
        inv_ts: rowid,
    }
}

/// Distinct value prefixes (with one value each) over every stored version
/// of `rowid` in the table tree at `root`.
pub(crate) fn row_prefixes(
    p: &mut dyn Pager,
    root: u64,
    rowid: u64,
    column: usize,
) -> StoreResult<BTreeMap<u64, Value>> {
    let mut out = BTreeMap::new();
    btree::visit(
        p,
        root,
        Key { rowid, inv_ts: 0 },
        Key {
            rowid,
            inv_ts: u64::MAX,
        },
        &mut |e| {
            if !e.tomb {
                let v = e
                    .values
                    .get(column)
                    .ok_or_else(|| corrupt("index column beyond the row"))?;
                if let Some(px) = prefix(v) {
                    out.entry(px).or_insert_with(|| v.clone());
                }
            }
            Ok(true)
        },
    )?;
    Ok(out)
}

/// Brings the index at `root` from the row's prefixes `before` to `after`;
/// returns the index root.
pub(crate) fn apply(
    p: &mut dyn Pager,
    cfg: TreeCfg,
    ty: ScalarType,
    mut root: u64,
    rowid: u64,
    before: &BTreeMap<u64, Value>,
    after: &BTreeMap<u64, Value>,
) -> StoreResult<u64> {
    let types = [ty];
    for px in before.keys().filter(|k| !after.contains_key(k)) {
        let (r, found) = btree::remove(p, cfg, &types, root, key(*px, rowid))?;
        if !found {
            return Err(corrupt("index entry vanished"));
        }
        root = r;
    }
    for (px, v) in after.iter().filter(|(k, _)| !before.contains_key(k)) {
        root = btree::insert(
            p,
            cfg,
            &types,
            root,
            Entry {
                key: key(*px, rowid),
                tomb: false,
                values: vec![v.clone()],
            },
        )?;
    }
    Ok(root)
}

#[cfg(test)]
mod index_differential {
    use super::*;

    fn prefix_reference(v: &Value) -> Option<u64> {
        Some(match v {
            Value::Null => return None,
            Value::U64(x) => *x,
            Value::I64(x) => (*x as u64) ^ SIGN_BIT,
            Value::F64(x) => {
                let bits = if *x == 0.0 { 0 } else { x.to_bits() };
                if bits & SIGN_BIT != 0 {
                    !bits
                } else {
                    bits ^ SIGN_BIT
                }
            }
            Value::Bool(b) => u64::from(*b),
            Value::Text(s) => bytes_prefix(s.as_bytes()),
            Value::Bytes(b) => bytes_prefix(b),
        })
    }

    fn compare_reference(a: &Value, b: &Value) -> Option<Ordering> {
        match (a, b) {
            (Value::U64(x), Value::U64(y)) => Some(x.cmp(y)),
            (Value::I64(x), Value::I64(y)) => Some(x.cmp(y)),
            (Value::F64(x), Value::F64(y)) => x.partial_cmp(y),
            (Value::Bool(x), Value::Bool(y)) => Some(x.cmp(y)),
            (Value::Text(x), Value::Text(y)) => Some(x.cmp(y)),
            (Value::Bytes(x), Value::Bytes(y)) => Some(x.cmp(y)),
            _ => None,
        }
    }

    #[test]
    fn index_prefix_and_compare_match_rust() {
        let vals = vec![
            Value::Null,
            Value::U64(0),
            Value::U64(42),
            Value::U64(u64::MAX),
            Value::I64(i64::MIN),
            Value::I64(-1),
            Value::I64(0),
            Value::I64(i64::MAX),
            Value::F64(f64::NEG_INFINITY),
            Value::F64(-1.5),
            Value::F64(-0.0),
            Value::F64(0.0),
            Value::F64(1.5),
            Value::F64(f64::INFINITY),
            Value::F64(f64::NAN),
            Value::Bool(false),
            Value::Bool(true),
            Value::Text("".into()),
            Value::Text("abc".into()),
            Value::Text("abcdefghijk".into()),
            Value::Text("abcdefghijl".into()),
            Value::Bytes(vec![]),
            Value::Bytes(vec![1, 2, 3]),
            Value::Bytes(vec![1, 2, 3, 4, 5, 6, 7, 8, 9]),
        ];
        for (i, a) in vals.iter().enumerate() {
            assert_eq!(prefix(a), prefix_reference(a), "prefix {i}: {a:?}");
            for (j, b) in vals.iter().enumerate() {
                assert_eq!(compare(a, b), compare_reference(a, b), "cmp {i},{j}");
            }
        }
    }

    #[test]
    #[ignore = "ABBA benchmark; run in release with --ignored --nocapture"]
    fn abba_index_prefix() {
        use std::hint::black_box;
        use std::time::Instant;

        const ABBA_EPOCHS: usize = 30;
        const ABBA_WARMUP: usize = 2;
        const ABBA_ITERS: usize = 20_000;

        let v = Value::Text("abcdefghijk".into());
        let mut ratios = Vec::with_capacity(ABBA_EPOCHS);
        for epoch in 0..(ABBA_WARMUP + ABBA_EPOCHS) {
            let t0 = Instant::now();
            for _ in 0..ABBA_ITERS {
                black_box(prefix_reference(black_box(&v)));
            }
            let r1 = t0.elapsed().as_nanos();

            let t1 = Instant::now();
            for _ in 0..ABBA_ITERS {
                black_box(prefix(black_box(&v)));
            }
            let p1 = t1.elapsed().as_nanos();

            let t2 = Instant::now();
            for _ in 0..ABBA_ITERS {
                black_box(prefix(black_box(&v)));
            }
            let p2 = t2.elapsed().as_nanos();

            let t3 = Instant::now();
            for _ in 0..ABBA_ITERS {
                black_box(prefix_reference(black_box(&v)));
            }
            let r2 = t3.elapsed().as_nanos();

            if epoch >= ABBA_WARMUP {
                ratios.push((p1 + p2) as f64 / (r1 + r2) as f64);
            }
        }
        ratios.sort_by(f64::total_cmp);
        println!("ABBA index_prefix: median {:.3}x", ratios[ratios.len() / 2]);
    }

    #[test]
    #[ignore = "ABBA benchmark; run in release with --ignored --nocapture"]
    fn abba_index_compare() {
        use std::hint::black_box;
        use std::time::Instant;

        const ABBA_EPOCHS: usize = 30;
        const ABBA_WARMUP: usize = 2;
        const ABBA_ITERS: usize = 20_000;

        let a = Value::Text("abcdefghijk".into());
        let b = Value::Text("abcdefghijl".into());
        let mut ratios = Vec::with_capacity(ABBA_EPOCHS);
        for epoch in 0..(ABBA_WARMUP + ABBA_EPOCHS) {
            let t0 = Instant::now();
            for _ in 0..ABBA_ITERS {
                black_box(compare_reference(black_box(&a), black_box(&b)));
            }
            let r1 = t0.elapsed().as_nanos();

            let t1 = Instant::now();
            for _ in 0..ABBA_ITERS {
                black_box(compare(black_box(&a), black_box(&b)));
            }
            let p1 = t1.elapsed().as_nanos();

            let t2 = Instant::now();
            for _ in 0..ABBA_ITERS {
                black_box(compare(black_box(&a), black_box(&b)));
            }
            let p2 = t2.elapsed().as_nanos();

            let t3 = Instant::now();
            for _ in 0..ABBA_ITERS {
                black_box(compare_reference(black_box(&a), black_box(&b)));
            }
            let r2 = t3.elapsed().as_nanos();

            if epoch >= ABBA_WARMUP {
                ratios.push((p1 + p2) as f64 / (r1 + r2) as f64);
            }
        }
        ratios.sort_by(f64::total_cmp);
        println!(
            "ABBA index_compare: median {:.3}x",
            ratios[ratios.len() / 2]
        );
    }
}
