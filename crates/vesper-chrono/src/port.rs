//! The generated binding of the Vesper package (`vesper/src/lib.ves`).

// Generated and committed, but kept outside src/ so formatters, which
// check every file under src/, never reflow it (see the porting recipe).
#[allow(unsafe_code, missing_docs, dead_code, clippy::all)]
#[rustfmt::skip]
#[path = "../port/binding.rs"]
pub(crate) mod vesper;

// The perf_event_open capture edge (`vesper-perf/<arch>/src/lib.ves`), one
// package per Linux architecture with the same binding.
#[cfg(vesper_perf)]
#[allow(unsafe_code, missing_docs, dead_code, clippy::all)]
#[rustfmt::skip]
#[path = "../port/perf_binding.rs"]
pub(crate) mod perf;
