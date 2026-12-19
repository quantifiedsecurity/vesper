//! The Rust reference AEAD, X25519MLKEM768 KEM, and constant-time 16-byte tag
//! verification.
//!
//! Without `cfg(vesper_port)` the crate runs this engine directly; the
//! port-backed build compiles it only under `cfg(test)` as the oracle for
//! `src/differential.rs`. Bug fixes only.

#![allow(dead_code)]

pub mod aead;
pub mod kem;
pub mod secret;
