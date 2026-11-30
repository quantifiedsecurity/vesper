//! The Vesper word-layout table shared by the hybrid and its flip gate.

use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use vesper::layout::WordLayout;

#[rustfmt::skip]
#[allow(clippy::all)]
#[path = "../port/layout.rs"]
mod layout_binding;

static LAYOUT_CALLS: AtomicU64 = AtomicU64::new(0);

pub(crate) fn calls() -> u64 {
    LAYOUT_CALLS.load(Relaxed)
}

fn count<const REPORT_CALLS: bool>() {
    if REPORT_CALLS {
        LAYOUT_CALLS.fetch_add(1, Relaxed);
    }
}

/// Select the call counters once, when the hybrid installs the table.
pub(crate) const fn table<const REPORT_CALLS: bool>() -> WordLayout {
    WordLayout {
        first_offset: |is_enum| {
            count::<REPORT_CALLS>();
            layout_binding::first_offset(is_enum)
        },
        next_offset: |offset, size| {
            count::<REPORT_CALLS>();
            // The Vesper ABI's no-fit sentinel is outside the i32 range.
            i32::try_from(layout_binding::next_offset(offset, size)).ok()
        },
        product_size: |end| {
            count::<REPORT_CALLS>();
            layout_binding::product_size(end)
        },
        enum_size: |size, end| {
            count::<REPORT_CALLS>();
            layout_binding::enum_size(size, end)
        },
        word_offset: |index| {
            count::<REPORT_CALLS>();
            layout_binding::word_offset(index)
        },
    }
}
