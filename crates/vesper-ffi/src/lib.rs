//! Isolation domains (design §13.4). The rest of Vesper Bridge is the Vesper
//! package `@vesper/bridge`.
//!
//! `unsafe` is denied crate-wide. The one exception is the gated, commented
//! `isolation::hw` module (Linux x86_64 PKU, Linux AArch64 POE).
#![deny(unsafe_code)]

pub mod isolation;
