//! The foreign-call facts @vesper/codegen-scalar's body plans read after
//! the handler facts (#2751): for each foreign (`.vsys`) operation the
//! program calls, the C symbol and the call's form, as
//! `vesper::ffi_lowering::plan_probe::body_call` reads them from the
//! library plan of the compile in progress. A planner input without the
//! section (no foreign calls, or no plan installed) leaves every foreign
//! call on the Rust walk.

use std::collections::BTreeSet;
use vesper::check::World;
use vesper::ffi_lowering::{is_foreign_effect, plan_probe};
use vesper::ir::{Op, Program};

/// The first word of the section: "FOREIGNS" in ASCII, so that a planner
/// input without it reads on to the next section.
pub const FOREIGN_FACTS: u64 = u64::from_le_bytes(*b"FOREIGNS");

fn put_text(out: &mut Vec<u8>, s: &str) {
    out.extend((s.len() as u64).to_le_bytes());
    out.extend(s.as_bytes());
    while !out.len().is_multiple_of(8) {
        out.push(0);
    }
}

fn put(out: &mut Vec<u8>, x: u64) {
    out.extend(x.to_le_bytes());
}

/// The section, `[FOREIGN_FACTS, n, (callee, symbol, m, m words)...]`
/// over the program's foreign operations in name order, or nothing when
/// it calls none the plan knows.
pub fn facts(world: &World, program: &Program, target: &str) -> Vec<u8> {
    let callees: BTreeSet<&String> = program
        .functions
        .values()
        .flat_map(|f| f.blocks.iter())
        .flat_map(|b| &b.instructions)
        .filter_map(|i| match &i.op {
            Op::Call { callee, .. } if !world.functions.contains_key(callee) => Some(callee),
            _ => None,
        })
        .filter(|c| {
            c.split_once("::")
                .is_some_and(|(e, _)| is_foreign_effect(e))
        })
        .collect();
    let rows: Vec<(&String, String, Vec<u64>)> = callees
        .into_iter()
        .filter_map(|c| {
            let (effect, op) = c.split_once("::")?;
            let (symbol, words) = plan_probe::body_call(effect, op, target)?;
            Some((c, symbol, words))
        })
        .collect();
    // A symbol two operations import with different C signatures (or one
    // the walk calls another way) is declared with another signature
    // first, which the walk calls through its address: those calls stay
    // on the walk. Two forms with one signature (`dlsym` of a `u64` and of
    // an `Option` of a callback, #2909) are both direct calls.
    let rows: Vec<_> = rows
        .iter()
        .filter(|(_, symbol, words)| {
            matches!(
                words.first(),
                Some(&plan_probe::BODY_CALL_DIRECT | &plan_probe::BODY_CALL_INDIRECT)
            ) && rows.iter().all(|(_, s, w)| {
                s != symbol
                    || w == words
                    || signature(w).is_some_and(|k| Some(k) == signature(words))
            })
        })
        .collect();
    let mut out = vec![];
    if rows.is_empty() {
        return out;
    }
    put(&mut out, FOREIGN_FACTS);
    put(&mut out, rows.len() as u64);
    for (callee, symbol, words) in rows {
        put_text(&mut out, callee);
        put_text(&mut out, symbol);
        put(&mut out, words.len() as u64);
        for &w in words {
            put(&mut out, w);
        }
    }
    out
}

/// `signature`'s mark between the parameters' carriers and the result's.
const SIGNATURE_RESULT: u64 = u64::MAX;
/// A 64-bit word's carrier, and a `u8`'s (a `bool`'s).
const WORD_CARRIER: u64 = 64;
const BOOL_CARRIER: u64 = 8;
/// A scalar word's bits (`bits | signed << 8`).
const SCALAR_BITS: u64 = 0xff;

/// The C signature of a direct call's `body_call` words, as the carriers
/// it declares its symbol with (@vesper/ffi-lowering `body_signature`):
/// each parameter's, then [`SIGNATURE_RESULT`] and the result's. A 64-bit
/// scalar, a handle, a C string and a struct pointer are all one 64-bit
/// word (every native target has 64-bit pointers), a slice is two and a
/// `bool` is a `u8`; a narrower scalar keeps its signedness, which picks
/// its extension. `None` for words that are no direct call's.
fn signature(words: &[u64]) -> Option<Vec<u64>> {
    let carrier = |w: u64| {
        if w & SCALAR_BITS == WORD_CARRIER {
            WORD_CARRIER
        } else {
            w
        }
    };
    let (&call, rest) = words.split_first()?;
    if call != plan_probe::BODY_CALL_DIRECT {
        return None;
    }
    let (&n, mut rest) = rest.split_first()?;
    let mut key = vec![];
    for _ in 0..n {
        let [form, word, tail @ ..] = rest else {
            return None;
        };
        rest = tail;
        match *form {
            plan_probe::BODY_PARAM_SCALAR => key.push(carrier(*word)),
            plan_probe::BODY_PARAM_BOOL => key.push(BOOL_CARRIER),
            plan_probe::BODY_PARAM_SLICE => key.extend([WORD_CARRIER, WORD_CARRIER]),
            plan_probe::BODY_PARAM_HANDLE
            | plan_probe::BODY_PARAM_CSTR
            | plan_probe::BODY_PARAM_POINTER => key.push(WORD_CARRIER),
            _ => return None,
        }
    }
    key.push(SIGNATURE_RESULT);
    match rest {
        [plan_probe::BODY_RESULT_UNIT, ..] => {}
        [plan_probe::BODY_RESULT_SCALAR, word, ..] => key.push(carrier(*word)),
        [plan_probe::BODY_RESULT_OPTION_HANDLE, ..] => key.push(WORD_CARRIER),
        _ => return None,
    }
    Some(key)
}
