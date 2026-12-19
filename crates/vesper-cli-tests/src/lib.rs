//! The `vesper` command-line tests.
//! Everything is in `tests/`: each test runs the compiler named by
//! `$VESPER` as a process, by default the shipped compiler (Bazel's
//! `//:vesper_shipped`, the Stage 2-built Rust-free compiler).
//! `tests/support/mod.rs` finds the compiler.
