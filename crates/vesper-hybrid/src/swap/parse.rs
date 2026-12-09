// The parser (#1155), from `packages/vesper-parse-words`: the front end v2 and the
// AST of `@vesper/ast`.

use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

#[rustfmt::skip]
#[allow(clippy::all)]
#[path = "../../port/parse.rs"]
mod parse_binding;

// `pub(super)`: the dyn swap reads its lowered modules back with it too.
#[path = "../parse_words.rs"]
pub(super) mod parse_words;

use super::{Registry, Swap, must, on, pass, stats};

/// Sources parsed by the Vesper parse module.
static PARSE_CALLS: AtomicU64 = AtomicU64::new(0);
/// The parse swap's costs.
static COST: stats::Cost = stats::Cost::new("parse");

/// `vesper_syntax::parser::ParseTable` from `packages/vesper-parse-words`: the front end
/// v2 and the AST of `@vesper/ast`, read back by `parse_words::decode`.
const VESPER_PARSE: vesper_syntax::parser::ParseTable = vesper_syntax::parser::ParseTable {
    parse: |source| {
        PARSE_CALLS.fetch_add(1, Relaxed);
        // The source is lent in place: the parse swap has no input to
        // encode, only its AST words to decode.
        let timer = stats::Timer::start();
        let words = parse_binding::parse_words(source);
        let timer = timer.lap(&COST.vesper);
        let parsed = parse_words::decode(source, &words);
        timer.lap(&COST.decode);
        COST.call(
            false,
            || vesper_syntax::parser::rust_parse(source),
            |rust| *rust == parsed,
        );
        parsed
    },
};

thread_local! {
    /// When the Vesper driver started its own parse (`driver_parse_begin`),
    /// with stats on.
    static DRIVER_PARSE_START: std::cell::Cell<Option<std::time::Instant>> =
        const { std::cell::Cell::new(None) };
}

/// The Vesper driver starts its own parse of a standalone source, in every
/// swap set (#1893: the session's `ReportSyntax` and `EmitCst` passes are
/// gone). Starts the clock of the parse's Vesper time when stats are on.
pub(crate) fn driver_parse_begin() {
    if stats::level() > 0 {
        DRIVER_PARSE_START.with(|t| t.set(Some(std::time::Instant::now())));
    }
}

/// A parse the Vesper driver ran (`packages/vesper-driver-front/src/front.ves`), read
/// back from its `parse_words` stream like the parse swap's; its Vesper
/// time runs from `driver_parse_begin`.
pub(crate) fn driver_parse(
    source: &str,
    words: &[u64],
    include_tests: bool,
) -> vesper_syntax::parser::Parse {
    PARSE_CALLS.fetch_add(1, Relaxed);
    if let Some(start) = DRIVER_PARSE_START.with(|t| t.take()) {
        COST.vesper
            .fetch_add(start.elapsed().as_nanos() as u64, Relaxed);
    }
    let timer = stats::Timer::start();
    let parsed = parse_words::decode_for(source, words, include_tests);
    timer.lap(&COST.decode);
    COST.call(
        false,
        || {
            if include_tests {
                vesper_syntax::parser::parse_for_tests(source)
            } else {
                vesper_syntax::parser::rust_parse(source)
            }
        },
        |rust| *rust == parsed,
    );
    parsed
}

/// The flip-gate rows of this file's swaps (`swaps::on`).
pub(super) const SWAPS: &[Swap] = &[pass("parse", "parse", "#2389")];

pub(super) fn register(_r: &mut Registry) {
    if on("parse") {
        must(vesper_syntax::parser::install_parse(VESPER_PARSE));
    }
}

pub(super) fn report() {
    eprintln!(
        "vesper-hybrid: parse answered {} calls from Vesper",
        PARSE_CALLS.load(Relaxed),
    );
    COST.report();
}
