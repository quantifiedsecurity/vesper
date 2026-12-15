//! Typed userfaultfd and sealed snapshot operations for the Linux host.
#![deny(unsafe_code)]

use super::host_binding as binding;
#[cfg(test)]
use super::uffd::FaultPage;
use crate::host::{UffdError, UffdProbe, UffdRoute, UffdStats, Unavailable};
#[cfg(test)]
use binding::vesper__aether_2kvm__events__FaultEvent as Event;
#[cfg(test)]
use binding::vesper__aether_2kvm__events__FaultPhase as FaultPhase;
pub(super) use binding::vesper__aether_2kvm__events__FaultSession as FaultSession;
#[cfg(test)]
use binding::vesper__aether_2kvm__uffd__MinorBatch as MinorBatch;
use binding::{
    vesper__aether_2kvm__events__FaultError as FaultError,
    vesper__aether_2kvm__events__NextFault as NextFault,
    vesper__aether_2kvm__hotset__BatchProgress as BatchProgress,
    vesper__aether_2kvm__hotset__CopyRun as CopyRun,
    vesper__aether_2kvm__reader__ReaderResult as ReaderResult,
    vesper__aether_2kvm__region__RegionError as RegionError,
    vesper__aether_2kvm__snapshot__SnapshotError as SnapshotError,
    vesper__aether_2kvm__uffd__MissingStep as MissingStep,
    vesper__aether_2kvm__uffd__PageResolution as Resolution,
    vesper__aether_2kvm__uffd__UffdAction as Action,
    vesper__aether_2kvm__userfaultfd__UffdError as Error,
    vesper__aether_2kvm__userfaultfd__UffdRoute as Route,
};
use std::os::fd::{AsRawFd, RawFd};
use std::sync::atomic::{AtomicBool, Ordering};

fn route(value: Route) -> UffdRoute {
    match value {
        Route::Syscall => UffdRoute::Syscall,
        Route::SyscallUserModeOnly => UffdRoute::SyscallUserModeOnly,
        Route::DevNode => UffdRoute::DevNode,
    }
}

fn unavailable(
    error: Error,
    unprivileged_userfaultfd: Option<u8>,
    cap_sys_ptrace: bool,
) -> Unavailable {
    match error {
        Error::NoSyscall => Unavailable::MissingFeature("userfaultfd(2)"),
        Error::Denied(errno) => Unavailable::UserfaultfdDenied {
            unprivileged_userfaultfd,
            cap_sys_ptrace,
            errno: errno as i32,
        },
        Error::ApiRefused(errno) => Unavailable::KernelRefused {
            op: "UFFDIO_API",
            errno: errno as i32,
        },
        Error::NoRegister => Unavailable::MissingFeature("UFFDIO_REGISTER"),
        Error::NoMinorShmem => Unavailable::MissingFeature("UFFD_FEATURE_MINOR_SHMEM"),
        Error::NoMinorHugetlbfs => Unavailable::MissingFeature("UFFD_FEATURE_MINOR_HUGETLBFS"),
    }
}

/// Reads the Linux sysctl and effective capabilities and probes UFFDIO_API.
pub fn probe_userfaultfd() -> UffdProbe {
    let probe = binding::host_uffd_probe();
    let unprivileged_userfaultfd = probe.unprivileged_userfaultfd;
    let cap_sys_ptrace = probe.cap_sys_ptrace;
    let route = probe
        .route
        .map(route)
        .map_err(|error| unavailable(error, unprivileged_userfaultfd, cap_sys_ptrace));
    UffdProbe {
        unprivileged_userfaultfd,
        cap_sys_ptrace,
        route,
    }
}

/// On success the caller adopts the freshly opened userfaultfd.
#[cfg(test)]
pub(super) fn open_ready(features: u64) -> Result<(RawFd, UffdRoute), Unavailable> {
    let probe = probe_userfaultfd();
    probe.route?;
    binding::host_uffd_open(features)
        .map(|(fd, value)| (fd, route(value)))
        .map_err(|error| unavailable(error, probe.unprivileged_userfaultfd, probe.cap_sys_ptrace))
}

pub(super) fn frame_of(address: usize) -> Option<u64> {
    binding::host_frame_number(address as u64)
}

/// Free 2 MiB pages in the host pool, if reported by Linux.
pub fn free_huge_pages() -> Option<u64> {
    binding::host_free_huge_pages()
}

/// On success the caller adopts the userfaultfd and the private mapping.
pub(super) fn register_memory(
    len: usize,
    kind: Mapping,
    backing: RawFd,
) -> Result<(binding::HostRegion, UffdRoute), UffdError> {
    let probe = probe_userfaultfd();
    probe.route?;
    let region = binding::host_region(len as u64, backing, kind).map_err(|error| match error {
        RegionError::InvalidRegistration => UffdError::InvalidRegion,
        RegionError::OpenFailed(err) => UffdError::Unavailable(unavailable(
            err,
            probe.unprivileged_userfaultfd,
            probe.cap_sys_ptrace,
        )),
        RegionError::MappingFailed(errno) => UffdError::Os {
            op: "mmap",
            errno: errno as i32,
        },
        RegionError::WatchFailed(errno) => UffdError::Os {
            op: "UFFDIO_REGISTER",
            errno: errno as i32,
        },
        RegionError::MissingOps(minor) => {
            UffdError::Unavailable(Unavailable::MissingFeature(if minor {
                "UFFDIO_CONTINUE"
            } else {
                "UFFDIO_COPY/UFFDIO_ZEROPAGE"
            }))
        }
    })?;
    Ok((region, route(region.route)))
}

#[test]
fn registration_rejects_invalid_layouts_before_open() {
    let page = crate::PAGE_BYTES as u64;
    for (kind, len) in [
        (Mapping::SharedWriter, page),
        (Mapping::PrivateCopy, page),
        (Mapping::LazyCopy, page - 1),
        (Mapping::LazyAnonymous, 0),
    ] {
        assert!(matches!(
            binding::host_region(len, -1, kind),
            Err(RegionError::InvalidRegistration)
        ));
    }
}

#[cfg(test)]
pub(super) fn register_range(fd: RawFd, start: u64, len: u64, minor: bool) -> Result<bool, i32> {
    binding::host_uffd_register(fd, start, len, minor).map_err(|errno| errno as i32)
}

#[cfg(test)]
fn range(fd: RawFd, start: u64, len: u64, action: Action) -> Result<(), i32> {
    match binding::host_uffd_range(fd, start, len, action) {
        Ok(true) => Ok(()),
        Ok(false) => Err(libc::EIO), // A short successful mapping cannot resolve the fault.
        Err(errno) => Err(errno as i32),
    }
}

#[cfg(test)]
pub(super) fn copy_range(fd: RawFd, start: u64, bytes: &[u8]) -> Result<(), i32> {
    // UFFDIO_COPY reads synchronously. Keep the source borrowed across
    // the call and derive its pointer and length from the same slice.
    range(
        fd,
        start,
        bytes.len() as u64,
        Action::CopyFrom(bytes.as_ptr() as u64),
    )
}

#[cfg(test)]
pub(super) fn zero_page(fd: RawFd, start: u64) -> Result<(), i32> {
    range(fd, start, crate::PAGE_BYTES as u64, Action::ZeroPage)
}

#[cfg(test)]
pub(super) fn continue_range(fd: RawFd, start: u64, len: u64) -> Result<(), i32> {
    range(fd, start, len, Action::ContinueRange)
}

#[cfg(test)]
pub(super) fn wake_range(fd: RawFd, start: u64, len: u64) -> Result<(), i32> {
    range(fd, start, len, Action::WakeRange)
}

#[cfg(test)]
pub(super) fn unregister_range(fd: RawFd, start: u64, len: u64) -> Result<(), i32> {
    range(fd, start, len, Action::Unregister)
}

#[cfg(test)]
pub(super) fn resolve_page(
    fd: RawFd,
    dst: u64,
    page: FaultPage<'_>,
    stats: &mut UffdStats,
) -> Result<(), UffdError> {
    // The source, whether owned or borrowed, is live for this synchronous call.
    let (granule, action) = match page {
        FaultPage::Zero => (crate::PAGE_BYTES as u64, Action::ZeroPage),
        FaultPage::Copy(bytes) => (
            crate::PAGE_BYTES as u64,
            Action::CopyFrom(bytes.as_ptr() as u64),
        ),
        FaultPage::Continue(len) => (len, Action::ContinueRange),
    };
    match binding::host_resolve_page(fd, dst, granule, action) {
        Resolution::Copied => stats.copied += 1,
        Resolution::Continued => stats.continued += 1,
        Resolution::Zeroed => stats.zeroed += 1,
        Resolution::Raced => stats.raced += 1,
        error => {
            if matches!(error, Resolution::WakeFailed(_)) {
                stats.raced += 1;
            }
            return Err(resolution_error(error));
        }
    }
    Ok(())
}

fn resolution_error(error: Resolution) -> UffdError {
    match error {
        Resolution::ResolveFailed(errno) => UffdError::Os {
            op: "UFFDIO_COPY/ZEROPAGE/CONTINUE",
            errno: errno as i32,
        },
        Resolution::WakeFailed(errno) => UffdError::Os {
            op: "UFFDIO_WAKE",
            errno: errno as i32,
        },
        _ => UffdError::InvalidRegion,
    }
}

pub(super) fn cancel_faults(fd: RawFd, base: u64, len: u64) {
    let _ = binding::host_cancel_faults(fd, base, len);
}

fn target_error(error: FaultError, address: u64) -> UffdError {
    match error {
        FaultError::BadGranule => UffdError::InvalidRegion,
        FaultError::BudgetExhausted => UffdError::FaultBudget,
        FaultError::OutsideRegion => UffdError::FaultOutsideRegion { address },
    }
}

#[cfg(test)]
fn next_fault(
    session: FaultSession,
    phase: &mut FaultPhase,
    served: u64,
) -> Result<Option<(usize, u64)>, UffdError> {
    match binding::host_next_fault(session, *phase, served) {
        NextFault::PendingPage(index, dst, next) => {
            *phase = next;
            Ok(Some((index as usize, dst)))
        }
        NextFault::Stopped => Ok(None),
        error => Err(fault_error(error)),
    }
}

fn fault_error(error: NextFault) -> UffdError {
    match error {
        NextFault::PollFailed(errno) => UffdError::Os {
            op: "ppoll",
            errno: errno as i32,
        },
        NextFault::ReadFailed(errno) => UffdError::Os {
            op: "read(userfaultfd)",
            errno: errno as i32,
        },
        NextFault::TruncatedEvent => UffdError::Os {
            op: "short read(userfaultfd)",
            errno: 0,
        },
        NextFault::WrongEvent(kind) => UffdError::UnexpectedEvent(kind),
        NextFault::TargetError(error, address) => target_error(error, address),
        NextFault::PendingPage(..) | NextFault::Stopped => UffdError::InvalidRegion,
    }
}

// Vesper owns the poll/drain state and the pending destination. Keep
// each borrowed or owned page live until its synchronous delivery.
pub(super) fn serve_missing(
    session: FaultSession,
    source: &impl crate::page_source::PageSource,
) -> Result<(UffdStats, Vec<usize>), UffdError> {
    let mut state = binding::host_missing_begin();
    let mut order = Vec::new();
    loop {
        let index = match binding::host_serve_missing(session, &mut state, None) {
            MissingStep::NeedFill(index) => index as usize,
            MissingStep::Finished => break,
            MissingStep::EventError(error) => return Err(fault_error(error)),
            _ => return Err(UffdError::InvalidRegion),
        };
        let fill = source
            .fill(index)
            .map_err(|error| UffdError::Source { index, error })?;
        let action = fill.bytes().map_or(Action::ZeroPage, |page| {
            Action::CopyFrom(page.as_ptr() as u64)
        });
        match binding::host_serve_missing(session, &mut state, Some(action)) {
            MissingStep::Delivered => order.push(index),
            MissingStep::FillError(error) => return Err(resolution_error(error)),
            _ => return Err(UffdError::InvalidRegion),
        }
    }
    let stats = state.stats;
    Ok((
        UffdStats {
            faults: stats.faults,
            copied: stats.copied,
            zeroed: stats.zeroed,
            raced: stats.raced,
            continued: stats.continued,
            prefetched: stats.prefetched,
        },
        order,
    ))
}

#[cfg(test)]
fn minor_error(batch: MinorBatch) -> UffdError {
    match batch {
        MinorBatch::FaultFailure(error) => fault_error(error),
        MinorBatch::ContinueFailure(error) => resolution_error(error),
        _ => UffdError::InvalidRegion,
    }
}

fn page_addresses(pages: &[Option<&[u8; crate::PAGE_BYTES]>]) -> Vec<u64> {
    pages
        .iter()
        .map(|page| page.map_or(0, |bytes| bytes.as_ptr() as u64))
        .collect()
}

// The touching closure stays on the caller's thread. Stop and join the
// reader before releasing either descriptor or the immutable source
// table, including on panic. MINOR needs no table.
pub(super) fn run_reader<R>(
    session: FaultSession,
    unregistered: &AtomicBool,
    pages: &[Option<&[u8; crate::PAGE_BYTES]>],
    touch: impl FnOnce() -> R,
) -> Result<(R, UffdStats, Vec<usize>), UffdError> {
    let table = page_addresses(pages);
    let address = if table.is_empty() {
        0
    } else {
        table.as_ptr() as u64
    };
    let worker =
        binding::host_reader_start(session, address, table.len() as u64).map_err(|errno| {
            UffdError::Os {
                op: "start userfaultfd reader",
                errno: errno as i32,
            }
        })?;
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(touch));
    let outcome = match binding::host_reader_join(worker) {
        // Only this call owns the joinable thread. Failure to establish
        // that it stopped makes releasing the borrowed mappings unsound.
        ReaderResult::JoinFailed(_) => std::process::abort(),
        ReaderResult::Recorded(count, raced, copied, zeroed) => Ok((count, raced, copied, zeroed)),
        ReaderResult::FaultRejected(event) => Err(fault_error(event)),
        ReaderResult::ResolutionRejected(error) => Err(resolution_error(error)),
        ReaderResult::InvalidReader => Err(UffdError::InvalidRegion),
        ReaderResult::MapFailed(errno) => Err(UffdError::Os {
            op: "mmap(fault order)",
            errno: errno as i32,
        }),
    };
    drop(table);
    if outcome.is_err() {
        // The worker already unregistered and woke any blocked touchers.
        unregistered.store(true, Ordering::SeqCst);
    }
    let count = match (&outcome, &result) {
        (Ok((count, ..)), Ok(_)) => *count as usize,
        _ => 0,
    };
    let mut order = vec![0; count];
    let collected = binding::host_reader_collect(worker, &mut order);
    let value = result.unwrap_or_else(|panic| std::panic::resume_unwind(panic));
    let (faults, raced, copied, zeroed) = outcome?;
    let continued = if session.minor {
        faults.saturating_sub(raced)
    } else {
        0
    };
    if !collected
        || raced
            .checked_add(copied)
            .and_then(|n| n.checked_add(zeroed))
            .and_then(|n| n.checked_add(continued))
            != Some(faults)
    {
        return Err(UffdError::InvalidRegion);
    }
    let stats = UffdStats {
        faults,
        raced,
        copied,
        zeroed,
        continued,
        ..UffdStats::default()
    };
    Ok((
        value,
        stats,
        order.into_iter().map(|i| i as usize).collect(),
    ))
}

// Keep the synchronous batch interface as a differential oracle.
#[cfg(test)]
const MINOR_BATCH_PAGES: usize = 64;

#[cfg(test)]
pub(super) fn serve_minor(session: FaultSession) -> Result<(UffdStats, Vec<usize>), UffdError> {
    let mut phase = FaultPhase::Waiting;
    let mut stats = UffdStats::default();
    let mut order = Vec::new();
    let mut pages = [0; MINOR_BATCH_PAGES];
    loop {
        let (length, raced, next) =
            match binding::host_serve_minor(session, phase, stats.faults, &mut pages) {
                MinorBatch::MorePages(next, raced) => (pages.len(), raced, Some(next)),
                MinorBatch::EndSession(count, raced) => (count as usize, raced, None),
                other => return Err(minor_error(other)),
            };
        let indices = pages.get(..length).ok_or(UffdError::InvalidRegion)?;
        order.extend(indices.iter().map(|&index| index as usize));
        stats.faults += length as u64;
        stats.raced += raced;
        stats.continued += length as u64 - raced;
        let Some(next) = next else {
            return Ok((stats, order));
        };
        phase = next;
    }
}

#[cfg(test)]
const PAGEFAULT: u8 = 0x12;

#[cfg(test)]
fn send_fault(writer: &std::os::unix::net::UnixDatagram, address: u64, minor: bool) {
    const MESSAGE_BYTES: usize = 32;
    const FLAGS: usize = 8;
    const MINOR: u8 = 4;
    const ADDRESS: usize = 16;
    let mut message = [0u8; MESSAGE_BYTES];
    message[0] = PAGEFAULT;
    if minor {
        message[FLAGS] = MINOR;
    }
    message[ADDRESS..ADDRESS + size_of::<u64>()].copy_from_slice(&address.to_le_bytes());
    writer.send(&message).unwrap();
}

#[test]
fn pending_faults_drain_before_stop() {
    use std::os::unix::net::UnixDatagram;
    const PAGE: u64 = crate::PAGE_BYTES as u64;
    let (fault, writer) = UnixDatagram::pair().unwrap();
    let (stop, signal) = UnixDatagram::pair().unwrap();
    fault.set_nonblocking(true).unwrap();
    let session = FaultSession {
        fd: fault.as_raw_fd(),
        stop: stop.as_raw_fd(),
        minor: false,
        base: PAGE,
        capacity: PAGE + PAGE,
        granule: PAGE,
        budget: 2,
    };
    let send = |address| send_fault(&writer, address, session.minor);
    let mut phase = FaultPhase::Waiting;
    signal.send(&[1]).unwrap();
    let second = session.base + PAGE;
    send(second + 1);
    send(session.base);
    assert_eq!(next_fault(session, &mut phase, 0), Ok(Some((1, second))));
    assert_eq!(phase, FaultPhase::Stopping);
    assert_eq!(
        next_fault(session, &mut phase, 1),
        Ok(Some((0, session.base)))
    );
    assert_eq!(next_fault(session, &mut phase, 2), Ok(None));
    phase = FaultPhase::Waiting;
    send(second);
    assert_eq!(
        next_fault(session, &mut phase, 2),
        Err(UffdError::FaultBudget)
    );
    send(1);
    assert_eq!(
        next_fault(session, &mut phase, 0),
        Err(UffdError::FaultOutsideRegion { address: 1 })
    );
    writer.send(&[0]).unwrap();
    assert_eq!(
        next_fault(session, &mut phase, 0),
        Err(UffdError::Os {
            op: "short read(userfaultfd)",
            errno: 0
        })
    );
    assert_eq!(next_fault(session, &mut phase, 0), Ok(None));
}

#[test]
fn missing_session_requires_exactly_one_fill_per_event() {
    use std::os::unix::net::UnixDatagram;
    let (fault, writer) = UnixDatagram::pair().unwrap();
    let (stop, signal) = UnixDatagram::pair().unwrap();
    fault.set_nonblocking(true).unwrap();
    let page = crate::PAGE_BYTES as u64;
    let session = FaultSession {
        fd: fault.as_raw_fd(),
        stop: stop.as_raw_fd(),
        minor: false,
        base: page,
        capacity: page + page,
        granule: page,
        budget: 1,
    };
    signal.send(&[1]).unwrap();
    let mut state = binding::host_missing_begin();
    for invalid in [
        FaultSession {
            minor: true,
            ..session
        },
        FaultSession {
            stop: session.fd,
            ..session
        },
        FaultSession {
            capacity: 0,
            ..session
        },
        FaultSession {
            granule: page + page,
            ..session
        },
    ] {
        assert_eq!(
            binding::host_serve_missing(invalid, &mut state, None),
            MissingStep::InvalidStep
        );
    }
    let step = |state: &mut _, fill| binding::host_serve_missing(session, state, fill);
    assert_eq!(
        step(&mut state, Some(Action::ZeroPage)),
        MissingStep::InvalidStep
    );
    send_fault(&writer, session.base + page + 1, false);
    assert_eq!(step(&mut state, None), MissingStep::NeedFill(1));
    assert_eq!(step(&mut state, None), MissingStep::InvalidStep);
    assert_eq!(
        step(&mut state, Some(Action::ContinueRange)),
        MissingStep::InvalidStep
    );
    // The event came from a datagram socket, not a real userfaultfd.
    assert_eq!(
        step(&mut state, Some(Action::ZeroPage)),
        MissingStep::FillError(Resolution::ResolveFailed(libc::ENOTTY as u32))
    );
    assert_eq!(state.stats.faults, 0);
    assert_eq!(step(&mut state, None), MissingStep::InvalidStep);
    let mut state = binding::host_missing_begin();
    assert_eq!(step(&mut state, None), MissingStep::Finished);
    assert_eq!(step(&mut state, None), MissingStep::InvalidStep);
}

#[test]
fn resident_reader_rejects_invalid_tables_and_matches_missing_errors() {
    use std::os::unix::net::UnixDatagram;
    let (fault, writer) = UnixDatagram::pair().unwrap();
    let (stop, signal) = UnixDatagram::pair().unwrap();
    fault.set_nonblocking(true).unwrap();
    signal.send(&[1]).unwrap();
    let page = crate::PAGE_BYTES as u64;
    let session = FaultSession {
        fd: fault.as_raw_fd(),
        stop: stop.as_raw_fd(),
        minor: false,
        base: page,
        capacity: page,
        granule: page,
        budget: 1,
    };
    let table = [0u64];
    let addr = table.as_ptr() as u64;
    for (minor, address, length) in [
        (false, 0, 1),
        (false, addr, 0),
        (false, addr, 2),
        (false, addr + 1, 1),
        (false, 0u64.wrapping_sub(size_of::<u64>() as u64), 1),
        (true, addr, 1),
    ] {
        assert_eq!(
            binding::host_reader_start(FaultSession { minor, ..session }, address, length),
            Err(libc::EINVAL as u32)
        );
    }
    for (address, minor, expected) in [
        (0, false, UffdError::FaultOutsideRegion { address: 0 }),
        (page, true, UffdError::UnexpectedEvent(PAGEFAULT)),
        (
            page,
            false,
            UffdError::Os {
                op: "UFFDIO_COPY/ZEROPAGE/CONTINUE",
                errno: libc::ENOTTY,
            },
        ),
    ] {
        send_fault(&writer, address, minor);
        let unregistered = AtomicBool::new(false);
        assert_eq!(
            run_reader(session, &unregistered, &[None], || ()),
            Err(expected)
        );
        assert!(unregistered.load(Ordering::SeqCst));
    }
}

#[test]
fn minor_batch_validates_before_poll_and_drains_before_stop() {
    use std::os::unix::net::UnixDatagram;
    let (fault, writer) = UnixDatagram::pair().unwrap();
    let (stop, signal) = UnixDatagram::pair().unwrap();
    fault.set_nonblocking(true).unwrap();
    let page = crate::PAGE_BYTES as u64;
    let session = FaultSession {
        fd: fault.as_raw_fd(),
        stop: stop.as_raw_fd(),
        minor: true,
        base: page,
        capacity: page,
        granule: page,
        budget: 1,
    };
    signal.send(&[1]).unwrap();
    assert_eq!(
        binding::host_serve_minor(session, FaultPhase::Waiting, 0, &mut []),
        MinorBatch::InvalidSession
    );
    for bad in [
        FaultSession {
            minor: false,
            ..session
        },
        FaultSession {
            stop: session.fd,
            ..session
        },
        FaultSession {
            capacity: 0,
            ..session
        },
    ] {
        assert_eq!(serve_minor(bad), Err(UffdError::InvalidRegion));
        assert_eq!(
            binding::host_reader_start(bad, 0, 0),
            Err(libc::EINVAL as u32)
        );
    }
    send_fault(&writer, page, false);
    assert_eq!(
        serve_minor(session),
        Err(UffdError::UnexpectedEvent(PAGEFAULT))
    );
    send_fault(&writer, 0, true);
    assert_eq!(
        serve_minor(session),
        Err(UffdError::FaultOutsideRegion { address: 0 })
    );
    send_fault(&writer, page, true);
    assert_eq!(
        serve_minor(FaultSession {
            budget: 0,
            ..session
        }),
        Err(UffdError::FaultBudget)
    );
    // Valid event, but a socket cannot perform UFFDIO_CONTINUE.
    send_fault(&writer, page, true);
    assert_eq!(
        serve_minor(session),
        Err(UffdError::Os {
            op: "UFFDIO_COPY/ZEROPAGE/CONTINUE",
            errno: libc::ENOTTY,
        })
    );
    assert_eq!(serve_minor(session), Ok((UffdStats::default(), vec![])));

    // Both descriptors are already readable on entry. A stop must not
    // hide a queued fault or its typed failure in either implementation.
    for (address, minor, budget) in [
        (page, false, 1),
        (0, true, 1),
        (page, true, 0),
        (page, true, 1),
    ] {
        let current = FaultSession { budget, ..session };
        send_fault(&writer, address, minor);
        let expected = serve_minor(current).unwrap_err();
        send_fault(&writer, address, minor);
        let unregistered = AtomicBool::new(false);
        assert_eq!(
            run_reader(current, &unregistered, &[], || ()),
            Err(expected)
        );
        assert!(unregistered.load(Ordering::SeqCst));
    }
    let unregistered = AtomicBool::new(false);
    writer.send(&[0]).unwrap();
    let expected = serve_minor(session).unwrap_err();
    writer.send(&[0]).unwrap();
    assert_eq!(
        run_reader(session, &unregistered, &[], || ()),
        Err(expected)
    );
    assert!(unregistered.load(Ordering::SeqCst));
    let clean = AtomicBool::new(false);
    assert_eq!(
        run_reader(session, &clean, &[], || 7),
        Ok((7, UffdStats::default(), vec![]))
    );
    assert!(!clean.load(Ordering::SeqCst));
}

#[cfg(test)]
pub(super) fn wait_faults(fd: RawFd, stop: RawFd) -> Result<(bool, bool), UffdError> {
    binding::host_uffd_wait(fd, stop).map_err(|errno| UffdError::Os {
        op: "ppoll",
        errno: errno as i32,
    })
}

#[cfg(test)]
pub(super) fn read_fault(fd: RawFd, minor: bool) -> Result<Option<u64>, UffdError> {
    match binding::host_uffd_read(fd, minor) {
        Event::Address(address) => Ok(Some(address)),
        Event::RetryRead => Ok(None),
        Event::ShortRead => Err(UffdError::Os {
            op: "short read(userfaultfd)",
            errno: 0,
        }),
        Event::ReadError(errno) => Err(UffdError::Os {
            op: "read(userfaultfd)",
            errno: errno as i32,
        }),
        Event::UnexpectedEvent(kind) => Err(UffdError::UnexpectedEvent(kind)),
    }
}

fn snapshot_error(error: SnapshotError, huge: bool) -> UffdError {
    let huge_error = |op, errno| {
        UffdError::Unavailable(Unavailable::HugePages {
            op,
            errno,
            free: free_huge_pages(),
        })
    };
    let (op, errno) = match error {
        SnapshotError::InvalidSize => return UffdError::InvalidRegion,
        SnapshotError::CreateMemfd(e) if huge => {
            return huge_error("memfd_create(MFD_HUGETLB)", e as i32);
        }
        SnapshotError::CreateMemfd(e) => ("memfd_create", e),
        SnapshotError::ResizeMemfd(e) => ("ftruncate(memfd)", e),
        SnapshotError::AllocateMemfd(e) if huge => {
            return huge_error("fallocate(hugetlb memfd)", e as i32);
        }
        SnapshotError::AllocateMemfd(e) => ("fallocate(memfd)", e),
        SnapshotError::MapMemfd(e) => ("mmap", e),
        SnapshotError::WriteMemfd(e) => ("pwrite(memfd)", e),
        SnapshotError::AddSeals(e) => ("F_ADD_SEALS", e),
        SnapshotError::GetSeals(e) => ("F_GET_SEALS", e),
    };
    UffdError::Os {
        op,
        errno: errno as i32,
    }
}

pub(super) fn allocate_snapshot(length: u64, huge: bool) -> Result<RawFd, UffdError> {
    binding::host_snapshot_allocate(length, huge).map_err(|error| snapshot_error(error, huge))
}

pub(super) fn snapshot_resident(
    pages: &[Option<&[u8; crate::PAGE_BYTES]>],
    prefer_huge: bool,
) -> Result<(RawFd, bool), UffdError> {
    binding::host_snapshot_resident(&page_addresses(pages), prefer_huge)
        .map_err(|error| snapshot_error(error, false))
}

pub(super) fn allocate_preferred(length: u64) -> Result<(RawFd, bool), UffdError> {
    binding::host_snapshot_preferred(length).map_err(|error| snapshot_error(error, false))
}

pub(super) fn snapshot_try_write(fd: RawFd) -> Option<i32> {
    binding::host_snapshot_try_write(fd).map(|errno| errno as i32)
}

pub(super) fn seal_snapshot(fd: RawFd) -> Result<u32, UffdError> {
    binding::host_snapshot_seal(fd).map_err(|error| snapshot_error(error, false))
}

pub(super) fn snapshot_seals(fd: RawFd) -> Result<u32, UffdError> {
    binding::host_snapshot_seals(fd).map_err(|error| snapshot_error(error, false))
}

pub(super) use binding::vesper__aether_2kvm__snapshot__GuestMapping as Mapping;

pub(super) fn mmap(len: usize, kind: Mapping, fd: RawFd) -> Result<usize, UffdError> {
    binding::host_map_guest(fd, len as u64, kind)
        .map(|base| base as usize)
        .map_err(|errno| UffdError::Os {
            op: "mmap",
            errno: errno as i32,
        })
}

/// A private handle to a writable shared mapping. The file and mapping
/// are owned only by the snapshot builder until sealing.
pub(super) struct SharedWriter {
    base: u64,
    capacity: u64,
}

impl SharedWriter {
    pub(super) fn new(file: &std::fs::File, len: usize) -> Result<Self, UffdError> {
        let base = mmap(len, Mapping::SharedWriter, file.as_raw_fd())?;
        Ok(Self {
            base: base as u64,
            capacity: len as u64,
        })
    }

    pub(super) fn write_page(
        &mut self,
        index: usize,
        page: &[u8; crate::PAGE_BYTES],
    ) -> Result<(), UffdError> {
        if binding::host_snapshot_copy(self.base, self.capacity, index as u64, page) {
            Ok(())
        } else {
            Err(UffdError::InvalidRegion)
        }
    }
}

impl Drop for SharedWriter {
    fn drop(&mut self) {
        let _ = binding::host_unmap_guest(self.base, self.capacity);
    }
}

pub(super) fn snapshot_write_page(
    file: &std::fs::File,
    index: usize,
    page: &[u8; crate::PAGE_BYTES],
) -> Result<(), UffdError> {
    binding::host_snapshot_write(file.as_raw_fd(), index as u64, page).map_err(|errno| {
        UffdError::Os {
            op: "pwrite(memfd)",
            errno: errno as i32,
        }
    })
}

pub(super) fn snapshot_read_page(
    file: &std::fs::File,
    index: usize,
    page: &mut [u8; crate::PAGE_BYTES],
) -> Result<(), UffdError> {
    binding::host_snapshot_read(file.as_raw_fd(), index as u64, page).map_err(|errno| {
        UffdError::Os {
            op: "pread(memfd)",
            errno: errno as i32,
        }
    })
}

pub(super) fn new_stop() -> Result<RawFd, UffdError> {
    binding::host_stop_new().map_err(|errno| UffdError::Os {
        op: "eventfd",
        errno: errno as i32,
    })
}

pub(super) fn notify_stop(fd: RawFd) -> bool {
    binding::host_stop_notify(fd)
}

#[cfg(test)]
pub(super) fn fault_target(
    base: usize,
    len: usize,
    granule: usize,
    address: u64,
    served: u64,
    budget: u64,
) -> Result<(usize, u64), UffdError> {
    binding::host_fault_target(
        base as u64,
        len as u64,
        granule as u64,
        address,
        served,
        budget,
    )
    .map(|(index, dst)| (index as usize, dst))
    .map_err(|error| target_error(error, address))
}

/// Retain the source borrow for one staging operation. No ioctl may run
/// until every callback in this contiguous run has succeeded.
pub(super) fn prepare_copy<S: crate::page_source::PageSource>(
    base: u64,
    capacity: u64,
    source: &S,
    run: crate::hotset::PageRun,
    batch: &mut [u8],
) -> Result<(u64, usize), UffdError> {
    let plan = CopyRun {
        base,
        capacity,
        start: run.start as u64,
        pages: run.pages as u64,
    };
    for position in 0..run.pages {
        let index = run.start + position;
        let fill = source
            .fill(index)
            .map_err(|error| UffdError::Source { index, error })?;
        let page = fill.bytes().map_or(&[][..], |bytes| bytes.as_slice());
        match binding::host_stage_copy_page(plan, position as u64, page, batch) {
            BatchProgress::Staged => {}
            BatchProgress::Ready(dst, len) if position + 1 == run.pages => {
                return Ok((dst, len as usize));
            }
            _ => return Err(UffdError::InvalidRegion),
        }
    }
    Err(UffdError::InvalidRegion)
}

#[test]
fn resident_tables_are_validated_before_submission() {
    let page = crate::PAGE_SIZE_4K;
    let invalid = libc::EINVAL as u32;
    assert_eq!(
        binding::host_snapshot_resident(&[], false),
        Err(SnapshotError::InvalidSize)
    );
    assert_eq!(
        binding::host_snapshot_resident(&[u64::MAX], true),
        Err(SnapshotError::InvalidSize)
    );
    let prefetch = |table: &[u64], pages: &[u64]| {
        binding::host_prefetch_resident(-1, page, 2 * page, table, pages)
    };
    assert_eq!(prefetch(&[0, 0], &[]), Ok((0, 0)));
    assert_eq!(prefetch(&[0], &[0]), Err(invalid));
    assert_eq!(prefetch(&[0, u64::MAX], &[0, 1]), Err(invalid));
    for bad in [[0, 2], [0, 0], [1, 0]] {
        assert_eq!(prefetch(&[0, 0], &bad), Err(invalid));
    }
    assert_eq!(prefetch(&[0, 0], &[0, 1]), Err(libc::EBADF as u32));
}

#[test]
fn staging_validates_the_entire_copy_run_before_mutating_the_buffer() {
    use crate::{PAGE_BYTES, PAGE_SIZE_4K};

    let valid = CopyRun {
        base: PAGE_SIZE_4K,
        capacity: 4 * PAGE_SIZE_4K,
        start: 2,
        pages: 2,
    };
    let bytes = [0xa5; PAGE_BYTES];
    let sentinel = [0x5a; 2 * PAGE_BYTES];
    let mut batch = sentinel;
    for plan in [
        CopyRun { base: 1, ..valid },
        CopyRun {
            base: u64::MAX - PAGE_SIZE_4K + 1,
            ..valid
        },
        CopyRun {
            capacity: 0,
            ..valid
        },
        CopyRun { start: 3, ..valid },
        CopyRun {
            start: u64::MAX,
            ..valid
        },
        CopyRun { pages: 0, ..valid },
        CopyRun {
            pages: u64::MAX,
            ..valid
        },
    ] {
        assert!(matches!(
            binding::host_stage_copy_page(plan, 0, &bytes, &mut batch),
            BatchProgress::InvalidBatch
        ));
        assert_eq!(batch, sentinel);
    }
    assert!(matches!(
        binding::host_stage_copy_page(valid, 0, &bytes[..PAGE_BYTES - 1], &mut batch),
        BatchProgress::InvalidBatch
    ));
    assert!(matches!(
        binding::host_stage_copy_page(valid, 2, &bytes, &mut batch),
        BatchProgress::InvalidBatch
    ));
    assert!(matches!(
        binding::host_stage_copy_page(valid, 0, &bytes, &mut batch[..PAGE_BYTES]),
        BatchProgress::InvalidBatch
    ));
    assert_eq!(batch, sentinel);
    assert!(matches!(
        binding::host_stage_copy_page(valid, 0, &bytes, &mut batch),
        BatchProgress::Staged
    ));
    assert_eq!(&batch[..PAGE_BYTES], bytes);
    assert_eq!(&batch[PAGE_BYTES..], &sentinel[PAGE_BYTES..]);
    assert!(matches!(
        binding::host_stage_copy_page(valid, 1, &[], &mut batch),
        BatchProgress::Ready(dst, len) if dst == 3 * PAGE_SIZE_4K && len == 2 * PAGE_SIZE_4K
    ));
    assert_eq!(&batch[..PAGE_BYTES], bytes);
    assert_eq!(&batch[PAGE_BYTES..], [0; PAGE_BYTES]);
}

pub(super) fn prefetch_range(
    fd: RawFd,
    start: u64,
    length: usize,
    granule: usize,
    source: Option<&[u8]>,
) -> Result<(u64, u64), i32> {
    let action = match source {
        Some(bytes) if bytes.len() == length => Action::CopyFrom(bytes.as_ptr() as u64),
        Some(_) => return Err(libc::EINVAL),
        None => Action::ContinueRange,
    };
    // The source slice is live across the whole call, including retries.
    binding::host_prefetch_range(fd, start, length as u64, granule as u64, action)
        .map_err(|errno| errno as i32)
}

pub(super) fn prefetch_resident(
    fd: RawFd,
    base: usize,
    length: usize,
    source: &[Option<&[u8; crate::PAGE_BYTES]>],
    hot: &crate::hotset::HotSet,
) -> Result<UffdStats, UffdError> {
    let pages: Vec<u64> = hot.pages().iter().map(|&page| page as u64).collect();
    let (mapped, raced) = binding::host_prefetch_resident(
        fd,
        base as u64,
        length as u64,
        &page_addresses(source),
        &pages,
    )
    .map_err(|errno| UffdError::Os {
        op: "UFFDIO_COPY (prefetch)",
        errno: errno as i32,
    })?;
    Ok(UffdStats {
        copied: mapped,
        prefetched: mapped,
        raced,
        ..UffdStats::default()
    })
}

pub(super) fn prefetch_minor(
    fd: RawFd,
    base: usize,
    length: usize,
    granule: usize,
    hot: &crate::hotset::HotSet,
) -> Result<crate::host::UffdStats, UffdError> {
    let pages: Vec<u64> = hot.pages().iter().map(|&page| page as u64).collect();
    let (mapped, raced) =
        binding::host_prefetch_minor(fd, base as u64, length as u64, granule as u64, &pages)
            .map_err(|errno| UffdError::Os {
                op: "UFFDIO_CONTINUE (prefetch)",
                errno: errno as i32,
            })?;
    Ok(crate::host::UffdStats {
        continued: mapped,
        prefetched: mapped,
        raced,
        ..Default::default()
    })
}
