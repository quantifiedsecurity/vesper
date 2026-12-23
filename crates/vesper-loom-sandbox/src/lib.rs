//! The foreign-call host behind `vesper-wasi-host`: a `wasm32-wasip2`
//! component reaches the native libraries it names through the
//! `vesper:run/foreign` interface (`wit/run-foreign`). [`foreign`] implements
//! it, with its buffer and path logic in the Vesper package
//! `@vesper/loom-sandbox` (`vesper/`).
//!
//! The Loom sandbox that runs build steps and Forge macros is the Vesper
//! package `@vesper/loom-host` (`packages/vesper-loom-host`).

#[cfg(vesper_port)]
#[rustfmt::skip]
#[allow(unsafe_code, missing_docs, dead_code)]
#[path = "../port/binding.rs"]
mod binding;

pub mod foreign;
