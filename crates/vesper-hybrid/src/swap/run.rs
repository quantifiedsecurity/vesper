// The `vesper run` evaluator (Stage 2 retirement, #1397; claim #2053), from
// `modules/run`, behind the Vesper driver's `Run` step
// (`driver/native.rs`). The Vesper machine runs every program; the Rust
// `Runtime` fallback is gone (#4211). A program the machine declines (an
// internal limit, reported by packages/vesper-run/src/lib.ves) is an error.

use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

#[rustfmt::skip]
#[allow(clippy::all)]
#[path = "../../port/run.rs"]
mod run_binding;

// The evaluator's encoder and decoder (#2053), shared with the root
// package's tests/self_host_run.rs.
#[path = "../../../../tests/common/run_words.rs"]
mod run_words;

// The word encoders read the shared ones through `super::`.
use super::{Registry, Swap, ir_words, pass};

/// Programs the Vesper machine evaluated.
static RUN_CALLS: AtomicU64 = AtomicU64::new(0);
/// Programs it declined, which fail the run.
static RUN_DECLINED: AtomicU64 = AtomicU64::new(0);

/// The flip-gate rows of this file's swaps (`swaps::on`).
pub(super) const SWAPS: &[Swap] = &[pass("run", "run", "#2053")];

/// The driver's hook, not a registry slot.
pub(super) fn register(_: &mut Registry) {}

pub(super) fn report() {
    eprintln!(
        "vesper-hybrid: run evaluated {} programs from Vesper ({} declined)",
        RUN_CALLS.load(Relaxed),
        RUN_DECLINED.load(Relaxed),
    );
}

/// `Runtime::run(entry, [])` with `fuel` and `optimize`, from Vesper: the
/// value's `Display` text, or the error. A program the machine declines is
/// an error naming the reason.
pub(crate) fn driver_run(
    world: &vesper::check::World,
    entry: &str,
    fuel: u64,
    optimize: bool,
) -> Result<String, String> {
    let declined = |why: String| {
        RUN_DECLINED.fetch_add(1, Relaxed);
        Err(format!(
            "the Vesper run evaluator declined this program: {why}"
        ))
    };
    // An optimizer error is the run's error.
    let program = run_words::program(world, optimize)?;
    let Some(input) = run_words::run_input(world, &program, entry, fuel) else {
        return declined("a type the check-data format cannot encode".into());
    };
    match run_words::decode(&run_binding::eval_words(&input)) {
        run_words::Answer::Value(text) => {
            RUN_CALLS.fetch_add(1, Relaxed);
            Ok(text)
        }
        run_words::Answer::Error(message) => {
            RUN_CALLS.fetch_add(1, Relaxed);
            Err(message)
        }
        run_words::Answer::Declined(why) => declined(why),
    }
}
