//! Differential and ABBA tests of the flipped aether modules (SH6 lane 14,
//! #1409) against their Rust references, which exist only under
//! `#[cfg(test)]`: hot sets, packed-ring capture, seccomp evaluation,
//! vsock, net and block devices and the MMIO register file. The ABBA
//! timings are ignored. Run them with
//!
//! ```text
//! RUSTFLAGS="-C target-cpu=native" cargo test --release -p vesper-aether \
//!     --lib port_reference_tests -- --ignored --nocapture
//! ```

mod abba_hotset;
mod abba_packed;
mod abba_seccomp;
mod block;
mod hotset;
mod mmio;
mod net;
mod packed;
mod seccomp;
mod vsock;
