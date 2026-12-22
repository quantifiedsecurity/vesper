//! The Vesper libraries the suites in `tests/` compare with Rust peers.

extern crate vesper_crypto_sys;
extern crate vesper_warp_tls;

/// The binding of the TLS library, which `vesper-warp-tls` builds and checks.
#[path = "../../vesper-warp-tls/port/binding.rs"]
#[rustfmt::skip]
pub mod port;

include!(concat!(env!("OUT_DIR"), "/bindings.rs"));
