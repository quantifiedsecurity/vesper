//! QUIC TLS 1.3 for Vesper Warp.
//!
//! The default `rustls-compat` feature keeps the installed rustls API.
//! Enable `vesper-endpoint` to use the Vesper protocol implementation
//! through the `endpoint` module. Disable default features to link only
//! the Vesper implementation and its crypto provider.

#![deny(unsafe_code)]

#[cfg(feature = "rustls-compat")]
mod compat;
#[cfg(feature = "rustls-compat")]
pub use compat::*;

#[cfg(feature = "vesper-endpoint")]
extern crate vesper_crypto_sys;

#[cfg(feature = "vesper-endpoint")]
#[allow(unsafe_code)]
#[rustfmt::skip]
#[path = "../port/binding.rs"]
mod binding;

/// Generated Vesper API and short names for common imported types.
#[cfg(feature = "vesper-endpoint")]
pub mod endpoint {
    pub use crate::binding::*;
    pub use crate::binding::{
        vesper__warp_2crypto__Cipher as Cipher, vesper__warp_2tls__channel__Channel as Channel,
        vesper__warp_2tls__channel__Progress as Progress,
        vesper__warp_2tls__update__OneRtt as DataKeys,
    };
}
