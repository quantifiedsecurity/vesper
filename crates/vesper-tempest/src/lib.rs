#![doc = include_str!("../README.md")]
#![deny(unsafe_code)]

mod replica;
mod swarm;
mod transport;

pub use replica::serve;
pub use swarm::{Epoch, MAX_PREFIX_BYTES, Recovery, Report, run};
pub use transport::WORKER;

#[allow(unsafe_code)]
#[rustfmt::skip]
#[path = "../port/binding.rs"]
mod binding;
