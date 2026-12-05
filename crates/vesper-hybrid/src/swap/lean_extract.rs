// Lean extraction (SH5 lane 18, #1341), from `modules/lean_extract`:
// `vesper::lean::extract`, the text of `vesper emit --emit lean` and the
// driver's Lean emit step, built by `@vesper/lean-extract`.

use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

#[rustfmt::skip]
#[allow(clippy::all)]
#[path = "../../port/lean_extract.rs"]
mod lean_extract_binding;

// The extraction input words (#1341), shared with the root package's
// tests/self_host_lean_extract.rs.
#[path = "../../../../tests/common/lean_words.rs"]
mod lean_words;

use super::place_ir::ir_lower_words;
use super::{Registry, Swap, check_words, env_off, ir_words, must, on, pass};

/// Worlds whose Lean module came from Vesper.
static LEAN_EXTRACT_CALLS: AtomicU64 = AtomicU64::new(0);

/// `vesper::lean::LeanExtractTable` from `modules/lean_extract`. A world
/// the word format cannot hold (a literal wider than 64 bits) keeps Rust's
/// extraction, and so does one the module declines.
const VESPER_LEAN_EXTRACT: vesper::lean::LeanExtractTable = vesper::lean::LeanExtractTable {
    extract: |world| {
        let Some(input) = lean_words::cfg_input_full(world, true, true) else {
            return vesper::lean::rust_extract(world);
        };
        match decode(&lean_extract_binding::extract_text_words(&input)) {
            Ok(text) => {
                LEAN_EXTRACT_CALLS.fetch_add(1, Relaxed);
                Ok(text)
            }
            // A form the module does not extract yet (an or-pattern, a range
            // operator) is Rust's to answer, so the hybrid reports what the
            // default compiler reports.
            Err(_) => vesper::lean::rust_extract(world),
        }
    },
};

/// The packed text of `extract_text_words` (its byte length, then the
/// bytes, eight to a word): the module, or `error: <message>\n`.
fn decode(words: &[u64]) -> Result<String, String> {
    let len = words.first().copied().unwrap_or(0) as usize;
    let mut bytes = Vec::with_capacity(len + 8);
    for w in words.iter().skip(1) {
        bytes.extend_from_slice(&w.to_le_bytes());
    }
    bytes.truncate(len);
    let text = String::from_utf8(bytes).map_err(|e| e.to_string())?;
    match text.strip_prefix("error: ") {
        Some(message) => Err(message.strip_suffix('\n').unwrap_or(message).to_owned()),
        None => Ok(text),
    }
}

/// The flip-gate rows of this file's swaps (`swaps::on`).
///
/// `lean_extract` is gated by an owner exception, not by the 1.50x bar:
/// its flip gate measures 1.75x with 0 differences. The swap's path lowers
/// and lifts the world as Rust does (5.8 s over the corpus, against 5.7 s
/// for Rust's whole extraction) and then encodes it (2.3 s), and the
/// project owner accepted that speed on 2026-11-29 instead of a rewrite of
/// the IR and AST encoders, as the hybrid is being retired (#2289).
pub(super) const SWAPS: &[Swap] = &[pass("lean_extract", "lean-extract", "#2289")];

pub(super) fn register(_r: &mut Registry) {
    if on("lean_extract") {
        // The input layout the Rust encoder writes must be the module's.
        if lean_extract_binding::format() != 1 {
            std::process::abort();
        }
        must(vesper::lean::install_lean_extract(VESPER_LEAN_EXTRACT));
    }
}

pub(crate) fn driver_lean_lower_input(world: &vesper::check::World) -> Option<Vec<u8>> {
    if cfg!(feature = "divergent-lean-extract") || env_off("VESPER_HYBRID_DRIVER_LEAN") {
        return None;
    }
    let prepared = vesper::lean::generator_callback_world(world).ok()?;
    let world = prepared.as_ref().unwrap_or(world);
    let mut enc = check_words::Enc::default();
    let mut section = ir_lower_words::Lw::new(&mut enc, world).section(world);
    section.push(world.calls.len() as u64);
    for ((a, b), vars) in &world.calls {
        section.extend([a as u64, b as u64, vars.len() as u64]);
        for (n, ty) in vars {
            section.push(enc.name(n));
            section.push(enc.ty(ty));
        }
    }
    let world_section = enc.world(world);
    if enc.unfit {
        return None;
    }
    LEAN_EXTRACT_CALLS.fetch_add(1, Relaxed);
    Some(enc.finish(&world_section, &section))
}

pub(super) fn report() {
    eprintln!(
        "vesper-hybrid: lean_extract built {} Lean modules from Vesper",
        LEAN_EXTRACT_CALLS.load(Relaxed),
    );
}
