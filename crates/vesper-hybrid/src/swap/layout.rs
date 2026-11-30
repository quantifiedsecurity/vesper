// The word arithmetic of the layout pilot (SH0 lane 1, #1123), from
// `modules/layout`.

use super::{Registry, Swap, must, on, pass};

#[path = "../word_layout.rs"]
mod word_layout;

/// The flip-gate rows of this file's swaps (`swaps::on`).
pub(super) const SWAPS: &[Swap] = &[pass("word_layout", "word-layout", "#4254")];

pub(super) fn register(_r: &mut Registry) {
    if on("word_layout") {
        let table = if super::stats::level() > 0 {
            word_layout::table::<true>()
        } else {
            word_layout::table::<false>()
        };
        must(vesper::layout::install_word_layout(table));
    }
}

pub(super) fn report() {
    eprintln!(
        "vesper-hybrid: layout answered {} calls from Vesper",
        word_layout::calls(),
    );
}
