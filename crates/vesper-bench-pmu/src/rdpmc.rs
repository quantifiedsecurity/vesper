//! User-space counter reads through the Linux perf mmap metadata page:
//! `RDPMC` on x86_64, and on AArch64 `PMCCNTR_EL0` (page index 32) or
//! `PMEVCNTR<index-1>_EL0` once `perf_user_access` grants EL0 access (the
//! events are opened with the `rdpmc` and `long` bits of `config1`).
//!
//! Two pinned, enabled, user-only events (cycles leading, instructions as a
//! member) are opened for the current thread, and the first page of each is
//! mapped read-only. A read follows the kernel's documented protocol for
//! `struct perf_event_mmap_page`: under the page's sequence lock, check
//! `cap_user_rdpmc` and a nonzero `index`, execute `RDPMC(index - 1)`,
//! sign-extend the value from `pmc_width` bits and add the kernel `offset`.
//! No syscall runs between the two reads of a window. Hosts without a hardware
//! PMU, or with RDPMC denied, report a typed [`Unavailable`].
use crate::linux::{
    ANY_CPU, Attr, CURRENT_THREAD, NO_GROUP, PERF_COUNT_HW_CPU_CYCLES, PERF_COUNT_HW_INSTRUCTIONS,
    PERF_FLAG_FD_CLOEXEC, event_id, identity, next_origin, os_error,
};
use crate::{
    COUNTER_PAIR, CYCLES_SLOT, CounterDelta, INSTRUCTIONS_SLOT, Provider, Unavailable,
    UnavailableReason, checked_delta,
};
use std::{
    marker::PhantomData,
    os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd},
    ptr::NonNull,
    rc::Rc,
    sync::atomic::{Ordering, compiler_fence},
    time::Instant,
};
use vesper_bench::{Invocation, WindowCompletion, WindowObserver};

// Field offsets in struct perf_event_mmap_page (include/uapi/linux/perf_event.h).
const LOCK: usize = 8;
const INDEX: usize = 12;
const OFFSET: usize = 16;
const TIME_ENABLED: usize = 24;
const TIME_RUNNING: usize = 32;
const CAPABILITIES: usize = 40;
const PMC_WIDTH: usize = 48;
#[cfg(any(test, not(vesper_port)))]
const CAP_USER_RDPMC: u64 = 1 << 2;
const MAX_RETRIES: usize = 1024;
#[cfg(any(test, not(vesper_port), target_arch = "aarch64"))]
/// arm_pmuv3 hardware number of `PMCCNTR_EL0`; the page reports it as 32
/// (`index` is the counter number plus one). `PMEVCNTR0..30_EL0` are 0..=30.
const ARMV8_PMU_CYCLE_IDX: u32 = 31;
/// Smallest Linux page size; the metadata fields above all lie inside it.
const MIN_PAGE_SIZE: libc::c_long = 4096;

/// Fields the read protocol needs. Implemented by the real mapping and, in
/// tests, by scripted pages.
pub(crate) trait Page {
    fn u32_at(&self, offset: usize) -> u32;
    fn u64_at(&self, offset: usize) -> u64;
    fn u16_at(&self, offset: usize) -> u16;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Reading {
    pub(crate) count: u64,
    pub(crate) time_enabled: u64,
    pub(crate) time_running: u64,
}

#[cfg(any(test, not(vesper_port)))]
pub(crate) fn sign_extend(raw: u64, width: u16) -> i64 {
    let shift = u64::BITS - u32::from(width);
    ((raw << shift) as i64) >> shift
}

#[cfg(any(test, not(vesper_port)))]
fn rust_page(
    caps: u64,
    index: u32,
    width: u16,
    arm: bool,
    offset: u64,
    read: impl FnOnce(u32) -> u64,
) -> Result<u64, UnavailableReason> {
    if caps & CAP_USER_RDPMC == 0 {
        Err(UnavailableReason::RdpmcNotPermitted)
    } else if index == 0 {
        Err(UnavailableReason::NotScheduled)
    } else if (arm && index > ARMV8_PMU_CYCLE_IDX + 1) || width == 0 || u32::from(width) > u64::BITS
    {
        Err(UnavailableReason::InvalidMetadata)
    } else {
        Ok(offset.wrapping_add(sign_extend(read(index - 1), width) as u64))
    }
}

#[cfg(vesper_port)]
fn vesper_page(
    caps: u64,
    index: u32,
    width: u16,
    arm: bool,
    offset: u64,
    read: impl FnOnce(u32) -> u64,
) -> Result<u64, UnavailableReason> {
    const NOT_PERMITTED: u32 = 1;
    const NOT_SCHEDULED: u32 = 2;
    match crate::binding::pmu_page_status(caps, index, width, arm) {
        0 => Ok(crate::binding::pmu_page_count(
            offset,
            read(index - 1),
            width,
        )),
        NOT_PERMITTED => Err(UnavailableReason::RdpmcNotPermitted),
        NOT_SCHEDULED => Err(UnavailableReason::NotScheduled),
        _ => Err(UnavailableReason::InvalidMetadata),
    }
}

#[cfg(not(vesper_port))]
use rust_page as sample_page;
#[cfg(vesper_port)]
use vesper_page as sample_page;

/// Low bit of `perf_event_mmap_page::lock` set while the kernel updates the page.
const LOCK_WRITING: u32 = 1;

/// The kernel's user-space read loop. `rdpmc` receives the hardware counter
/// number (`index - 1`) and must only be called once the page grants RDPMC.
pub(crate) fn read_page(
    page: &impl Page,
    mut rdpmc: impl FnMut(u32) -> u64,
) -> Result<Reading, Unavailable> {
    for _ in 0..MAX_RETRIES {
        let seq = page.u32_at(LOCK);
        compiler_fence(Ordering::SeqCst);
        if (seq & LOCK_WRITING) != 0 {
            continue;
        }
        let caps = page.u64_at(CAPABILITIES);
        let index = page.u32_at(INDEX);
        let width = page.u16_at(PMC_WIDTH);
        let offset = page.u64_at(OFFSET);
        let enabled = page.u64_at(TIME_ENABLED);
        let running = page.u64_at(TIME_RUNNING);
        let result = sample_page(
            caps,
            index,
            width,
            cfg!(target_arch = "aarch64"),
            offset,
            &mut rdpmc,
        )
        .map(|count| Reading {
            count,
            time_enabled: enabled,
            time_running: running,
        });
        compiler_fence(Ordering::SeqCst);
        if page.u32_at(LOCK) == seq {
            return result.map_err(|reason| Unavailable::new(reason, "rdpmc page"));
        }
    }
    Err(Unavailable::new(
        UnavailableReason::Contended,
        "rdpmc seqlock",
    ))
}

struct Mapping {
    base: NonNull<u8>,
    len: usize,
}
impl Page for Mapping {
    // SAFETY (all three): offsets are fixed, aligned fields inside the first
    // page, which stays mapped read-only until Drop; the kernel writes it
    // concurrently, hence volatile reads under the sequence lock.
    fn u32_at(&self, offset: usize) -> u32 {
        unsafe { self.base.as_ptr().add(offset).cast::<u32>().read_volatile() }
    }
    fn u64_at(&self, offset: usize) -> u64 {
        unsafe { self.base.as_ptr().add(offset).cast::<u64>().read_volatile() }
    }
    fn u16_at(&self, offset: usize) -> u16 {
        unsafe { self.base.as_ptr().add(offset).cast::<u16>().read_volatile() }
    }
}
impl Drop for Mapping {
    fn drop(&mut self) {
        // SAFETY: base/len are exactly the region returned by mmap.
        unsafe {
            libc::munmap(self.base.as_ptr().cast(), self.len);
        }
    }
}
fn map(fd: &OwnedFd) -> Result<Mapping, Unavailable> {
    // SAFETY: sysconf has no pointer arguments.
    let len = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
    if len < MIN_PAGE_SIZE {
        return Err(Unavailable::new(UnavailableReason::OsError, "page size"));
    }
    let len = len as usize;
    // SAFETY: a fresh read-only shared mapping of the event's metadata page.
    let base = unsafe {
        libc::mmap(
            std::ptr::null_mut(),
            len,
            libc::PROT_READ,
            libc::MAP_SHARED,
            fd.as_raw_fd(),
            0,
        )
    };
    if base == libc::MAP_FAILED {
        return Err(os_error("perf mmap"));
    }
    NonNull::new(base.cast::<u8>())
        .map(|base| Mapping { base, len })
        .ok_or_else(|| Unavailable::new(UnavailableReason::OsError, "perf mmap"))
}

pub(super) fn rdpmc_attr_vesper(config: u64, leader: Option<RawFd>) -> Attr {
    crate::binding::pmu_rdpmc_attr(config, USER_ACCESS_CONFIG1, leader.is_none()).into()
}

#[cfg(test)]
pub(super) fn rdpmc_attr(config: u64, leader: Option<RawFd>) -> Attr {
    use crate::linux::reference_flags::{ATTR_EXCLUDE_HV, ATTR_EXCLUDE_KERNEL, ATTR_PINNED};
    use std::mem;
    Attr {
        size: mem::size_of::<Attr>() as u32,
        config,
        // exclude_kernel, exclude_hv; the leader is pinned so the group stays
        // on hardware counters or reports an error state, never multiplexes.
        flags: ATTR_EXCLUDE_KERNEL
            | ATTR_EXCLUDE_HV
            | if leader.is_none() { ATTR_PINNED } else { 0 },
        bp_addr: USER_ACCESS_CONFIG1,
        ..Attr::default()
    }
}

fn open(config: u64, leader: Option<RawFd>) -> Result<OwnedFd, Unavailable> {
    let attr = rdpmc_attr_vesper(config, leader);
    // SAFETY: as in the group-read provider: initialized v0 attr, current
    // task on any CPU, owned live leader FD, PERF_FLAG_FD_CLOEXEC.
    let fd = unsafe {
        libc::syscall(
            libc::SYS_perf_event_open,
            &attr as *const Attr,
            CURRENT_THREAD,
            ANY_CPU,
            leader.unwrap_or(NO_GROUP),
            PERF_FLAG_FD_CLOEXEC,
        )
    };
    if fd < 0 {
        let mut error = os_error("perf_event_open");
        // The kernel's answer when no PMU driver backs PERF_TYPE_HARDWARE.
        // (The group-read provider keeps reporting these as OsError.)
        if matches!(
            error.os_error,
            Some(libc::ENOENT | libc::ENODEV | libc::EOPNOTSUPP)
        ) {
            error.reason = UnavailableReason::NoHardwarePmu;
        }
        return Err(error);
    }
    // SAFETY: successful syscall returned a fresh, uniquely owned FD.
    Ok(unsafe { OwnedFd::from_raw_fd(fd as RawFd) })
}

/// `config1` (the v0 `bp_addr` union member): none on x86_64; on AArch64 the
/// arm_pmuv3 format bits `long` (config1:0) and `rdpmc` (config1:1).
#[cfg(target_arch = "x86_64")]
const USER_ACCESS_CONFIG1: u64 = 0;
#[cfg(target_arch = "aarch64")]
const USER_ACCESS_CONFIG1: u64 = CONFIG1_LONG | CONFIG1_RDPMC;
#[cfg(target_arch = "aarch64")]
const CONFIG1_LONG: u64 = 1;
#[cfg(target_arch = "aarch64")]
const CONFIG1_RDPMC: u64 = 1 << 1;

#[cfg(target_arch = "x86_64")]
fn rdpmc(counter: u32) -> u64 {
    let (lo, hi): (u32, u32);
    // RDPMC is not serializing. LFENCE before it waits for earlier
    // instructions to complete locally; LFENCE after it keeps later
    // instructions from starting before the read, so window boundaries do
    // not drift into or out of the measured body.
    // SAFETY: only reached after the kernel page granted cap_user_rdpmc with a
    // nonzero index for an event of this thread, so CR4.PCE permits RDPMC.
    unsafe {
        std::arch::asm!(
            "lfence",
            "rdpmc",
            "lfence",
            in("ecx") counter,
            out("eax") lo,
            out("edx") hi,
            options(nostack, preserves_flags)
        );
    }
    (u64::from(hi) << u32::BITS) | u64::from(lo)
}

/// AArch64 counter number `index - 1`: 31 is the cycle counter.
#[cfg(target_arch = "aarch64")]
fn rdpmc(counter: u32) -> u64 {
    macro_rules! event_counter {
        ($($n:literal),*) => {
            match counter {
                $($n => {
                    let value: u64;
                    // SAFETY: as for PMCCNTR_EL0 below; the kernel's page
                    // named this event counter for an event of this thread.
                    unsafe {
                        std::arch::asm!(
                            "isb",
                            concat!("mrs {v}, pmevcntr", $n, "_el0"),
                            "isb",
                            v = out(reg) value,
                            options(nostack, preserves_flags)
                        );
                    }
                    value
                })*
                // read_page rejects page indices above 32 before calling.
                _ => unreachable!("AArch64 counter index validated by read_page"),
            }
        };
    }
    if counter == ARMV8_PMU_CYCLE_IDX {
        let value: u64;
        // ISB before and after keeps the read from drifting across the
        // window boundary, like LFENCE around RDPMC.
        // SAFETY: only reached after the kernel page granted cap_user_rdpmc
        // with a nonzero index for an event of this thread, which happens
        // only when perf_user_access set PMUSERENR_EL0 for this task.
        unsafe {
            std::arch::asm!(
                "isb",
                "mrs {v}, pmccntr_el0",
                "isb",
                v = out(reg) value,
                options(nostack, preserves_flags)
            );
        }
        value
    } else {
        event_counter!(
            0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23,
            24, 25, 26, 27, 28, 29, 30
        )
    }
}

/// Current-thread cycles and instructions read with RDPMC. Not Send/Sync.
pub struct RdpmcCounters {
    // Mappings drop (unmap) before the FDs close.
    pages: [Mapping; COUNTER_PAIR],
    _fds: [OwnedFd; COUNTER_PAIR],
    session: crate::session::Session,
    _thread_bound: PhantomData<Rc<()>>,
}
/// Authority for one window; neither Clone nor publicly minted.
pub struct RdpmcSnapshot {
    ticket: crate::session::Ticket,
    start: Instant,
    _thread_bound: PhantomData<Rc<()>>,
}

fn current_owner() -> u64 {
    let (process, thread) = identity();
    (u64::from(process as u32) << u32::BITS) | u64::from(thread as u32)
}

impl RdpmcCounters {
    /// Opens the events and verifies one real RDPMC read of each.
    pub fn open() -> Result<Self, Unavailable> {
        let origin = next_origin()?;
        let leader = open(PERF_COUNT_HW_CPU_CYCLES, None)?;
        let member = open(PERF_COUNT_HW_INSTRUCTIONS, Some(leader.as_raw_fd()))?;
        let ids = [event_id(&leader)?, event_id(&member)?];
        if ids[CYCLES_SLOT] == ids[INSTRUCTIONS_SLOT] {
            return Err(Unavailable::new(
                UnavailableReason::InvalidMetadata,
                "duplicate event IDs",
            ));
        }
        let pages = [map(&leader)?, map(&member)?];
        let counters = Self {
            pages,
            _fds: [leader, member],
            session: crate::session::Session::new(origin, current_owner()),
            _thread_bound: PhantomData,
        };
        Self::read(&counters.pages)?;
        Ok(counters)
    }
    fn read(pages: &[Mapping; COUNTER_PAIR]) -> Result<[Reading; COUNTER_PAIR], Unavailable> {
        Ok([
            read_page(&pages[CYCLES_SLOT], rdpmc)?,
            read_page(&pages[INSTRUCTIONS_SLOT], rdpmc)?,
        ])
    }
}

/// The pinned group must never have been descheduled while enabled.
fn fully_scheduled(readings: &[Reading; COUNTER_PAIR]) -> Result<(), Unavailable> {
    if readings.iter().any(|r| r.time_enabled != r.time_running) {
        return Err(Unavailable::new(
            UnavailableReason::NotFullyScheduled,
            "rdpmc enabled/running",
        ));
    }
    Ok(())
}

impl WindowObserver for RdpmcCounters {
    type Token = RdpmcSnapshot;
    type Observation = CounterDelta;
    type Error = Unavailable;
    fn before_window(&mut self, _: Invocation, _: usize) -> Result<RdpmcSnapshot, Unavailable> {
        let (start, ticket) =
            self.session
                .begin(current_owner(), "owning process/thread", || {
                    let start = Instant::now();
                    let readings = Self::read(&self.pages)?;
                    Ok((
                        start,
                        [
                            readings[CYCLES_SLOT].count,
                            readings[INSTRUCTIONS_SLOT].count,
                        ],
                    ))
                })?;
        Ok(RdpmcSnapshot {
            ticket,
            start,
            _thread_bound: PhantomData,
        })
    }
    fn after_window(
        &mut self,
        token: RdpmcSnapshot,
        _: WindowCompletion,
    ) -> Result<CounterDelta, Unavailable> {
        self.session.take(Some(current_owner()), &token.ticket)?;
        let readings = Self::read(&self.pages)?;
        let nanos = u64::try_from(token.start.elapsed().as_nanos()).unwrap_or(u64::MAX);
        fully_scheduled(&readings)?;
        checked_delta(
            Provider::LinuxRdpmc,
            token.ticket.counts,
            [
                readings[CYCLES_SLOT].count,
                readings[INSTRUCTIONS_SLOT].count,
            ],
            nanos,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[cfg(vesper_port)]
    #[test]
    fn page_policy_matches_rust() {
        let mut cases = 0;
        for arm in [false, true] {
            for caps in [0, CAP_USER_RDPMC, !CAP_USER_RDPMC, u64::MAX] {
                for index in [0, 1, 31, 32, 33, u32::MAX] {
                    for width in (0..=65).chain([u16::MAX]) {
                        for offset in [0, 1, i64::MAX as u64, u64::MAX] {
                            for raw in [
                                0,
                                1,
                                1u64 << width.saturating_sub(1).min(63),
                                0xdead_beef_1357_2468,
                                u64::MAX,
                            ] {
                                let mut expected = None;
                                let mut actual = None;
                                let want = rust_page(caps, index, width, arm, offset, |i| {
                                    expected = Some(i);
                                    raw
                                });
                                let got = vesper_page(caps, index, width, arm, offset, |i| {
                                    actual = Some(i);
                                    raw
                                });
                                assert_eq!(
                                    (got, actual),
                                    (want, expected),
                                    "arm={arm} caps={caps} index={index} width={width} offset={offset} raw={raw}"
                                );
                                cases += 1;
                            }
                        }
                    }
                }
            }
        }
        assert_eq!(cases, 64320);
        println!("\nflip-gate differential differences=0 cases={cases}");
    }

    #[cfg(vesper_port)]
    #[test]
    #[ignore = "release ABBA timing excluding volatile reads and hardware instructions"]
    fn abba_page_policy() {
        use std::hint::black_box;
        const ROUNDS: usize = 30;
        const SAMPLES: u64 = 500_000;
        fn arm<const VESPER: bool>(samples: u64) -> u128 {
            let start = Instant::now();
            for n in 0..samples {
                let (caps, index, width, arch, offset) =
                    black_box((CAP_USER_RDPMC, 1, 48, false, n));
                let read = |i| black_box(n + u64::from(i));
                let count = if VESPER {
                    vesper_page(caps, index, width, arch, offset, read)
                } else {
                    rust_page(caps, index, width, arch, offset, read)
                };
                black_box(count.unwrap());
            }
            start.elapsed().as_nanos()
        }
        const WARMUP: u64 = 10_000;
        arm::<false>(WARMUP);
        arm::<true>(WARMUP);
        let mut pairs = Vec::new();
        for _ in 0..ROUNDS {
            let a = arm::<false>(SAMPLES);
            let b = arm::<true>(SAMPLES);
            let c = arm::<true>(SAMPLES);
            let d = arm::<false>(SAMPLES);
            pairs.push(format!("{}:{}", a + d, b + c));
        }
        println!("\nflip-gate pairs page_policy {}", pairs.join(" "));
    }

    /// A page whose lock advances on a scripted number of reads.
    struct Scripted {
        words: [u8; 64],
        lock_reads: Cell<u32>,
        bump_lock_until: u32,
    }
    impl Scripted {
        fn new(index: u32, offset: i64, caps: u64, width: u16) -> Self {
            let mut words = [0u8; 64];
            words[INDEX..INDEX + 4].copy_from_slice(&index.to_le_bytes());
            words[OFFSET..OFFSET + 8].copy_from_slice(&offset.to_le_bytes());
            words[TIME_ENABLED..TIME_ENABLED + 8].copy_from_slice(&100u64.to_le_bytes());
            words[TIME_RUNNING..TIME_RUNNING + 8].copy_from_slice(&100u64.to_le_bytes());
            words[CAPABILITIES..CAPABILITIES + 8].copy_from_slice(&caps.to_le_bytes());
            words[PMC_WIDTH..PMC_WIDTH + 2].copy_from_slice(&width.to_le_bytes());
            Self {
                words,
                lock_reads: Cell::new(0),
                bump_lock_until: 0,
            }
        }
    }
    impl Page for Scripted {
        fn u32_at(&self, offset: usize) -> u32 {
            if offset == LOCK {
                let n = self.lock_reads.get() + 1;
                self.lock_reads.set(n);
                // Each read returns a new value while "the kernel is writing".
                return if n <= self.bump_lock_until { n } else { 0 };
            }
            u32::from_le_bytes(self.words[offset..offset + 4].try_into().unwrap())
        }
        fn u64_at(&self, offset: usize) -> u64 {
            u64::from_le_bytes(self.words[offset..offset + 8].try_into().unwrap())
        }
        fn u16_at(&self, offset: usize) -> u16 {
            u16::from_le_bytes(self.words[offset..offset + 2].try_into().unwrap())
        }
    }

    #[test]
    fn kernel_formula_sign_extends_from_pmc_width_and_adds_offset() {
        assert_eq!(sign_extend(0x7fff_ffff_ffff, 48), 0x7fff_ffff_ffff);
        assert_eq!(sign_extend(0xffff_ffff_ffff, 48), -1);
        assert_eq!(sign_extend(0x8000_0000_0000, 48), -(1 << 47));
        assert_eq!(sign_extend(u64::MAX, 64), -1);
        // Upper garbage above the width is discarded.
        assert_eq!(sign_extend(0xdead_0000_0000_0005, 48), 5);
        let page = Scripted::new(3, 1_000, CAP_USER_RDPMC, 48);
        let mut asked = None;
        let r = read_page(&page, |c| {
            asked = Some(c);
            0xffff_ffff_fff6 // -10 in 48 bits
        })
        .unwrap();
        assert_eq!(asked, Some(2));
        assert_eq!(r.count, 990);
        assert_eq!((r.time_enabled, r.time_running), (100, 100));
    }

    #[test]
    fn denied_unscheduled_and_malformed_pages_never_execute_rdpmc() {
        for (page, reason) in [
            (
                Scripted::new(1, 0, 0, 48),
                UnavailableReason::RdpmcNotPermitted,
            ),
            (
                Scripted::new(0, 0, CAP_USER_RDPMC, 48),
                UnavailableReason::NotScheduled,
            ),
            (
                Scripted::new(1, 0, CAP_USER_RDPMC, 0),
                UnavailableReason::InvalidMetadata,
            ),
            (
                Scripted::new(1, 0, CAP_USER_RDPMC, 65),
                UnavailableReason::InvalidMetadata,
            ),
        ] {
            let err = read_page(&page, |_| panic!("rdpmc must not run")).unwrap_err();
            assert_eq!(err.reason, reason);
        }
    }

    #[cfg(target_arch = "aarch64")]
    #[test]
    fn aarch64_indices_beyond_the_cycle_counter_are_rejected_before_reading() {
        let page = Scripted::new(33, 0, CAP_USER_RDPMC, 64);
        let err = read_page(&page, |_| panic!("no counter read")).unwrap_err();
        assert_eq!(err.reason, UnavailableReason::InvalidMetadata);
        let page = Scripted::new(32, 5, CAP_USER_RDPMC, 64);
        let mut asked = None;
        let r = read_page(&page, |c| {
            asked = Some(c);
            10
        })
        .unwrap();
        assert_eq!((asked, r.count), (Some(31), 15));
    }

    #[test]
    fn sequence_lock_retries_then_reports_contention() {
        let mut page = Scripted::new(1, 7, CAP_USER_RDPMC, 48);
        page.bump_lock_until = 5;
        let mut calls = 0;
        let r = read_page(&page, |_| {
            calls += 1;
            1
        })
        .unwrap();
        assert_eq!(r.count, 8);
        assert!(calls >= 2, "torn reads must be retried");
        let mut page = Scripted::new(1, 7, CAP_USER_RDPMC, 48);
        page.bump_lock_until = u32::MAX;
        assert_eq!(
            read_page(&page, |_| 1).unwrap_err().reason,
            UnavailableReason::Contended
        );
    }

    #[test]
    fn odd_sequence_lock_is_rejected_without_calling_rdpmc() {
        struct OddLock(Scripted);
        impl Page for OddLock {
            fn u32_at(&self, offset: usize) -> u32 {
                if offset == LOCK {
                    LOCK_WRITING
                } else {
                    self.0.u32_at(offset)
                }
            }
            fn u64_at(&self, offset: usize) -> u64 {
                self.0.u64_at(offset)
            }
            fn u16_at(&self, offset: usize) -> u16 {
                self.0.u16_at(offset)
            }
        }
        let page = OddLock(Scripted::new(1, 7, CAP_USER_RDPMC, 48));
        let mut calls = 0;
        let err = read_page(&page, |_| {
            calls += 1;
            1
        })
        .unwrap_err();
        assert_eq!(err.reason, UnavailableReason::Contended);
        assert_eq!(calls, 0, "rdpmc must not run while seqlock is odd");
    }

    #[test]
    fn multiplexed_events_are_rejected() {
        let ok = Reading {
            count: 1,
            time_enabled: 5,
            time_running: 5,
        };
        assert!(fully_scheduled(&[ok, ok]).is_ok());
        let lost = Reading {
            time_running: 4,
            ..ok
        };
        assert_eq!(
            fully_scheduled(&[ok, lost]).unwrap_err().reason,
            UnavailableReason::NotFullyScheduled
        );
    }
}
