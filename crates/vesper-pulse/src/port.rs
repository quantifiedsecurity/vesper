//! The generated binding of the Vesper port (`vesper/src/frames.ves`).

// Generated and committed, but kept outside src/ so formatters, which
// check every file under src/, never reflow it (see the porting recipe).
#[allow(unsafe_code, missing_docs, dead_code, clippy::all)]
#[rustfmt::skip]
#[path = "../port/binding.rs"]
pub(crate) mod vesper;

// The scheduler queues' binding (`vesper/src/scheduler.ves`), generated and
// committed like the frame stack's.
#[allow(unsafe_code, missing_docs, dead_code, clippy::all)]
#[rustfmt::skip]
#[path = "../port/scheduler_binding.rs"]
pub(crate) mod scheduler;

// The pool Rng's binding (`vesper/src/pool_rng.ves`), generated and committed
// like the others.
#[allow(unsafe_code, missing_docs, dead_code, clippy::all)]
#[rustfmt::skip]
#[path = "../port/pool_rng_binding.rs"]
pub(crate) mod pool_rng;
