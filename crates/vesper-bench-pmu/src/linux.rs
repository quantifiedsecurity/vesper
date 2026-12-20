mod lifecycle;
use lifecycle::{Authority, Claim};

use super::*;
use crate::events::{EventEncoding, HardwareEvent, resolve_host_event};
use std::{
    io, mem,
    os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd},
    sync::atomic::{AtomicU64, Ordering},
};
use vesper_bench::{Invocation, WindowCompletion, WindowObserver};

// include/uapi/linux/perf_event.h. libc exports none of these.
/// Ioctl argument applying enable/disable to the whole group.
const PERF_IOC_FLAG_GROUP: libc::c_ulong = 1;
/// `_IO('$', 0)`.
const PERF_EVENT_IOC_ENABLE: libc::Ioctl = 0x2400;
/// `_IO('$', 1)`.
const PERF_EVENT_IOC_DISABLE: libc::Ioctl = 0x2401;
/// `_IOR('$', 7, __u64 *)`.
const PERF_EVENT_IOC_ID: libc::Ioctl = 0x8008_2407;
/// `perf_event_open` flag: the new FD is close-on-exec.
pub(crate) const PERF_FLAG_FD_CLOEXEC: u64 = 1 << 3;
/// `PERF_TYPE_HARDWARE` configs of the fixed pair every provider reads.
pub(crate) const PERF_COUNT_HW_CPU_CYCLES: u64 = 0;
pub(crate) const PERF_COUNT_HW_INSTRUCTIONS: u64 = 1;
#[cfg(test)]
pub(super) mod reference_flags {
    pub(super) const PERF_FORMAT_TOTAL_TIME_ENABLED: u64 = 1;
    pub(super) const PERF_FORMAT_TOTAL_TIME_RUNNING: u64 = 1 << 1;
    pub(super) const PERF_FORMAT_ID: u64 = 1 << 2;
    pub(super) const PERF_FORMAT_GROUP: u64 = 1 << 3;
    pub(super) const READ_FORMAT: u64 = PERF_FORMAT_TOTAL_TIME_ENABLED
        | PERF_FORMAT_TOTAL_TIME_RUNNING
        | PERF_FORMAT_ID
        | PERF_FORMAT_GROUP;
    /// perf_event_attr v0 flag bits, in the kernel's bitfield order.
    pub(super) const ATTR_DISABLED: u64 = 1;
    pub(crate) const ATTR_PINNED: u64 = 1 << 2;
    pub(crate) const ATTR_EXCLUDE_KERNEL: u64 = 1 << 5;
    pub(crate) const ATTR_EXCLUDE_HV: u64 = 1 << 6;
}
#[cfg(test)]
use reference_flags::*;
/// `perf_event_open` targets: pid 0 is the calling thread, cpu -1 any CPU,
/// group FD -1 a new group.
pub(crate) const CURRENT_THREAD: libc::pid_t = 0;
pub(crate) const ANY_CPU: libc::c_int = -1;
pub(crate) const NO_GROUP: RawFd = -1;

/// Layout of a `READ_FORMAT` read: the `nr`, `time_enabled` and
/// `time_running` header words, then one `(value, id)` pair per event.
const WORD_BYTES: usize = mem::size_of::<u64>();
#[cfg(test)]
const NR_WORD: usize = 0;
#[cfg(test)]
const TIME_ENABLED_WORD: usize = 1;
#[cfg(test)]
const TIME_RUNNING_WORD: usize = 2;
const GROUP_HEADER_WORDS: usize = 3;
const WORDS_PER_EVENT: usize = 2;
const fn group_read_words(events: usize) -> usize {
    GROUP_HEADER_WORDS + WORDS_PER_EVENT * events
}
/// Words in a read of the cycles/instructions group.
const PAIR_READ_WORDS: usize = group_read_words(COUNTER_PAIR);
/// Most events in one extended-event group the read buffer holds.
const MAX_GROUP_EVENTS: usize = 8;
static NEXT_ORIGIN: AtomicU64 = AtomicU64::new(1);

// Linux perf_event_attr version 0 (64 bytes), no pointers or padding with
// uninitialized contents. Supported LE64 targets use this documented ABI.
#[repr(C)]
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Attr {
    pub(crate) event_type: u32,
    pub(crate) size: u32,
    pub(crate) config: u64,
    pub(crate) sample_period: u64,
    pub(crate) sample_type: u64,
    pub(crate) read_format: u64,
    pub(crate) flags: u64,
    pub(crate) wakeup_events: u32,
    pub(crate) bp_type: u32,
    pub(crate) bp_addr: u64,
}

// The export ABI widens u32 fields to words. Narrow them back to the
// kernel's v0 layout without changing any of the Vesper policy fields.
impl From<binding::repr::PerfAttributes> for Attr {
    fn from(record: binding::repr::PerfAttributes) -> Self {
        Self {
            event_type: record.event_type.get(),
            size: record.size.get(),
            config: record.config,
            sample_period: record.sample_period,
            sample_type: record.sample_type,
            read_format: record.read_format,
            flags: record.flags,
            wakeup_events: record.wakeup_events.get(),
            bp_type: record.bp_type.get(),
            bp_addr: record.bp_addr,
        }
    }
}

fn group_attr_vesper(config: u64, leader: Option<RawFd>) -> Attr {
    binding::pmu_group_attr(config, leader.is_none()).into()
}

fn encoded_attr_vesper(event: &EventEncoding, leader: Option<RawFd>) -> Attr {
    binding::pmu_event_attr(
        event.event_type,
        event.config,
        event.config1,
        leader.is_none(),
    )
    .into()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Counts {
    cycles: u64,
    instructions: u64,
    enabled: u64,
    running: u64,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Disabled,
    Active(u64),
    Poisoned,
}

/// Owned current-thread cycles/instructions group. FDs close on every partial
/// construction failure and Drop. Not Send/Sync; never inherited by new execs.
pub struct PerfGroup {
    leader: OwnedFd,
    _member: OwnedFd,
    ids: [u64; COUNTER_PAIR],
    origin: u64,
    generation: u64,
    process: libc::pid_t,
    thread: libc::pid_t,
    state: State,
    _thread_bound: PhantomData<Rc<()>>,
}
/// Private authority for one enabled window; neither Clone nor publicly minted.
pub struct Snapshot {
    origin: u64,
    generation: u64,
    process: libc::pid_t,
    thread: libc::pid_t,
    counts: Counts,
    _thread_bound: PhantomData<Rc<()>>,
}
pub(crate) fn os_error(operation: &'static str) -> Unavailable {
    let errno = io::Error::last_os_error().raw_os_error();
    Unavailable {
        reason: if matches!(errno, Some(libc::EACCES | libc::EPERM)) {
            UnavailableReason::PermissionDenied
        } else {
            UnavailableReason::OsError
        },
        operation,
        os_error: errno,
    }
}
pub(crate) fn identity() -> (libc::pid_t, libc::pid_t) {
    // SAFETY: getpid/gettid have no pointer arguments and return the calling IDs.
    unsafe {
        (
            libc::getpid(),
            libc::syscall(libc::SYS_gettid) as libc::pid_t,
        )
    }
}
#[cfg(test)]
fn open_event_attr(config: u64, leader: Option<RawFd>) -> Attr {
    Attr {
        size: mem::size_of::<Attr>() as u32,
        config,
        read_format: READ_FORMAT,
        flags: ATTR_EXCLUDE_KERNEL
            | ATTR_EXCLUDE_HV
            | if leader.is_none() {
                ATTR_DISABLED | ATTR_PINNED
            } else {
                0
            },
        ..Attr::default()
    }
}

fn open_event(config: u64, leader: Option<RawFd>) -> Result<OwnedFd, Unavailable> {
    let attr = group_attr_vesper(config, leader);
    // SAFETY: attr is the fully initialized v0 ABI, alive for syscall; pid0,
    // cpu-1 select current task on any CPU; supplied group FD is owned/alive.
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
        return Err(os_error("perf_event_open"));
    }
    // Kernel FDs are nonnegative C ints; successful return fits RawFd.
    let fd = fd as RawFd;
    // SAFETY: successful syscall returned a fresh, uniquely owned FD.
    let owned = unsafe { OwnedFd::from_raw_fd(fd) };
    // SAFETY: fcntl F_GETFD only inspects this owned, live FD.
    let flags = unsafe { libc::fcntl(owned.as_raw_fd(), libc::F_GETFD) };
    if flags < 0 {
        return Err(os_error("fcntl(F_GETFD)"));
    }
    if flags & libc::FD_CLOEXEC == 0 {
        return Err(Unavailable::new(
            UnavailableReason::InvalidMetadata,
            "CLOEXEC",
        ));
    }
    Ok(owned)
}
pub(crate) fn event_id(fd: &OwnedFd) -> Result<u64, Unavailable> {
    let mut id = 0u64;
    // SAFETY: ID ioctl writes one u64 to a valid aligned output and FD is live.
    if unsafe { libc::ioctl(fd.as_raw_fd(), PERF_EVENT_IOC_ID, &mut id) } < 0 {
        return Err(os_error("PERF_EVENT_IOC_ID"));
    }
    if id == 0 {
        return Err(Unavailable::new(
            UnavailableReason::InvalidMetadata,
            "zero event ID",
        ));
    }
    Ok(id)
}
fn control(fd: &OwnedFd, request: libc::Ioctl) -> Result<(), Unavailable> {
    // SAFETY: these documented ioctls use an integer group flag, not a pointer.
    if unsafe { libc::ioctl(fd.as_raw_fd(), request, PERF_IOC_FLAG_GROUP) } < 0 {
        Err(os_error(if request == PERF_EVENT_IOC_ENABLE {
            "group enable"
        } else {
            "group disable"
        }))
    } else {
        Ok(())
    }
}

// Status codes shared with port/events_port/src/lib.ves.
const OK: u32 = 0;
const LENGTH: u32 = 1;
const METADATA: u32 = 2;
const UNKNOWN_ID: u32 = 3;
const DUPLICATE_ID: u32 = 4;
const SIZE: u32 = 5;
const NOT_SCHEDULED: u32 = 6;
const REGRESSION: u32 = 7;

fn decode(bytes: &[u8], ids: [u64; COUNTER_PAIR]) -> Result<Counts, Unavailable> {
    let mut values = [0; COUNTER_PAIR];
    let header = binding::pmu_decode_pair(bytes, &ids, &mut values).to_value();
    if header.status == LENGTH {
        return Err(Unavailable::new(
            UnavailableReason::InvalidRead,
            "group read length",
        ));
    }
    if header.status == METADATA {
        return Err(Unavailable::new(
            UnavailableReason::InvalidMetadata,
            "group read metadata",
        ));
    }
    if header.status != OK {
        return Err(Unavailable::new(
            UnavailableReason::InvalidMetadata,
            "group event IDs",
        ));
    }
    Ok(Counts {
        cycles: values[CYCLES_SLOT],
        instructions: values[INSTRUCTIONS_SLOT],
        enabled: header.enabled,
        running: header.running,
    })
}

#[cfg(test)]
fn decode_rust(bytes: &[u8], ids: [u64; COUNTER_PAIR]) -> Result<Counts, Unavailable> {
    if bytes.len() != WORD_BYTES * PAIR_READ_WORDS {
        return Err(Unavailable::new(
            UnavailableReason::InvalidRead,
            "group read length",
        ));
    }
    let mut words = [0u64; PAIR_READ_WORDS];
    for (word, bytes) in words.iter_mut().zip(bytes.as_chunks::<WORD_BYTES>().0) {
        *word = u64::from_le_bytes(*bytes);
    }
    let [nr, enabled, running, v0, id0, v1, id1] = words;
    if nr != COUNTER_PAIR as u64
        || ids[CYCLES_SLOT] == 0
        || ids[INSTRUCTIONS_SLOT] == 0
        || ids[CYCLES_SLOT] == ids[INSTRUCTIONS_SLOT]
        || running > enabled
    {
        return Err(Unavailable::new(
            UnavailableReason::InvalidMetadata,
            "group read metadata",
        ));
    }
    let (cycles, instructions) = if [id0, id1] == ids {
        (v0, v1)
    } else if [id1, id0] == ids {
        (v1, v0)
    } else {
        return Err(Unavailable::new(
            UnavailableReason::InvalidMetadata,
            "group event IDs",
        ));
    };
    Ok(Counts {
        cycles,
        instructions,
        enabled,
        running,
    })
}
fn read_counts(fd: &OwnedFd, ids: [u64; COUNTER_PAIR]) -> Result<Counts, Unavailable> {
    // One bounded read, with room for an extra word to reject mismatched ABI.
    let mut bytes = [0u8; WORD_BYTES * (PAIR_READ_WORDS + 1)];
    // SAFETY: writable initialized buffer has the provided length, FD is live.
    let read = unsafe { libc::read(fd.as_raw_fd(), bytes.as_mut_ptr().cast(), bytes.len()) };
    if read < 0 {
        return Err(os_error("group read"));
    }
    decode(&bytes[..read as usize], ids)
}
#[cfg(vesper_port)]
fn delta_vesper(before: Counts, after: Counts) -> Result<CounterDelta, Unavailable> {
    const NOT_SCHEDULED: u32 = 6;
    const REGRESSION: u32 = 7;
    const NO_EVENTS: u32 = 8;
    let delta = binding::pmu_pair_delta(
        before.cycles,
        before.instructions,
        before.enabled,
        before.running,
        after.cycles,
        after.instructions,
        after.enabled,
        after.running,
    );
    let (reason, operation) = match delta.status.get() {
        0 => {
            return Ok(CounterDelta {
                provider: Provider::LinuxGroupRead,
                cycles: delta.cycles,
                instructions: delta.instructions,
                enabled: delta.nanos,
                running: delta.nanos,
                _thread_bound: PhantomData,
            });
        }
        REGRESSION => (UnavailableReason::CounterRegression, "counter delta"),
        NOT_SCHEDULED => (
            UnavailableReason::NotFullyScheduled,
            "window enabled/running",
        ),
        NO_EVENTS => (UnavailableReason::NoEvents, "window hardware events"),
        _ => (UnavailableReason::InvalidMetadata, "counter delta"),
    };
    Err(Unavailable::new(reason, operation))
}

#[cfg(not(vesper_port))]
use delta_rust as delta;
#[cfg(vesper_port)]
use delta_vesper as delta;

#[cfg(any(test, not(vesper_port)))]
fn delta_rust(before: Counts, after: Counts) -> Result<CounterDelta, Unavailable> {
    let subtract = |a: u64, b: u64| {
        a.checked_sub(b)
            .ok_or_else(|| Unavailable::new(UnavailableReason::CounterRegression, "counter delta"))
    };
    let cycles = subtract(after.cycles, before.cycles)?;
    let instructions = subtract(after.instructions, before.instructions)?;
    let enabled = subtract(after.enabled, before.enabled)?;
    let running = subtract(after.running, before.running)?;
    if enabled == 0 || enabled != running {
        return Err(Unavailable::new(
            UnavailableReason::NotFullyScheduled,
            "window enabled/running",
        ));
    }
    if cycles == 0 || instructions == 0 {
        return Err(Unavailable::new(
            UnavailableReason::NoEvents,
            "window hardware events",
        ));
    }
    Ok(CounterDelta {
        provider: Provider::LinuxGroupRead,
        cycles,
        instructions,
        enabled,
        running,
        _thread_bound: PhantomData,
    })
}
pub(crate) fn next_origin() -> Result<u64, Unavailable> {
    let mut value = NEXT_ORIGIN.load(Ordering::Relaxed);
    loop {
        let next = value
            .checked_add(1)
            .ok_or_else(|| Unavailable::new(UnavailableReason::Exhausted, "group origin"))?;
        match NEXT_ORIGIN.compare_exchange_weak(value, next, Ordering::Relaxed, Ordering::Relaxed) {
            Ok(_) => return Ok(value),
            Err(current) => value = current,
        }
    }
}
fn acquire_events(
    mut open: impl FnMut(u64, Option<RawFd>) -> Result<OwnedFd, Unavailable>,
) -> Result<(OwnedFd, OwnedFd), Unavailable> {
    let leader = open(PERF_COUNT_HW_CPU_CYCLES, None)?;
    let member = open(PERF_COUNT_HW_INSTRUCTIONS, Some(leader.as_raw_fd()))?;
    Ok((leader, member))
}
impl PerfGroup {
    pub fn open() -> Result<Self, Unavailable> {
        let origin = next_origin()?;
        let (leader, member) = acquire_events(open_event)?;
        let ids = [event_id(&leader)?, event_id(&member)?];
        if ids[CYCLES_SLOT] == ids[INSTRUCTIONS_SLOT] {
            return Err(Unavailable::new(
                UnavailableReason::InvalidMetadata,
                "duplicate group IDs",
            ));
        }
        let (process, thread) = identity();
        let group = Self {
            leader,
            _member: member,
            ids,
            origin,
            generation: 0,
            process,
            thread,
            state: State::Disabled,
            _thread_bound: PhantomData,
        };
        read_counts(&group.leader, group.ids)?;
        Ok(group)
    }
    fn authority(&self) -> Authority {
        Authority {
            owner: (self.process, self.thread),
            origin: self.origin,
            generation: self.generation,
            state: self.state,
            groups: None,
        }
    }
    fn poison(&mut self) {
        self.state = State::Poisoned;
        // Only invoked after successful owner validation. Best-effort disable;
        // the poisoned group is never reused regardless of this ioctl result.
        let _ = control(&self.leader, PERF_EVENT_IOC_DISABLE);
    }
}
impl WindowObserver for PerfGroup {
    type Token = Snapshot;
    type Observation = CounterDelta;
    type Error = Unavailable;
    fn before_window(&mut self, _: Invocation, _: usize) -> Result<Snapshot, Unavailable> {
        let generation = self.authority().begin(identity())?;
        let counts = match read_counts(&self.leader, self.ids) {
            Ok(c) => c,
            Err(e) => {
                self.poison();
                return Err(e);
            }
        };
        if let Err(e) = control(&self.leader, PERF_EVENT_IOC_ENABLE) {
            self.poison();
            return Err(e);
        }
        self.generation = generation;
        self.state = State::Active(generation);
        Ok(Snapshot {
            origin: self.origin,
            generation,
            process: self.process,
            thread: self.thread,
            counts,
            _thread_bound: PhantomData,
        })
    }
    fn after_window(
        &mut self,
        token: Snapshot,
        _: WindowCompletion,
    ) -> Result<CounterDelta, Unavailable> {
        self.authority().end(
            identity(),
            Claim {
                origin: token.origin,
                owner: (token.process, token.thread),
                generation: token.generation,
                samples: COUNTER_PAIR,
            },
        )?;
        if let Err(e) = control(&self.leader, PERF_EVENT_IOC_DISABLE) {
            self.poison();
            return Err(e);
        }
        let after = match read_counts(&self.leader, self.ids) {
            Ok(c) => c,
            Err(e) => {
                self.poison();
                return Err(e);
            }
        };
        self.state = State::Disabled;
        // Accounting/metadata failures fail this observation and poison future
        // reuse, avoiding evidence after any uncertain reset/accounting history.
        match delta(token.counts, after) {
            Ok(d) => Ok(d),
            Err(e) => {
                self.poison();
                Err(e)
            }
        }
    }
}
impl Drop for PerfGroup {
    fn drop(&mut self) {
        // In a fork child, close only this process's copies; do not disable the
        // parent's live group through its shared open file descriptions.
        if identity() == (self.process, self.thread) {
            let _ = control(&self.leader, PERF_EVENT_IOC_DISABLE);
        }
        // OwnedFd fields close both FDs, including on errors.
    }
}

// ---------------------------------------------------------------------------
// Extended events (§41.1): L1D/LLC/branch/ref-cycles/SIMD/TMA where exposed.
// ---------------------------------------------------------------------------

#[cfg(test)]
fn open_encoded_attr(encoding: &EventEncoding, leader: Option<RawFd>) -> Attr {
    Attr {
        event_type: encoding.event_type,
        size: mem::size_of::<Attr>() as u32,
        config: encoding.config,
        read_format: READ_FORMAT,
        // exclude_kernel, exclude_hv; a leader starts disabled. Not pinned:
        // these events must not evict the cycles/instructions group, and a
        // multiplexed event is reported per window instead.
        flags: ATTR_EXCLUDE_KERNEL
            | ATTR_EXCLUDE_HV
            | if leader.is_none() { ATTR_DISABLED } else { 0 },
        // bp_addr is the config1 union member in perf_event_attr v0.
        bp_addr: encoding.config1,
        ..Attr::default()
    }
}

fn open_encoded(encoding: &EventEncoding, leader: Option<RawFd>) -> Result<OwnedFd, Unavailable> {
    let attr = encoded_attr_vesper(encoding, leader);
    // SAFETY: as open_event: initialized v0 attr alive for the call, current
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
        let mut error = os_error("perf_event_open (extended event)");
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

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct GroupCounts {
    pub(crate) enabled: u64,
    pub(crate) running: u64,
    /// Values in the order of the `ids` passed to [`decode_group`].
    pub(crate) values: Vec<u64>,
}
/// Decodes a `PERF_FORMAT_GROUP | ID | TOTAL_TIME_*` read of `ids.len()` events.
pub(crate) fn decode_group(bytes: &[u8], ids: &[u64]) -> Result<GroupCounts, Unavailable> {
    let mut values = vec![0; ids.len()];
    let header = binding::pmu_decode_group(bytes, ids, &mut values).to_value();
    let invalid = |what| Unavailable::new(UnavailableReason::InvalidMetadata, what);
    match header.status {
        OK => Ok(GroupCounts {
            enabled: header.enabled,
            running: header.running,
            values,
        }),
        LENGTH => Err(Unavailable::new(
            UnavailableReason::InvalidRead,
            "extended group read length",
        )),
        METADATA => Err(invalid("extended group metadata")),
        DUPLICATE_ID => Err(invalid("duplicate extended event ID")),
        UNKNOWN_ID => Err(invalid("extended group event IDs")),
        _ => Err(invalid("extended group status")),
    }
}

#[cfg(test)]
fn decode_group_rust(bytes: &[u8], ids: &[u64]) -> Result<GroupCounts, Unavailable> {
    let invalid = |what| Unavailable::new(UnavailableReason::InvalidMetadata, what);
    if ids.is_empty() || bytes.len() != WORD_BYTES * group_read_words(ids.len()) {
        return Err(Unavailable::new(
            UnavailableReason::InvalidRead,
            "extended group read length",
        ));
    }
    let words: Vec<u64> = bytes
        .as_chunks::<WORD_BYTES>()
        .0
        .iter()
        .map(|b| u64::from_le_bytes(*b))
        .collect();
    if words[NR_WORD] != ids.len() as u64 || words[TIME_RUNNING_WORD] > words[TIME_ENABLED_WORD] {
        return Err(invalid("extended group metadata"));
    }
    let mut values = vec![None; ids.len()];
    for [value, id] in words[GROUP_HEADER_WORDS..].as_chunks::<WORDS_PER_EVENT>().0 {
        let slot = ids
            .iter()
            .position(|known| known == id)
            .ok_or_else(|| invalid("extended group event IDs"))?;
        if values[slot].replace(*value).is_some() {
            return Err(invalid("duplicate extended event ID"));
        }
    }
    Ok(GroupCounts {
        enabled: words[TIME_ENABLED_WORD],
        running: words[TIME_RUNNING_WORD],
        values: values
            .into_iter()
            .map(|v| v.expect("every id seen"))
            .collect(),
    })
}
/// Per-event deltas of one window; every event fully scheduled or reported.
pub(crate) fn group_delta(
    before: &GroupCounts,
    after: &GroupCounts,
) -> Result<Vec<u64>, Unavailable> {
    let mut delta = vec![0; before.values.len()];
    match binding::pmu_group_delta(
        before.enabled,
        before.running,
        &before.values,
        after.enabled,
        after.running,
        &after.values,
        &mut delta,
    ) {
        OK => Ok(delta),
        NOT_SCHEDULED => Err(Unavailable::new(
            UnavailableReason::NotFullyScheduled,
            "extended event enabled/running",
        )),
        SIZE => Err(Unavailable::new(
            UnavailableReason::InvalidMetadata,
            "extended group size",
        )),
        REGRESSION => Err(Unavailable::new(
            UnavailableReason::CounterRegression,
            "extended event delta",
        )),
        _ => Err(Unavailable::new(
            UnavailableReason::InvalidMetadata,
            "extended delta status",
        )),
    }
}

#[cfg(test)]
fn group_delta_rust(before: &GroupCounts, after: &GroupCounts) -> Result<Vec<u64>, Unavailable> {
    let sub = |a: u64, b: u64| {
        a.checked_sub(b).ok_or(Unavailable::new(
            UnavailableReason::CounterRegression,
            "extended event delta",
        ))
    };
    let enabled = sub(after.enabled, before.enabled)?;
    let running = sub(after.running, before.running)?;
    if enabled == 0 || enabled != running {
        return Err(Unavailable::new(
            UnavailableReason::NotFullyScheduled,
            "extended event enabled/running",
        ));
    }
    if before.values.len() != after.values.len() {
        return Err(Unavailable::new(
            UnavailableReason::InvalidMetadata,
            "extended group size",
        ));
    }
    before
        .values
        .iter()
        .zip(&after.values)
        .map(|(b, a)| sub(*a, *b))
        .collect()
}

struct EventGroup {
    leader: OwnedFd,
    _members: Vec<OwnedFd>,
    events: Vec<HardwareEvent>,
    ids: Vec<u64>,
    sources: Vec<String>,
}
impl EventGroup {
    fn open(encodings: &[EventEncoding]) -> Result<Self, Unavailable> {
        let leader = open_encoded(&encodings[0], None)?;
        let mut members = Vec::new();
        for encoding in &encodings[1..] {
            members.push(open_encoded(encoding, Some(leader.as_raw_fd()))?);
        }
        let mut ids = vec![event_id(&leader)?];
        for member in &members {
            ids.push(event_id(member)?);
        }
        let group = Self {
            leader,
            _members: members,
            events: encodings.iter().map(|e| e.event).collect(),
            ids,
            sources: encodings.iter().map(|e| e.source.clone()).collect(),
        };
        group.read()?;
        Ok(group)
    }
    fn read(&self) -> Result<GroupCounts, Unavailable> {
        let mut bytes = [0u8; WORD_BYTES * group_read_words(MAX_GROUP_EVENTS)];
        let want = WORD_BYTES * group_read_words(self.ids.len());
        // SAFETY: writable initialized buffer of the given length; live FD.
        let read = unsafe {
            libc::read(
                self.leader.as_raw_fd(),
                bytes.as_mut_ptr().cast(),
                want.min(bytes.len()),
            )
        };
        if read < 0 {
            return Err(os_error("extended group read"));
        }
        decode_group(&bytes[..read as usize], &self.ids)
    }
}

/// Optional extended events for the current thread. Events the host cannot
/// count are reported per window as [`Unavailable`]; opening never fails
/// because one event is missing. TMA slots and backend-bound slots share a
/// group with slots leading, as Intel requires. Not Send/Sync.
pub struct PerfEventSet {
    groups: Vec<EventGroup>,
    unavailable: Vec<(HardwareEvent, Unavailable)>,
    origin: u64,
    generation: u64,
    active: Option<u64>,
    process: libc::pid_t,
    thread: libc::pid_t,
    _thread_bound: PhantomData<Rc<()>>,
}
/// Counts at the start of one window, per group.
pub struct EventSetToken {
    origin: u64,
    generation: u64,
    counts: Vec<Result<GroupCounts, Unavailable>>,
    _thread_bound: PhantomData<Rc<()>>,
}
impl PerfEventSet {
    pub fn open(events: &[HardwareEvent]) -> Result<Self, Unavailable> {
        Self::open_with(events, resolve_host_event)
    }
    pub(crate) fn open_with(
        events: &[HardwareEvent],
        mut resolve: impl FnMut(HardwareEvent) -> Result<EventEncoding, Unavailable>,
    ) -> Result<Self, Unavailable> {
        let mut requested: Vec<HardwareEvent> = events.to_vec();
        requested.sort();
        requested.dedup();
        if requested.is_empty() {
            return Err(Unavailable::new(UnavailableReason::NoEvents, "event set"));
        }
        let mut unavailable = Vec::new();
        let mut encodings = Vec::new();
        for event in requested {
            match resolve(event) {
                Ok(e) => encodings.push(e),
                Err(e) => unavailable.push((event, e)),
            }
        }
        let (tma, single): (Vec<_>, Vec<_>) = encodings.into_iter().partition(|e| {
            matches!(
                e.event,
                HardwareEvent::TmaSlots | HardwareEvent::TmaBackendBoundSlots
            )
        });
        let mut plans: Vec<Vec<EventEncoding>> = single.into_iter().map(|e| vec![e]).collect();
        if !tma.is_empty() {
            // HardwareEvent order puts TmaSlots first: the group leader.
            plans.push(tma);
        }
        let mut groups = Vec::new();
        for plan in plans {
            match EventGroup::open(&plan) {
                Ok(group) => groups.push(group),
                Err(e) => unavailable.extend(plan.iter().map(|p| (p.event, e.clone()))),
            }
        }
        let (process, thread) = identity();
        Ok(Self {
            groups,
            unavailable,
            origin: next_origin()?,
            generation: 0,
            active: None,
            process,
            thread,
            _thread_bound: PhantomData,
        })
    }
    /// `(event, source)` of every event that opened.
    pub fn opened(&self) -> Vec<(HardwareEvent, String)> {
        self.groups
            .iter()
            .flat_map(|g| g.events.iter().copied().zip(g.sources.iter().cloned()))
            .collect()
    }
    /// Events that could not be opened, with why.
    pub fn unavailable(&self) -> &[(HardwareEvent, Unavailable)] {
        &self.unavailable
    }
    fn authority(&self) -> Authority {
        Authority {
            owner: (self.process, self.thread),
            origin: self.origin,
            generation: self.generation,
            state: self.active.map_or(State::Disabled, State::Active),
            groups: Some(self.groups.len()),
        }
    }
}
impl WindowObserver for PerfEventSet {
    type Token = EventSetToken;
    type Observation = EventDelta;
    type Error = Unavailable;
    fn before_window(&mut self, _: Invocation, _: usize) -> Result<EventSetToken, Unavailable> {
        let generation = self.authority().begin(identity())?;
        let mut counts = Vec::with_capacity(self.groups.len());
        for group in &self.groups {
            counts.push(
                group
                    .read()
                    .and_then(|c| control(&group.leader, PERF_EVENT_IOC_ENABLE).map(|()| c)),
            );
        }
        self.generation = generation;
        self.active = Some(generation);
        Ok(EventSetToken {
            origin: self.origin,
            generation,
            counts,
            _thread_bound: PhantomData,
        })
    }
    fn after_window(
        &mut self,
        token: EventSetToken,
        _: WindowCompletion,
    ) -> Result<EventDelta, Unavailable> {
        self.authority().end(
            identity(),
            Claim {
                origin: token.origin,
                owner: (self.process, self.thread),
                generation: token.generation,
                samples: token.counts.len(),
            },
        )?;
        let mut values = Vec::new();
        for (group, before) in self.groups.iter().zip(token.counts) {
            let result = before.and_then(|before| {
                control(&group.leader, PERF_EVENT_IOC_DISABLE)?;
                group_delta(&before, &group.read()?)
            });
            match result {
                Ok(deltas) => {
                    values.extend(group.events.iter().copied().zip(deltas.into_iter().map(Ok)))
                }
                Err(e) => values.extend(group.events.iter().map(|ev| (*ev, Err(e.clone())))),
            }
        }
        // Best effort: never leave a group counting after a failed window.
        for group in &self.groups {
            let _ = control(&group.leader, PERF_EVENT_IOC_DISABLE);
        }
        self.active = None;
        values.extend(self.unavailable.iter().cloned().map(|(e, u)| (e, Err(u))));
        values.sort_by_key(|(e, _)| *e);
        Ok(EventDelta { values })
    }
}
impl Drop for PerfEventSet {
    fn drop(&mut self) {
        if identity() == (self.process, self.thread) {
            for group in &self.groups {
                let _ = control(&group.leader, PERF_EVENT_IOC_DISABLE);
            }
        }
    }
}

#[cfg(test)]
mod extended_tests {
    use super::*;

    fn compare_read(bytes: &[u8], ids: &[u64]) {
        let mut values = vec![u64::MAX; ids.len()];
        let header = binding::pmu_decode_group(bytes, ids, &mut values).to_value();
        let expected = decode_group_rust(bytes, ids);
        assert_eq!(decode_group(bytes, ids), expected);
        match expected {
            Ok(read) => {
                assert_eq!(header.status, OK);
                assert_eq!(
                    (header.enabled, header.running),
                    (read.enabled, read.running)
                );
                assert_eq!(values, read.values);
            }
            Err(error) => {
                let status = match error.operation {
                    "extended group read length" => LENGTH,
                    "extended group metadata" => METADATA,
                    "extended group event IDs" => UNKNOWN_ID,
                    "duplicate extended event ID" => DUPLICATE_ID,
                    other => panic!("unexpected error {other}"),
                };
                assert_eq!(header.status, status);
                assert_eq!(values, vec![u64::MAX; ids.len()]);
            }
        }
    }

    #[test]
    fn vesper_extended_reads_cover_orders_truncation_and_bit_flips() {
        compare_read(&[], &[]);
        let mut cases = 1;
        for n in 1..=MAX_GROUP_EVENTS {
            let ids: Vec<_> = (1..=n as u64).collect();
            let mut compare = |data: &[u8]| {
                compare_read(data, &ids);
                cases += 1;
                if n == COUNTER_PAIR {
                    for requested in [[1, 2], [2, 1], [0, 1], [1, 0], [1, 1], [1, u64::MAX]] {
                        assert_eq!(decode(data, requested), decode_rust(data, requested));
                        cases += 1;
                    }
                }
            };
            for offset in 0..n {
                let mut raw = vec![n as u64, u64::MAX, u64::MAX];
                for i in 0..n {
                    let id = ids[(i + offset) % n];
                    raw.extend([u64::MAX - id, id]);
                }
                let mut bytes = words(&raw);
                for len in 0..=bytes.len() {
                    compare(&bytes[..len]);
                }
                for i in 0..bytes.len() {
                    for bit in 0..u8::BITS {
                        bytes[i] ^= 1 << bit;
                        compare(&bytes);
                        bytes[i] ^= 1 << bit;
                    }
                }
                bytes.push(0);
                compare(&bytes);
            }
        }
        println!("flip-gate differential differences=0 cases={cases}");
    }

    #[test]
    fn vesper_extended_deltas_preserve_error_precedence_and_zero_counts() {
        let edges = [0, 1, u64::MAX];
        let mut groups = Vec::new();
        for enabled in edges {
            for running in edges {
                for count in edges {
                    for values in [vec![count], vec![count, u64::MAX - count]] {
                        groups.push(GroupCounts {
                            enabled,
                            running,
                            values,
                        });
                    }
                }
            }
        }
        for a in &groups {
            for b in &groups {
                let mut values = vec![u64::MAX; a.values.len()];
                let status = binding::pmu_group_delta(
                    a.enabled,
                    a.running,
                    &a.values,
                    b.enabled,
                    b.running,
                    &b.values,
                    &mut values,
                );
                let expected = group_delta_rust(a, b);
                assert_eq!(group_delta(a, b), expected);
                match expected {
                    Ok(expected) => {
                        assert_eq!(status, OK);
                        assert_eq!(values, expected);
                    }
                    Err(error) => {
                        let expected = match error.reason {
                            UnavailableReason::CounterRegression => REGRESSION,
                            UnavailableReason::NotFullyScheduled => NOT_SCHEDULED,
                            UnavailableReason::InvalidMetadata => SIZE,
                            other => panic!("unexpected error {other:?}"),
                        };
                        assert_eq!(status, expected);
                        assert_eq!(values, vec![u64::MAX; a.values.len()]);
                    }
                }
            }
        }
    }
    fn words(w: &[u64]) -> Vec<u8> {
        w.iter().flat_map(|x| x.to_le_bytes()).collect()
    }

    #[test]
    #[ignore = "requires Linux perf_event_open hardware counters"]
    fn live_group_parity() {
        use std::io::Read;
        const WINDOWS: usize = 64;
        const WORK: usize = 4096;
        let group = PerfGroup::open().unwrap();
        let mut file = std::fs::File::from(group.leader.try_clone().unwrap());
        let mut sample = || {
            let mut bytes = [0; WORD_BYTES * PAIR_READ_WORDS];
            assert_eq!(file.read(&mut bytes).unwrap(), bytes.len());
            let fixed = decode_rust(&bytes, group.ids).unwrap();
            assert_eq!(decode(&bytes, group.ids), Ok(fixed));
            let extended = decode_group_rust(&bytes, &group.ids).unwrap();
            assert_eq!(decode_group(&bytes, &group.ids).unwrap(), extended);
            extended
        };
        let mut before = sample();
        for _ in 0..WINDOWS {
            control(&group.leader, PERF_EVENT_IOC_ENABLE).unwrap();
            for i in 0..WORK {
                std::hint::black_box(i);
            }
            control(&group.leader, PERF_EVENT_IOC_DISABLE).unwrap();
            let after = sample();
            let expected = group_delta_rust(&before, &after).unwrap();
            assert!(expected.iter().all(|&v| v > 0));
            assert_eq!(group_delta(&before, &after), Ok(expected));
            before = after;
        }
    }

    #[test]
    #[ignore = "release ABBA timing"]
    fn abba_group_read() {
        use std::{hint::black_box, time::Instant};
        const PAIRS: usize = 30;
        const SAMPLES: usize = 20_000;
        let ids = [11, 22];
        let bytes = words(&[2, 100, 100, 12, 22, 34, 11]);
        let before = decode_group_rust(&words(&[2, 10, 10, 3, 11, 1, 22]), &ids).unwrap();
        let arm = |port: bool| {
            let start = Instant::now();
            for _ in 0..SAMPLES {
                let data = black_box(bytes.as_slice());
                let ids = black_box(ids);
                let (pair, delta) = if port {
                    let after = decode_group(data, &ids).unwrap();
                    (
                        decode(data, ids).unwrap(),
                        group_delta(&before, &after).unwrap(),
                    )
                } else {
                    let after = decode_group_rust(data, &ids).unwrap();
                    (
                        decode_rust(data, ids).unwrap(),
                        group_delta_rust(&before, &after).unwrap(),
                    )
                };
                black_box((pair, delta));
            }
            start.elapsed().as_nanos()
        };
        arm(false);
        arm(true);
        let mut pairs = Vec::with_capacity(PAIRS);
        for _ in 0..PAIRS {
            let first = arm(false);
            let candidate = arm(true) + arm(true);
            let reference = first + arm(false);
            pairs.push(format!("{reference}:{candidate}"));
        }
        println!("flip-gate pairs group_read {}", pairs.join(" "));
    }
    #[test]
    fn group_reads_decode_in_id_order_and_reject_malformed_metadata() {
        let c = decode_group(&words(&[2, 10, 10, 7, 22, 5, 11]), &[11, 22]).unwrap();
        assert_eq!(c.values, [5, 7]);
        assert!(decode_group(&words(&[2, 10, 10, 7, 22, 5, 11]), &[11]).is_err());
        assert!(decode_group(&words(&[1, 10, 11, 7, 22]), &[22]).is_err());
        assert!(decode_group(&words(&[2, 10, 10, 7, 22, 5, 22]), &[11, 22]).is_err());
        assert!(decode_group(&words(&[1, 10, 10, 7, 9]), &[22]).is_err());
        assert!(decode_group(&[], &[1]).is_err());
    }
    #[test]
    fn deltas_require_full_scheduling_and_allow_zero_counts() {
        let at = |enabled, running, v: &[u64]| GroupCounts {
            enabled,
            running,
            values: v.to_vec(),
        };
        assert_eq!(
            group_delta(&at(5, 5, &[1, 2]), &at(9, 9, &[1, 10])).unwrap(),
            [0, 8]
        );
        assert_eq!(
            group_delta(&at(5, 5, &[1]), &at(9, 8, &[2]))
                .unwrap_err()
                .reason,
            UnavailableReason::NotFullyScheduled
        );
        assert_eq!(
            group_delta(&at(5, 5, &[3]), &at(9, 9, &[2]))
                .unwrap_err()
                .reason,
            UnavailableReason::CounterRegression
        );
        assert!(group_delta(&at(5, 5, &[3]), &at(5, 5, &[3])).is_err());
    }
    #[test]
    fn unresolvable_events_are_reported_not_fatal() {
        let set = PerfEventSet::open_with(
            &[HardwareEvent::SimdOperations, HardwareEvent::SimdOperations],
            |e| {
                Err(Unavailable::new(
                    UnavailableReason::EventNotExposed,
                    e.name(),
                ))
            },
        )
        .unwrap();
        assert!(set.opened().is_empty());
        assert_eq!(set.unavailable().len(), 1);
        assert!(PerfEventSet::open_with(&[], resolve_host_event).is_err());
    }
    #[test]
    fn tokens_are_bound_to_their_set_and_window() {
        let none = |e: HardwareEvent| {
            Err(Unavailable::new(
                UnavailableReason::EventNotExposed,
                e.name(),
            ))
        };
        let mut a = PerfEventSet::open_with(&[HardwareEvent::SimdOperations], none).unwrap();
        let mut b = PerfEventSet::open_with(&[HardwareEvent::SimdOperations], none).unwrap();
        let invocation = Invocation {
            arm: vesper_bench::Arm::Baseline,
            epoch: 0,
            window: 0,
            operation: 0,
            warmup: false,
            layout_offset_bytes: 0,
        };
        let completion = WindowCompletion {
            invocation,
            planned_operations: 1,
            attempted_operations: 1,
            successful_operations: 1,
            body: vesper_bench::BodyStatus::Completed,
            clock: vesper_bench::ClockStatus::Measured(1),
        };
        let from_a = a.before_window(invocation, 1).unwrap();
        let _from_b = b.before_window(invocation, 1).unwrap();
        assert_eq!(
            b.after_window(from_a, completion.clone())
                .unwrap_err()
                .reason,
            UnavailableReason::ForeignOrStaleToken
        );
        let stale = a.before_window(invocation, 1);
        assert!(stale.is_err(), "a is still active");
        let mut c = PerfEventSet::open_with(&[HardwareEvent::SimdOperations], none).unwrap();
        let first = c.before_window(invocation, 1).unwrap();
        let delta = c.after_window(first, completion.clone()).unwrap();
        assert!(matches!(
            delta.get(HardwareEvent::SimdOperations),
            Some(Err(_))
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(vesper_port)]
    #[test]
    fn fixed_delta_boundaries() {
        let values = [0, 1, 2, 1 << 63, u64::MAX - 1, u64::MAX];
        let mut snapshots = Vec::new();
        for cycles in values {
            for instructions in values {
                for enabled in values {
                    for running in values {
                        snapshots.push(Counts {
                            cycles,
                            instructions,
                            enabled,
                            running,
                        });
                    }
                }
            }
        }
        let fields = |d: CounterDelta| (d.provider, d.cycles, d.instructions, d.enabled, d.running);
        let mut cases = 0;
        for &before in &snapshots {
            for &after in &snapshots {
                assert_eq!(
                    delta_vesper(before, after).map(fields),
                    delta_rust(before, after).map(fields),
                    "{before:?} -> {after:?}"
                );
                cases += 1;
            }
        }
        assert_eq!(cases, 1_679_616);
        println!("\nflip-gate differential differences=0 cases={cases}");
    }

    #[cfg(vesper_port)]
    #[test]
    #[ignore = "release ABBA timing without kernel reads"]
    fn abba_fixed_delta() {
        use std::{hint::black_box, time::Instant};
        const ROUNDS: usize = 30;
        const SAMPLES: u64 = 500_000;
        const WARMUP: u64 = 10_000;
        fn arm<const VESPER: bool>(samples: u64) -> u128 {
            let start = Instant::now();
            for _ in 0..samples {
                let before = black_box(Counts {
                    cycles: 101,
                    instructions: 307,
                    enabled: 17,
                    running: 11,
                });
                let after = black_box(Counts {
                    cycles: 130,
                    instructions: 407,
                    enabled: 59,
                    running: 53,
                });
                let result = if VESPER {
                    delta_vesper(before, after)
                } else {
                    delta_rust(before, after)
                };
                black_box(result.unwrap());
            }
            start.elapsed().as_nanos()
        }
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
        println!("\nflip-gate pairs fixed_delta {}", pairs.join(" "));
    }

    fn wire(words: [u64; 7]) -> Vec<u8> {
        words.into_iter().flat_map(u64::to_le_bytes).collect()
    }
    #[test]
    fn independent_kernel_group_read_fixtures_and_id_order() {
        // Linux documented ABI: nr, total_time_enabled, total_time_running,
        // (value,id) pairs. Literal bytes, independently ordered event IDs.
        let bytes = [
            2, 0, 0, 0, 0, 0, 0, 0, 100, 0, 0, 0, 0, 0, 0, 0, 90, 0, 0, 0, 0, 0, 0, 0, 30, 0, 0, 0,
            0, 0, 0, 0, 22, 0, 0, 0, 0, 0, 0, 0, 80, 0, 0, 0, 0, 0, 0, 0, 11, 0, 0, 0, 0, 0, 0, 0,
        ];
        assert_eq!(
            decode(&bytes, [11, 22]).unwrap(),
            Counts {
                cycles: 80,
                instructions: 30,
                enabled: 100,
                running: 90
            }
        );
        assert_eq!(
            decode(&wire([2, 100, 90, 80, 11, 30, 22]), [11, 22]).unwrap(),
            decode(&bytes, [11, 22]).unwrap()
        );
        for len in [0, 1, 48, 55, 57, 64] {
            assert!(decode(&vec![0; len], [11, 22]).is_err());
        }
        for words in [
            [1, 100, 90, 80, 11, 30, 22],
            [3, 100, 90, 80, 11, 30, 22],
            [2, 100, 101, 80, 11, 30, 22],
            [2, 100, 90, 80, 11, 30, 11],
            [2, 100, 90, 80, 11, 30, 23],
            [2, 100, 90, 80, 0, 30, 22],
        ] {
            assert!(decode(&wire(words), [11, 22]).is_err());
        }
        assert!(decode(&bytes, [11, 11]).is_err());
        assert!(decode(&bytes, [0, 22]).is_err());
    }
    #[test]
    fn checked_accounting_uses_full_u64_and_interval_scheduling() {
        let before = Counts {
            cycles: (1 << 48) + 4,
            instructions: 10,
            enabled: 100,
            running: 80,
        };
        let after = Counts {
            cycles: (1 << 48) + 104,
            instructions: 70,
            enabled: 200,
            running: 180,
        };
        let d = delta(before, after).unwrap();
        assert_eq!(
            (
                d.cycles(),
                d.instructions(),
                d.enabled_nanos(),
                d.running_nanos()
            ),
            (100, 60, 100, 100)
        );
        assert_eq!(d.provider(), "linux.perf_event_open.group_read");
        // Prior scheduling loss is acceptable; loss within the window is not.
        assert_eq!(
            delta(
                before,
                Counts {
                    running: 179,
                    ..after
                }
            )
            .unwrap_err()
            .reason,
            UnavailableReason::NotFullyScheduled
        );
        for bad in [
            Counts { cycles: 3, ..after },
            Counts {
                instructions: 9,
                ..after
            },
            Counts {
                enabled: 99,
                ..after
            },
            Counts {
                running: 79,
                ..after
            },
        ] {
            assert_eq!(
                delta(before, bad).unwrap_err().reason,
                UnavailableReason::CounterRegression
            );
        }
        assert_eq!(
            delta(before, before).unwrap_err().reason,
            UnavailableReason::NotFullyScheduled
        );
        assert_eq!(
            delta(
                before,
                Counts {
                    cycles: before.cycles,
                    ..after
                }
            )
            .unwrap_err()
            .reason,
            UnavailableReason::NoEvents
        );
        let d = delta(
            Counts {
                cycles: u64::MAX - 2,
                instructions: 1,
                enabled: 1,
                running: 1,
            },
            Counts {
                cycles: u64::MAX,
                instructions: 2,
                enabled: 2,
                running: 2,
            },
        )
        .unwrap();
        assert_eq!(d.cycles(), 2);
        assert!(
            delta(
                Counts {
                    cycles: u64::MAX,
                    ..before
                },
                Counts { cycles: 0, ..after }
            )
            .is_err()
        );
    }
    #[test]
    fn actual_owned_fd_partial_acquisition_is_closed_on_error() {
        use std::io::Read;
        use std::os::unix::net::UnixStream;
        let (stream, mut peer) = UnixStream::pair().unwrap();
        peer.set_nonblocking(true).unwrap();
        let mut first = Some(OwnedFd::from(stream));
        let error = acquire_events(|config, leader| {
            if config == PERF_COUNT_HW_CPU_CYCLES {
                assert!(leader.is_none());
                Ok(first.take().unwrap())
            } else {
                assert!(leader.is_some());
                Err(Unavailable::new(
                    UnavailableReason::OsError,
                    "injected member open",
                ))
            }
        })
        .unwrap_err();
        assert_eq!(error.operation, "injected member open");
        // EOF from the actual socket peer proves its returned OwnedFd closed.
        assert_eq!(peer.read(&mut [0u8; 1]).unwrap(), 0);
    }
    #[test]
    fn documented_attr_v0_layout_is_exact() {
        assert_eq!(mem::size_of::<Attr>(), 64);
        assert_eq!(mem::offset_of!(Attr, read_format), 32);
        assert_eq!(mem::offset_of!(Attr, flags), 40);
        assert_eq!(mem::offset_of!(Attr, bp_addr), 56);
        assert_eq!(READ_FORMAT, 15);
    }

    #[cfg(vesper_port)]
    #[test]
    fn vesper_attributes_match_all_linux_providers() {
        use crate::binding::{
            pmu_event_attr, pmu_group_attr, pmu_rdpmc_attr, repr::PerfAttributes,
        };

        fn compare(actual: PerfAttributes, expected: Attr) {
            // The export ABI widens u32 fields to words. Pack them back to
            // v0 widths before comparing to the syscall's native record.
            let bytes = [
                actual.event_type.get().to_le_bytes().as_slice(),
                &actual.size.get().to_le_bytes(),
                &actual.config.to_le_bytes(),
                &actual.sample_period.to_le_bytes(),
                &actual.sample_type.to_le_bytes(),
                &actual.read_format.to_le_bytes(),
                &actual.flags.to_le_bytes(),
                &actual.wakeup_events.get().to_le_bytes(),
                &actual.bp_type.get().to_le_bytes(),
                &actual.bp_addr.to_le_bytes(),
            ]
            .concat();
            // SAFETY: Attr is repr(C), fully initialized and padding-free.
            // The size assertion equals the sum of the ten integer widths.
            const _: () = assert!(
                mem::size_of::<Attr>() == 4 * mem::size_of::<u32>() + 6 * mem::size_of::<u64>()
            );
            let native = unsafe {
                std::slice::from_raw_parts(
                    std::ptr::from_ref(&expected).cast::<u8>(),
                    mem::size_of::<Attr>(),
                )
            };
            assert_eq!(bytes, native);
        }

        let mut cases = 0;
        for leader in [None, Some(0), Some(17)] {
            let first = leader.is_none();
            let bits = (0..u64::BITS).map(|bit| 1u64 << bit);
            for config in bits.chain([0, u64::MAX]) {
                compare(
                    pmu_group_attr(config, first),
                    open_event_attr(config, leader),
                );
                assert_eq!(
                    group_attr_vesper(config, leader),
                    open_event_attr(config, leader)
                );
                let direct = crate::rdpmc::rdpmc_attr(config, leader);
                assert_eq!(crate::rdpmc::rdpmc_attr_vesper(config, leader), direct);
                cases += 2;
                compare(pmu_rdpmc_attr(config, direct.bp_addr, first), direct);
                for event_type in [0, 4, u32::MAX] {
                    for config1 in [0, 3, 1 << 63, u64::MAX] {
                        let event = EventEncoding {
                            event: HardwareEvent::RefCycles,
                            event_type,
                            config,
                            config1,
                            source: "fixture".into(),
                        };
                        compare(
                            pmu_event_attr(event_type, config, config1, first),
                            open_encoded_attr(&event, leader),
                        );
                        assert_eq!(
                            encoded_attr_vesper(&event, leader),
                            open_encoded_attr(&event, leader)
                        );
                        cases += 1;
                    }
                }
            }
        }
        println!("flip-gate differential differences=0 cases={cases}");
    }

    #[test]
    #[ignore = "release timing for Linux attribute construction"]
    fn abba_perf_attributes() {
        use std::{hint::black_box, time::Instant};
        const ROUNDS: usize = 30;
        const SAMPLES: u64 = 50_000;
        let event = EventEncoding {
            event: HardwareEvent::RefCycles,
            event_type: 4,
            config: 0x1234,
            config1: 0x5678,
            source: "fixture".into(),
        };
        let arm = |port: bool| {
            let start = Instant::now();
            for config in 0..SAMPLES {
                let leader = black_box((config % 2 == 0).then_some(17));
                let config = black_box(config);
                let event = black_box(&event);
                if port {
                    black_box(group_attr_vesper(config, leader));
                    black_box(crate::rdpmc::rdpmc_attr_vesper(config, leader));
                    black_box(encoded_attr_vesper(event, leader));
                } else {
                    black_box(open_event_attr(config, leader));
                    black_box(crate::rdpmc::rdpmc_attr(config, leader));
                    black_box(open_encoded_attr(event, leader));
                }
            }
            start.elapsed().as_nanos()
        };
        arm(false);
        arm(true);
        let mut pairs = Vec::with_capacity(ROUNDS);
        for _ in 0..ROUNDS {
            let first = arm(false);
            let candidate = arm(true) + arm(true);
            let reference = first + arm(false);
            pairs.push(format!("{reference}:{candidate}"));
        }
        println!("flip-gate pairs attributes {}", pairs.join(" "));
    }
}

#[cfg(test)]
mod authority_tests {
    use super::*;
    fn group() -> PerfGroup {
        use std::os::unix::net::UnixStream;
        let (leader, member) = UnixStream::pair().unwrap();
        let (process, thread) = identity();
        PerfGroup {
            leader: OwnedFd::from(leader),
            _member: OwnedFd::from(member),
            ids: [11, 22],
            origin: next_origin().unwrap(),
            generation: 0,
            process,
            thread,
            state: State::Disabled,
            _thread_bound: PhantomData,
        }
    }
    fn token(g: &PerfGroup, generation: u64) -> Snapshot {
        Snapshot {
            origin: g.origin,
            generation,
            process: g.process,
            thread: g.thread,
            counts: Counts {
                cycles: 0,
                instructions: 0,
                enabled: 0,
                running: 0,
            },
            _thread_bound: PhantomData,
        }
    }
    #[test]
    fn rejected_fixed_token_owner_preserves_live_generation() {
        let mut group = group();
        group.generation = 7;
        group.state = State::Active(group.generation);
        let mut wrong = token(&group, group.generation);
        wrong.thread = !wrong.thread;
        assert_eq!(
            group.after_window(wrong, completion()).unwrap_err(),
            Unavailable::new(UnavailableReason::ForeignOrStaleToken, "after_window")
        );
        assert_eq!(group.state, State::Active(group.generation));
    }

    #[test]
    fn malformed_extended_shape_does_not_consume_the_real_token() {
        let mut set = PerfEventSet::open_with(&[HardwareEvent::SimdOperations], |event| {
            Err(Unavailable::new(
                UnavailableReason::EventNotExposed,
                event.name(),
            ))
        })
        .unwrap();
        let valid = set.before_window(invocation(), 1).unwrap();
        let wrong = EventSetToken {
            origin: valid.origin,
            generation: valid.generation,
            counts: vec![Err(Unavailable::new(
                UnavailableReason::InvalidRead,
                "fixture",
            ))],
            _thread_bound: PhantomData,
        };
        assert_eq!(
            set.after_window(wrong, completion()).unwrap_err(),
            Unavailable::new(
                UnavailableReason::ForeignOrStaleToken,
                "extended after_window"
            )
        );
        assert_eq!(set.active, Some(valid.generation));
        let delta = set.after_window(valid, completion()).unwrap();
        assert!(matches!(
            delta.get(HardwareEvent::SimdOperations),
            Some(Err(_))
        ));
        assert_eq!(set.active, None);
    }

    fn invocation() -> Invocation {
        Invocation {
            arm: vesper_bench::Arm::Baseline,
            epoch: 0,
            window: 0,
            operation: 0,
            warmup: false,
            layout_offset_bytes: 0,
        }
    }
    fn completion() -> WindowCompletion {
        WindowCompletion {
            invocation: invocation(),
            planned_operations: 1,
            attempted_operations: 1,
            successful_operations: 1,
            body: vesper_bench::BodyStatus::Completed,
            clock: vesper_bench::ClockStatus::Measured(1),
        }
    }
    #[test]
    fn foreign_and_stale_authorities_do_not_touch_current_active_window() {
        let mut a = group();
        let b = group();
        a.state = State::Active(3);
        a.generation = 3;
        assert_eq!(
            a.after_window(token(&b, 3), completion())
                .unwrap_err()
                .reason,
            UnavailableReason::ForeignOrStaleToken
        );
        assert_eq!(a.state, State::Active(3));
        assert_eq!(
            a.after_window(token(&a, 2), completion())
                .unwrap_err()
                .reason,
            UnavailableReason::ForeignOrStaleToken
        );
        assert_eq!(a.state, State::Active(3));
        assert!(matches!(
            a.before_window(invocation(), 1),
            Err(Unavailable {
                reason: UnavailableReason::InvalidState,
                ..
            })
        ));
        assert_eq!(a.state, State::Active(3));
    }
    #[test]
    fn process_thread_mismatch_and_generation_exhaustion_fail_before_io() {
        let mut a = group();
        a.process += 1;
        assert!(matches!(
            a.before_window(invocation(), 1),
            Err(Unavailable {
                reason: UnavailableReason::WrongProcessOrThread,
                ..
            })
        ));
        a.process = identity().0;
        a.thread += 1;
        assert!(matches!(
            a.before_window(invocation(), 1),
            Err(Unavailable {
                reason: UnavailableReason::WrongProcessOrThread,
                ..
            })
        ));
        a.thread = identity().1;
        a.generation = u64::MAX;
        assert!(matches!(
            a.before_window(invocation(), 1),
            Err(Unavailable {
                reason: UnavailableReason::Exhausted,
                ..
            })
        ));
        assert_eq!(a.state, State::Disabled);
    }
    #[test]
    fn disable_error_poisoned_group_cannot_be_reused() {
        // Socket FDs deliberately do not implement the perf ioctl. This checks
        // transition failure only, and can never manufacture provider evidence.
        let mut a = group();
        a.state = State::Active(1);
        a.generation = 1;
        let t = token(&a, 1);
        assert_eq!(
            a.after_window(t, completion()).unwrap_err().reason,
            UnavailableReason::OsError
        );
        assert_eq!(a.state, State::Poisoned);
        assert!(matches!(
            a.before_window(invocation(), 1),
            Err(Unavailable {
                reason: UnavailableReason::InvalidState,
                ..
            })
        ));
    }
}
