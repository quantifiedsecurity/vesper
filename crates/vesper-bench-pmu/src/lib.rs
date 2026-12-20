//! Real current-thread hardware-event observations, never a clock fallback.
//!
//! Three providers, each producing the same nonforgeable [`CounterDelta`]:
//!
//! * [`PerfGroup`]: Linux group-read syscalls on little-endian 64-bit
//!   x86_64/aarch64 (`linux.perf_event_open.group_read`).
//! * [`RdpmcCounters`]: Linux user-space counter reads through the perf mmap
//!   metadata page, with no syscall per window (`linux.perf_event_mmap.rdpmc`):
//!   `RDPMC` on x86_64, `PMCCNTR_EL0`/`PMEVCNTR<n>_EL0` under
//!   `perf_user_access` on AArch64.
//!
//! [`PerfEventSet`] adds L1D/LLC read misses, branch mispredictions,
//! reference cycles, SIMD operations and Top-Down slots where the kernel or
//! sysfs exposes them ([`events`]); [`AllocationObserver`] reads the
//! [`CountingAllocator`] around each window.
//! * [`KpcCounters`]: macOS AArch64 fixed thread counters through the private
//!   kperf framework, loaded with `dlopen`; requires root (`macos.kperf.kpc`).
//!
//! Every provider reports a typed [`Unavailable`] instead of a count when the
//! host cannot supply real counters, and [`host_pmu_status`] explains why on
//! Linux (no `cpu` PMU device, `perf_event_paranoid`). Counts exclude
//! kernel/hypervisor execution. They include observer boundary work; they are
//! not calibrated body-only costs. No affinity, sysctl or privilege settings
//! are changed.
//!
//! Group-read counts are cumulative kernel u64 accounting. RDPMC counts are the
//! kernel's `offset + sign_extend(pmc, pmc_width)` formula, read under the
//! page's sequence lock. A delta requires monotonic values and a fully
//! scheduled interval. No multiplex scaling is performed. Availability alone
//! proves no performance, compiler, allocation or SIMD property. Tokens and
//! counters cannot cross threads; OS process/thread checks additionally reject
//! use after fork.
//!
//! Thread ownership is enforced by the Rust API as well as OS identity checks:
//! ```compile_fail
//! fn require_send<T: Send>() {}
//! require_send::<vesper_bench_pmu::PerfGroup>();
//! ```
//! ```compile_fail
//! fn require_send<T: Send>() {}
//! require_send::<vesper_bench_pmu::Snapshot>();
//! ```
//! ```compile_fail
//! fn require_send<T: Send>() {}
//! require_send::<vesper_bench_pmu::CounterDelta>();
//! ```
//! ```compile_fail
//! fn require_send<T: Send>() {}
//! require_send::<vesper_bench_pmu::RdpmcCounters>();
//! ```
//! ```compile_fail
//! fn require_send<T: Send>() {}
//! require_send::<vesper_bench_pmu::KpcCounters>();
//! ```
#![cfg_attr(
    not(any(
        all(
            target_os = "linux",
            target_pointer_width = "64",
            target_endian = "little",
            any(target_arch = "x86_64", target_arch = "aarch64")
        ),
        all(target_os = "macos", target_arch = "aarch64")
    )),
    deny(unsafe_code)
)]

use std::{fmt, marker::PhantomData, rc::Rc};

pub mod alloc;
pub mod events;
#[cfg(any(
    all(test, vesper_port),
    all(
        target_os = "linux",
        target_pointer_width = "64",
        target_endian = "little",
        any(target_arch = "x86_64", target_arch = "aarch64")
    ),
    all(target_os = "macos", target_arch = "aarch64")
))]
mod session;

#[cfg(vesper_port)]
#[rustfmt::skip]
#[allow(unsafe_code, missing_docs, dead_code)]
#[path = "../port/binding.rs"]
mod binding;
pub use alloc::{
    AllocationCounts, AllocationDelta, AllocationObserver, CountingAllocator,
    counting_allocator_installed,
};
pub use events::HardwareEvent;

/// Structured failure; no fabricated zero count is substituted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnavailableReason {
    UnsupportedPlatform,
    PermissionDenied,
    OsError,
    InvalidRead,
    InvalidMetadata,
    WrongProcessOrThread,
    InvalidState,
    ForeignOrStaleToken,
    Exhausted,
    CounterRegression,
    NotFullyScheduled,
    NoEvents,
    /// The kernel has no hardware PMU for these events (ENOENT/ENODEV/EOPNOTSUPP).
    NoHardwarePmu,
    /// The perf mmap page does not grant user-space RDPMC (`cap_user_rdpmc`).
    RdpmcNotPermitted,
    /// The event is not on a hardware counter at read time (page index 0).
    NotScheduled,
    /// The page sequence lock kept changing; no consistent read.
    Contended,
    /// The kperf framework or one of its symbols could not be loaded.
    LibraryMissing,
    /// [`CountingAllocator`] is not this process's global allocator.
    AllocatorNotInstalled,
    /// The OS exposes no encoding for this event on this PMU (no generic
    /// perf event and no sysfs alias).
    EventNotExposed,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unavailable {
    pub reason: UnavailableReason,
    pub operation: &'static str,
    pub os_error: Option<i32>,
}
impl Unavailable {
    fn new(reason: UnavailableReason, operation: &'static str) -> Self {
        Self {
            reason,
            operation,
            os_error: None,
        }
    }
}
impl fmt::Display for Unavailable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "PMU unavailable: {:?} at {}",
            self.reason, self.operation
        )?;
        if let Some(errno) = self.os_error {
            write!(f, " (OS error {errno})")?;
        }
        Ok(())
    }
}
impl std::error::Error for Unavailable {}

/// Every provider reads the same pair of fixed events, cycles then
/// instructions; these index that pair (and each provider's per-event arrays).
const COUNTER_PAIR: usize = 2;
const CYCLES_SLOT: usize = 0;
const INSTRUCTIONS_SLOT: usize = 1;

/// Which mechanism produced a [`CounterDelta`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Provider {
    LinuxGroupRead,
    LinuxRdpmc,
    MacosKpc,
}
impl Provider {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::LinuxGroupRead => "linux.perf_event_open.group_read",
            Self::LinuxRdpmc => "linux.perf_event_mmap.rdpmc",
            Self::MacosKpc => "macos.kperf.kpc",
        }
    }
}

/// Provider-produced, nonforgeable raw hardware-event delta. No public constructor.
#[derive(Debug)]
pub struct CounterDelta {
    provider: Provider,
    cycles: u64,
    instructions: u64,
    enabled: u64,
    running: u64,
    _thread_bound: PhantomData<Rc<()>>,
}
impl CounterDelta {
    pub fn cycles(&self) -> u64 {
        self.cycles
    }
    pub fn instructions(&self) -> u64 {
        self.instructions
    }
    /// Group read: kernel enabled time. RDPMC and kpc: the observer's
    /// `Instant` interval between its two reads (equal to running time once
    /// the provider has verified the event stayed scheduled).
    pub fn enabled_nanos(&self) -> u64 {
        self.enabled
    }
    pub fn running_nanos(&self) -> u64 {
        self.running
    }
    pub fn provider(&self) -> &'static str {
        self.provider.as_str()
    }
    pub fn provider_kind(&self) -> Provider {
        self.provider
    }
    pub fn unit(&self) -> &'static str {
        "hardware events"
    }
}

#[cfg(all(
    target_os = "linux",
    target_pointer_width = "64",
    target_endian = "little",
    any(target_arch = "x86_64", target_arch = "aarch64")
))]
mod linux;
#[cfg(all(
    target_os = "linux",
    target_pointer_width = "64",
    target_endian = "little",
    any(target_arch = "x86_64", target_arch = "aarch64")
))]
pub use linux::{EventSetToken, PerfEventSet, PerfGroup, Snapshot};

/// Per-window extended event counts, one entry per requested event, each a
/// real delta or the reason it is unavailable. Zero is a valid count here
/// (for example no LLC misses); unavailability is never a zero.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EventDelta {
    pub values: Vec<(HardwareEvent, Result<u64, Unavailable>)>,
}
impl EventDelta {
    pub fn get(&self, event: HardwareEvent) -> Option<&Result<u64, Unavailable>> {
        self.values
            .iter()
            .find(|(e, _)| *e == event)
            .map(|(_, r)| r)
    }
}

#[cfg(not(all(
    target_os = "linux",
    target_pointer_width = "64",
    target_endian = "little",
    any(target_arch = "x86_64", target_arch = "aarch64")
)))]
mod unsupported {
    use super::*;
    use vesper_bench::{Invocation, WindowCompletion, WindowObserver};
    pub struct PerfGroup {
        _thread_bound: PhantomData<Rc<()>>,
    }
    pub struct Snapshot {
        _thread_bound: PhantomData<Rc<()>>,
    }
    impl PerfGroup {
        pub fn open() -> Result<Self, Unavailable> {
            Err(Unavailable::new(
                UnavailableReason::UnsupportedPlatform,
                "perf_event_open",
            ))
        }
    }
    /// Extended events need Linux perf_event_open.
    pub struct PerfEventSet {
        _thread_bound: PhantomData<Rc<()>>,
    }
    pub struct EventSetToken {
        _thread_bound: PhantomData<Rc<()>>,
    }
    impl PerfEventSet {
        pub fn open(_: &[HardwareEvent]) -> Result<Self, Unavailable> {
            Err(Unavailable::new(
                UnavailableReason::UnsupportedPlatform,
                "perf_event_open (extended events)",
            ))
        }
        pub fn opened(&self) -> Vec<(HardwareEvent, String)> {
            Vec::new()
        }
        pub fn unavailable(&self) -> &[(HardwareEvent, Unavailable)] {
            &[]
        }
    }
    impl WindowObserver for PerfEventSet {
        type Token = EventSetToken;
        type Observation = EventDelta;
        type Error = Unavailable;
        fn before_window(&mut self, _: Invocation, _: usize) -> Result<EventSetToken, Unavailable> {
            Err(Unavailable::new(
                UnavailableReason::UnsupportedPlatform,
                "before_window",
            ))
        }
        fn after_window(
            &mut self,
            _: EventSetToken,
            _: WindowCompletion,
        ) -> Result<EventDelta, Unavailable> {
            Err(Unavailable::new(
                UnavailableReason::UnsupportedPlatform,
                "after_window",
            ))
        }
    }
    impl WindowObserver for PerfGroup {
        type Token = Snapshot;
        type Observation = CounterDelta;
        type Error = Unavailable;
        fn before_window(&mut self, _: Invocation, _: usize) -> Result<Snapshot, Unavailable> {
            Err(Unavailable::new(
                UnavailableReason::UnsupportedPlatform,
                "before_window",
            ))
        }
        fn after_window(
            &mut self,
            _: Snapshot,
            _: WindowCompletion,
        ) -> Result<CounterDelta, Unavailable> {
            Err(Unavailable::new(
                UnavailableReason::UnsupportedPlatform,
                "after_window",
            ))
        }
    }
}
#[cfg(not(all(
    target_os = "linux",
    target_pointer_width = "64",
    target_endian = "little",
    any(target_arch = "x86_64", target_arch = "aarch64")
)))]
pub use unsupported::{EventSetToken, PerfEventSet, PerfGroup, Snapshot};

#[cfg(not(vesper_port))]
use rust_checked_delta as checked_delta;

#[cfg(vesper_port)]
const OK: u32 = 0;
#[cfg(vesper_port)]
const UNSCHEDULED: u32 = 6;
#[cfg(vesper_port)]
const REGRESSION: u32 = 7;
#[cfg(vesper_port)]
const NO_EVENTS: u32 = 8;

#[cfg(vesper_port)]
fn checked_delta(
    provider: Provider,
    before: [u64; COUNTER_PAIR],
    after: [u64; COUNTER_PAIR],
    nanos: u64,
) -> Result<CounterDelta, Unavailable> {
    let delta = binding::pmu_checked_delta(
        before[CYCLES_SLOT],
        before[INSTRUCTIONS_SLOT],
        after[CYCLES_SLOT],
        after[INSTRUCTIONS_SLOT],
        nanos,
    )
    .to_value();
    let (reason, operation) = match delta.status {
        OK => {
            return Ok(CounterDelta {
                provider,
                cycles: delta.cycles,
                instructions: delta.instructions,
                enabled: delta.nanos,
                running: delta.nanos,
                _thread_bound: PhantomData,
            });
        }
        REGRESSION => (UnavailableReason::CounterRegression, "counter delta"),
        UNSCHEDULED => (UnavailableReason::NotFullyScheduled, "window interval"),
        NO_EVENTS => (UnavailableReason::NoEvents, "window hardware events"),
        _ => (UnavailableReason::InvalidMetadata, "counter delta"),
    };
    Err(Unavailable::new(reason, operation))
}

#[cfg(any(test, not(vesper_port)))]
// Used by the RDPMC and kpc providers; neither exists on other targets.
#[cfg_attr(
    not(any(
        all(
            target_os = "linux",
            target_pointer_width = "64",
            target_endian = "little",
            any(target_arch = "x86_64", target_arch = "aarch64")
        ),
        all(target_os = "macos", target_arch = "aarch64")
    )),
    allow(dead_code)
)]
fn rust_checked_delta(
    provider: Provider,
    before: [u64; COUNTER_PAIR],
    after: [u64; COUNTER_PAIR],
    nanos: u64,
) -> Result<CounterDelta, Unavailable> {
    let sub = |a: u64, b: u64| {
        a.checked_sub(b)
            .ok_or_else(|| Unavailable::new(UnavailableReason::CounterRegression, "counter delta"))
    };
    let cycles = sub(after[CYCLES_SLOT], before[CYCLES_SLOT])?;
    let instructions = sub(after[INSTRUCTIONS_SLOT], before[INSTRUCTIONS_SLOT])?;
    if nanos == 0 {
        return Err(Unavailable::new(
            UnavailableReason::NotFullyScheduled,
            "window interval",
        ));
    }
    if cycles == 0 || instructions == 0 {
        return Err(Unavailable::new(
            UnavailableReason::NoEvents,
            "window hardware events",
        ));
    }
    Ok(CounterDelta {
        provider,
        cycles,
        instructions,
        enabled: nanos,
        running: nanos,
        _thread_bound: PhantomData,
    })
}

/// Why a host can or cannot provide hardware counters, as far as can be read
/// without opening events. Linux reads `/proc/sys/kernel/perf_event_paranoid`
/// and checks for a `cpu` (or `armv8_pmuv3*`) device under
/// `/sys/bus/event_source/devices`; other hosts report `None`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostPmuStatus {
    pub perf_event_paranoid: Option<i32>,
    pub cpu_pmu_device: Option<bool>,
    /// `/sys/bus/event_source/devices/cpu/rdpmc`, when present (1 or 2 allow RDPMC).
    pub rdpmc_sysfs: Option<i32>,
    /// AArch64 `/proc/sys/kernel/perf_user_access` (1 allows EL0 counter reads).
    pub perf_user_access: Option<i32>,
}
pub fn host_pmu_status() -> HostPmuStatus {
    #[cfg(target_os = "linux")]
    {
        let read = |path: &std::path::Path| {
            std::fs::read_to_string(path)
                .ok()
                .and_then(|s| s.trim().parse::<i32>().ok())
        };
        let root = std::path::Path::new(events::EVENT_SOURCE_DEVICES);
        let devices = std::fs::read_dir(root).ok();
        let cpu = devices.map(|entries| {
            entries.flatten().any(|e| {
                let name = e.file_name();
                events::is_core_pmu(&name.to_string_lossy())
            })
        });
        HostPmuStatus {
            perf_event_paranoid: read("/proc/sys/kernel/perf_event_paranoid".as_ref()),
            cpu_pmu_device: cpu,
            rdpmc_sysfs: read(&root.join(events::CPU_PMU).join("rdpmc")),
            perf_user_access: read("/proc/sys/kernel/perf_user_access".as_ref()),
        }
    }
    #[cfg(not(target_os = "linux"))]
    {
        HostPmuStatus {
            perf_event_paranoid: None,
            cpu_pmu_device: None,
            rdpmc_sysfs: None,
            perf_user_access: None,
        }
    }
}

#[cfg(all(
    target_os = "linux",
    target_pointer_width = "64",
    target_endian = "little",
    any(target_arch = "x86_64", target_arch = "aarch64")
))]
mod rdpmc;
#[cfg(all(
    target_os = "linux",
    target_pointer_width = "64",
    target_endian = "little",
    any(target_arch = "x86_64", target_arch = "aarch64")
))]
pub use rdpmc::{RdpmcCounters, RdpmcSnapshot};

#[cfg(not(all(
    target_os = "linux",
    target_pointer_width = "64",
    target_endian = "little",
    any(target_arch = "x86_64", target_arch = "aarch64")
)))]
mod rdpmc_unsupported {
    use super::*;
    use vesper_bench::{Invocation, WindowCompletion, WindowObserver};
    /// User-space counter reads are implemented for Linux x86_64 (RDPMC)
    /// and Linux AArch64 (`perf_user_access`) only.
    pub struct RdpmcCounters {
        _thread_bound: PhantomData<Rc<()>>,
    }
    pub struct RdpmcSnapshot {
        _thread_bound: PhantomData<Rc<()>>,
    }
    impl RdpmcCounters {
        pub fn open() -> Result<Self, Unavailable> {
            Err(Unavailable::new(
                UnavailableReason::UnsupportedPlatform,
                "rdpmc",
            ))
        }
    }
    impl WindowObserver for RdpmcCounters {
        type Token = RdpmcSnapshot;
        type Observation = CounterDelta;
        type Error = Unavailable;
        fn before_window(&mut self, _: Invocation, _: usize) -> Result<RdpmcSnapshot, Unavailable> {
            Err(Unavailable::new(
                UnavailableReason::UnsupportedPlatform,
                "rdpmc",
            ))
        }
        fn after_window(
            &mut self,
            _: RdpmcSnapshot,
            _: WindowCompletion,
        ) -> Result<CounterDelta, Unavailable> {
            Err(Unavailable::new(
                UnavailableReason::UnsupportedPlatform,
                "rdpmc",
            ))
        }
    }
}
#[cfg(not(all(
    target_os = "linux",
    target_pointer_width = "64",
    target_endian = "little",
    any(target_arch = "x86_64", target_arch = "aarch64")
)))]
pub use rdpmc_unsupported::{RdpmcCounters, RdpmcSnapshot};

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
mod kpc;
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
pub use kpc::{KpcCounters, KpcSnapshot};

#[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
mod kpc_unsupported {
    use super::*;
    use vesper_bench::{Invocation, WindowCompletion, WindowObserver};
    /// kpc is implemented for macOS AArch64 only.
    pub struct KpcCounters {
        _thread_bound: PhantomData<Rc<()>>,
    }
    pub struct KpcSnapshot {
        _thread_bound: PhantomData<Rc<()>>,
    }
    impl KpcCounters {
        pub fn open() -> Result<Self, Unavailable> {
            Err(Unavailable::new(
                UnavailableReason::UnsupportedPlatform,
                "kpc",
            ))
        }
    }
    impl WindowObserver for KpcCounters {
        type Token = KpcSnapshot;
        type Observation = CounterDelta;
        type Error = Unavailable;
        fn before_window(&mut self, _: Invocation, _: usize) -> Result<KpcSnapshot, Unavailable> {
            Err(Unavailable::new(
                UnavailableReason::UnsupportedPlatform,
                "kpc",
            ))
        }
        fn after_window(
            &mut self,
            _: KpcSnapshot,
            _: WindowCompletion,
        ) -> Result<CounterDelta, Unavailable> {
            Err(Unavailable::new(
                UnavailableReason::UnsupportedPlatform,
                "kpc",
            ))
        }
    }
}
#[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
pub use kpc_unsupported::{KpcCounters, KpcSnapshot};

#[cfg(test)]
mod delta_tests {
    use super::*;

    #[cfg(vesper_port)]
    mod windows {
        use super::*;
        const WRONG_OWNER: u32 = 1;
        const ACTIVE: u32 = 2;
        const EXHAUSTED: u32 = 3;
        const STALE: u32 = 4;
        const READ_FAILED: u32 = 5;
        const OWNER: u64 = 17;

        fn state(origin: u64, generation: u64) -> binding::repr::WindowState {
            binding::repr::WindowState::from_value(&binding::WindowState {
                origin,
                owner: OWNER,
                generation,
                active: false,
            })
        }

        #[test]
        fn window_boundaries_match_both_observers() {
            let values = [0, 1, 2, u64::MAX - 1, u64::MAX];
            let mut cases = 0;
            for provider in [Provider::LinuxRdpmc, Provider::MacosKpc] {
                let mut session = state(1, 0);
                for a in values {
                    for b in values {
                        for c in values {
                            for d in values {
                                for nanos in values {
                                    let token =
                                        binding::pmu_before(&mut session, OWNER, 0, true, a, b);
                                    assert_eq!(token.status.get(), OK);
                                    let got = binding::pmu_after(
                                        &mut session,
                                        &token,
                                        OWNER,
                                        nanos,
                                        true,
                                        true,
                                        c,
                                        d,
                                    )
                                    .to_value();
                                    let expected =
                                        rust_checked_delta(provider, [a, b], [c, d], nanos);
                                    let fields = |d: &CounterDelta| {
                                        (d.provider, d.cycles, d.instructions, d.enabled, d.running)
                                    };
                                    assert_eq!(
                                        checked_delta(provider, [a, b], [c, d], nanos)
                                            .as_ref()
                                            .map(fields),
                                        expected.as_ref().map(fields)
                                    );
                                    let want = match expected {
                                        Ok(delta) => (
                                            OK,
                                            delta.cycles(),
                                            delta.instructions(),
                                            delta.running_nanos(),
                                        ),
                                        Err(error) => (
                                            match error.reason {
                                                UnavailableReason::CounterRegression => REGRESSION,
                                                UnavailableReason::NotFullyScheduled => UNSCHEDULED,
                                                UnavailableReason::NoEvents => NO_EVENTS,
                                                other => {
                                                    panic!("unexpected reference error {other:?}")
                                                }
                                            },
                                            0,
                                            0,
                                            0,
                                        ),
                                    };
                                    assert_eq!(
                                        (got.status, got.cycles, got.instructions, got.nanos),
                                        want
                                    );
                                    let direct =
                                        binding::pmu_checked_delta(a, b, c, d, nanos).to_value();
                                    assert_eq!(
                                        (
                                            direct.status,
                                            direct.cycles,
                                            direct.instructions,
                                            direct.nanos
                                        ),
                                        want
                                    );
                                    assert!(!session.active.get());
                                    cases += 1;
                                }
                            }
                        }
                    }
                }
            }
            assert_eq!(cases, 6250);
            println!("\nflip-gate differential differences=0 cases={cases}");
        }

        #[test]
        #[ignore = "release ABBA timing, excludes hardware sampling"]
        fn abba_checked_delta() {
            use std::{hint::black_box, time::Instant};
            const ROUNDS: usize = 30;
            const SAMPLES: u64 = 500_000;
            const WARMUP: u64 = 10_000;
            const BEFORE: [u64; COUNTER_PAIR] = [100, 200];
            const AFTER: [u64; COUNTER_PAIR] = [130, 220];
            const NANOS: u64 = 50;
            fn arm<const VESPER: bool>(samples: u64) -> u128 {
                let start = Instant::now();
                for _ in 0..samples {
                    let (before, after, ns) = black_box((BEFORE, AFTER, NANOS));
                    let result = if VESPER {
                        let delta = binding::pmu_checked_delta(
                            before[CYCLES_SLOT],
                            before[INSTRUCTIONS_SLOT],
                            after[CYCLES_SLOT],
                            after[INSTRUCTIONS_SLOT],
                            ns,
                        )
                        .to_value();
                        assert_eq!(delta.status, OK);
                        (delta.cycles, delta.instructions, delta.nanos)
                    } else {
                        let delta =
                            rust_checked_delta(Provider::LinuxRdpmc, before, after, ns).unwrap();
                        (delta.cycles(), delta.instructions(), delta.running_nanos())
                    };
                    black_box(result);
                }
                start.elapsed().as_nanos()
            }
            arm::<true>(WARMUP);
            arm::<false>(WARMUP);
            let mut ratios = [0.0; ROUNDS];
            let mut pairs = Vec::with_capacity(ROUNDS);
            for ratio in &mut ratios {
                let rust_first = arm::<false>(SAMPLES);
                let vesper_first = arm::<true>(SAMPLES);
                let vesper = vesper_first + arm::<true>(SAMPLES);
                let rust = rust_first + arm::<false>(SAMPLES);
                pairs.push(format!("{rust}:{vesper}"));
                *ratio = vesper as f64 / rust as f64;
            }
            println!("\nflip-gate pairs checked_delta {}", pairs.join(" "));
            ratios.sort_by(f64::total_cmp);
            eprintln!(
                "checked_delta median {:.3}x, rounds {ratios:.3?}",
                ratios[ROUNDS / 2]
            );
        }

        #[test]
        fn hardware_preflight_refuses_busy_exhausted_and_rejected_tokens() {
            let mut session = state(1, u64::MAX - 1);
            assert_eq!(binding::pmu_begin_status(&session, OWNER + 1), WRONG_OWNER);
            assert_eq!(binding::pmu_begin_status(&session, OWNER), OK);
            let valid = binding::pmu_before(&mut session, OWNER, 10, true, 5, 6);
            assert_eq!(binding::pmu_begin_status(&session, OWNER), ACTIVE);
            // A failed begin can carry the very same origin and generation.
            let busy = binding::pmu_before(&mut session, OWNER, 11, true, 5, 6);
            assert_eq!(binding::pmu_end_status(&session, &busy, OWNER), STALE);
            assert_eq!(
                binding::pmu_end_status(&session, &valid, OWNER + 1),
                WRONG_OWNER
            );
            assert_eq!(binding::pmu_end_status(&session, &valid, OWNER), OK);
            let delta = binding::pmu_after(&mut session, &valid, OWNER, 12, true, true, 7, 8);
            assert_eq!(delta.status.get(), OK);
            assert_eq!(binding::pmu_begin_status(&session, OWNER), EXHAUSTED);
            assert_eq!(binding::pmu_end_status(&session, &valid, OWNER), STALE);
        }

        #[test]
        fn failed_reads_and_foreign_tokens_preserve_window_lifecycle() {
            let mut session = state(1, u64::MAX - 1);
            let mut other = state(2, u64::MAX - 1);
            let begin = |s: &mut _, readable| binding::pmu_before(s, OWNER, 10, readable, 1, 2);
            assert_eq!(begin(&mut session, false).status.get(), READ_FAILED);
            let token = begin(&mut session, true);
            let foreign = begin(&mut other, true);
            assert_eq!(begin(&mut session, true).status.get(), ACTIVE);
            let mut close = |t: &_, owner, readable| {
                binding::pmu_after(&mut session, t, owner, 12, readable, true, 2, 3)
                    .status
                    .get()
            };
            assert_eq!(close(&foreign, OWNER, true), STALE);
            assert_eq!(close(&token, OWNER + 1, true), WRONG_OWNER);
            assert_eq!(close(&token, OWNER, false), READ_FAILED);
            assert_eq!(close(&token, OWNER, true), STALE);
            assert_eq!(begin(&mut session, true).status.get(), EXHAUSTED);
            assert_eq!(
                binding::pmu_after(&mut other, &foreign, OWNER, 12, true, false, 2, 3)
                    .status
                    .get(),
                UNSCHEDULED
            );
        }
    }
    #[test]
    fn shared_delta_rejects_regression_empty_and_zero_interval() {
        let d = checked_delta(Provider::LinuxRdpmc, [10, 20], [110, 70], 5).unwrap();
        assert_eq!((d.cycles(), d.instructions()), (100, 50));
        assert_eq!((d.enabled_nanos(), d.running_nanos()), (5, 5));
        assert_eq!(d.provider(), "linux.perf_event_mmap.rdpmc");
        let reason = |r: Result<CounterDelta, Unavailable>| r.unwrap_err().reason;
        assert_eq!(
            reason(checked_delta(Provider::MacosKpc, [10, 20], [9, 70], 5)),
            UnavailableReason::CounterRegression
        );
        assert_eq!(
            reason(checked_delta(Provider::MacosKpc, [10, 20], [10, 70], 5)),
            UnavailableReason::NoEvents
        );
        assert_eq!(
            reason(checked_delta(Provider::MacosKpc, [10, 20], [11, 70], 0)),
            UnavailableReason::NotFullyScheduled
        );
    }
}
