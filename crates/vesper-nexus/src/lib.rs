//! Vesper Nexus (design §30): multi-tenant WebAssembly component plugins
//! with generational WIT resource tables, deterministic fuel quanta and
//! zero-copy shared plugin rings.
//!
//! * [`table`]: the §30.5 O(1) generational WIT resource table with tenant
//!   tags and the Component Model `num_lends == 0` drop rule.
//! * `host`: a Wasmtime component host whose resource `blob` is backed
//!   by that table, plus fuel/epoch preemption under a [`fuel::QuantumScheduler`].
//! * `ring`: `SharedPluginRing`, padding-free wire records in a Wasm memory
//!   that guests read and transform in place, and the §30.3 two-tenant
//!   broker stream filter.
//! * `tenant_ring`: one ring, store and filter instance per tenant, for
//!   mutually distrusting tenants.
//! * [`pulse`]: a [`fuel::QuantumScheduler`] on SimPulse's seeded run queue.
//! * [`wit_gen`]: `.wit` worlds to Vesper capability traits and Rust host
//!   bindings.
//! * `wasmfx`: the WasmFX (stack-switching) probe and one lowered effect
//!   handler, available only where Wasmtime supports the proposal.
//!
//! The default `component-host` feature preserves the full Wasmtime API.
//! Build with `--no-default-features --features ring-host` for Wasmi-backed
//! core filters without the component host, guest fixtures or WasmFX probe.
//! Enabling both features selects Wasmi for rings and Wasmtime for components.
//! Low-level store and memory types and fuel units depend on the selected
//! engine. Both engines bound each start and filter call.
//!
//! Linear obligations here are host-library discipline (non-Clone,
//! `#[must_use]` owners with counted leaks), not an implementation of the
//! Vesper source typing rules for `Mode::Linear`.
#![deny(unsafe_code)]

#[rustfmt::skip]
#[allow(unsafe_code, missing_docs, dead_code)]
#[path = "../port/binding.rs"]
mod binding;
#[cfg(vesper_port)]
pub mod interpreter;

pub mod fuel;
#[cfg(feature = "component-host")]
pub mod guests;
#[cfg(feature = "component-host")]
pub mod host;
pub mod pulse;
#[cfg(any(feature = "ring-host", feature = "component-host"))]
pub mod ring;
#[cfg(any(feature = "ring-host", feature = "component-host"))]
mod ring_engine;
pub mod table;
#[cfg(any(feature = "ring-host", feature = "component-host"))]
pub mod tenant_ring;
#[cfg(feature = "component-host")]
pub mod wasmfx;
pub mod wit_gen;

pub use fuel::{FuelAccountant, FuelError, QuantumScheduler, RoundRobin, SliceEvent, TenantUsage};
#[cfg(feature = "component-host")]
pub use host::{
    Blob, CompiledComponent, DestroyReport, HOST_INTERFACE, NexusConfig, NexusEngine, PLUGIN_WIT,
    PluginError, PluginInstance, ScheduleError, ScheduledCall, ScheduledOutcome, ScheduledRun,
};
pub use pulse::{SimPulseFault, SimPulseScheduler};
pub use table::{TenantId, WitBorrow, WitHandle, WitOwn, WitResourceTable, WitTableError};
#[cfg(any(feature = "ring-host", feature = "component-host"))]
pub use tenant_ring::{TenantRingError, TenantRings};
pub use wit_gen::{WitBindings, WitGenError};
