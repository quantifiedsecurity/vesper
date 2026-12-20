//! The Vesper perf capture edge (`vesper-perf/<arch>/src/lib.ves`) against
//! the Rust capture it replaces (`capture::linux`): the ring drains on
//! generated ring contents, and the system calls on generated arguments, with
//! ABBA timings that print the flip gate's `flip-gate pairs` line
//! (crates/vesper-chrono/flip-gate.json). No trace PMU is needed: the rings
//! are anonymous memory laid out like the kernel's.
#![allow(unsafe_code)]

use std::hint::black_box;
use vesper_bench::{BenchCase, Invocation, RunConfig, analyze_pairs, run_abba};

use crate::capture::{CaptureError, CapturedTrace, TracePmu, linux, linux_vesper};
use crate::port::perf;

const PAGE: usize = 4096;
/// `struct perf_event_mmap_page` ring header fields (uapi/linux/perf_event.h).
const DATA_HEAD: usize = 1024;
const DATA_TAIL: usize = 1032;
const AUX_HEAD: usize = 1056;
const AUX_TAIL: usize = 1064;
const AUX_OFFSET: usize = 1072;
const AUX_SIZE: usize = 1080;
const PERF_RECORD_LOST: u64 = 2;
const PERF_RECORD_AUX: u64 = 11;
const CASES: usize = 20_000;
// A concurrently spawning child can hold a close-on-exec socket briefly
// between fork and exec. Still require EOF within a bounded interval.
const CLOSE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);
/// A `perf_event_attr` is 14 words; `flags` is word 5.
const ATTR_WORDS: usize = 14;
const ATTR_FLAGS_WORD: usize = 5;
const ATTR_SIZE: u64 = 112;
const FLAG_DISABLED: u64 = 1;
const FLAG_ENABLE_ON_EXEC: u64 = 1 << 12;
const FLAG_EXCLUDE_KERNEL: u64 = 1 << 5;
const FLAG_EXCLUDE_HV: u64 = 1 << 6;
const PERF_FLAG_FD_CLOEXEC: libc::c_ulong = 1 << 3;
/// Pids no process has: the kernel refuses them with ESRCH.
const NO_SUCH_PID: u64 = 0x7fff_fff0;

/// xorshift64*, so every run sees the same inputs.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

fn anonymous(len: usize) -> linux::Mapping {
    // SAFETY: a fresh private anonymous mapping, owned by the Mapping.
    let ptr = unsafe {
        libc::mmap(
            std::ptr::null_mut(),
            len,
            libc::PROT_READ | libc::PROT_WRITE,
            libc::MAP_PRIVATE | libc::MAP_ANONYMOUS,
            -1,
            0,
        )
    };
    assert_ne!(ptr, libc::MAP_FAILED);
    linux::Mapping {
        ptr: ptr.cast(),
        len,
    }
}

#[allow(clippy::mut_from_ref)]
fn bytes_mut(m: &linux::Mapping) -> &mut [u8] {
    // SAFETY: the mapping is `len` readable and writable bytes; the tests
    // touch one mapping from one thread at a time.
    unsafe { std::slice::from_raw_parts_mut(m.ptr, m.len) }
}

fn put_u64(m: &linux::Mapping, at: usize, v: u64) {
    bytes_mut(m)[at..at + 8].copy_from_slice(&v.to_le_bytes());
}

/// One ring layout: a header page then the data ring, and the AUX area.
struct Case {
    data_pages: usize,
    aux_pages: usize,
    base: linux::Mapping,
    aux: linux::Mapping,
}

impl Case {
    fn new(data_pages: usize, aux_pages: usize) -> Self {
        Self {
            data_pages,
            aux_pages,
            base: anonymous((1 + data_pages) * PAGE),
            aux: anonymous(aux_pages * PAGE),
        }
    }
    fn aux_size(&self) -> u64 {
        (self.aux_pages * PAGE) as u64
    }
    fn data_size(&self) -> u64 {
        (self.data_pages * PAGE) as u64
    }
    fn rings(&self) -> perf::repr::RingMap {
        perf::repr::RingMap {
            base: self.base.ptr as u64,
            aux: self.aux.ptr as u64,
            aux_size: self.aux_size(),
            data_offset: PAGE as u64,
            data_size: self.data_size(),
        }
    }
    fn copy_from(&self, other: &Case) {
        bytes_mut(&self.base).copy_from_slice(bytes_mut(&other.base));
        bytes_mut(&self.aux).copy_from_slice(bytes_mut(&other.aux));
    }
}

/// Fill a case with random ring contents: random AUX bytes, a random
/// header page, and a data ring whose records run from `data_tail` to
/// `data_head` (types AUX, LOST and others, with odd sizes and flags).
fn generate(r: &mut Rng) -> Case {
    let case = Case::new(1 << r.below(4), 1 << r.below(5));
    for b in bytes_mut(&case.aux) {
        *b = r.next() as u8;
    }
    for b in bytes_mut(&case.base) {
        *b = r.next() as u8;
    }
    let aux_size = case.aux_size();
    let head = r.below(3 * aux_size + 1);
    let tail = match r.below(32) {
        0 => head + r.below(64),
        1..=8 => r.below(head + 1),
        _ => head.saturating_sub(r.below(aux_size / 2 + 1)),
    };
    put_u64(&case.base, AUX_HEAD, head);
    put_u64(&case.base, AUX_TAIL, tail);

    let data_size = case.data_size();
    let data_tail = r.below(4 * data_size) & !7;
    let mut at = data_tail;
    let end = data_tail + r.below(data_size + 1);
    while at + 8 <= end {
        let size = match r.below(16) {
            0 => r.below(8),
            1 => 8 + r.below(12) * 8,
            _ => 8 + r.below(8) * 8,
        };
        let kind = match r.below(4) {
            0 => PERF_RECORD_LOST,
            1 | 2 => PERF_RECORD_AUX,
            _ => 1 + r.below(16),
        };
        let header = kind | (r.below(65_536) << 32) | (size << 48);
        write_ring(&case, at, header);
        for k in 1..(size / 8) {
            let word = if k == 3 && r.below(2) == 0 {
                r.next() & !1
            } else {
                r.next()
            };
            write_ring(&case, at + 8 * k, word);
        }
        at += size.max(1);
        if size < 8 {
            break;
        }
    }
    let head_slack = if r.below(8) == 0 { r.below(8) } else { 0 };
    put_u64(&case.base, DATA_HEAD, end + head_slack);
    put_u64(&case.base, DATA_TAIL, data_tail);
    case
}

fn write_ring(case: &Case, at: u64, word: u64) {
    let size = case.data_size();
    for (i, b) in word.to_le_bytes().iter().enumerate() {
        let off = PAGE + ((at + i as u64) % size) as usize;
        bytes_mut(&case.base)[off] = *b;
    }
}

fn drain_rust(case: &Case) -> (Vec<u8>, bool) {
    let mut rings = linux::Rings {
        base: &case.base,
        aux: &case.aux,
        aux_size: case.aux_size(),
        data_offset: PAGE,
        data_size: case.data_size(),
        bytes: Vec::new(),
        truncated: false,
    };
    rings.drain();
    (rings.bytes, rings.truncated)
}

fn drain_port(case: &Case) -> (Vec<u8>, bool) {
    let mut rings = linux_vesper::Rings::default();
    rings.drain(&case.rings());
    (rings.bytes, rings.truncated)
}

#[test]
fn split_records_wait_for_the_complete_publication() {
    const HEADER: u64 = 8;
    const SIZE_SHIFT: u32 = 48;
    const FLAGS_AT: u64 = 24;
    const AUX_BYTES: u64 = 32;
    const LOST_BYTES: u64 = 24;
    const TRUNCATED: u64 = 1;
    for drain in [drain_port, drain_rust] {
        for (kind, size) in [(PERF_RECORD_AUX, AUX_BYTES), (PERF_RECORD_LOST, LOST_BYTES)] {
            for published in HEADER..size {
                let case = Case::new(1, 1);
                // The record body wraps. The unpublished flags slot contains
                // a stale truncation bit that the producer will clear.
                let at = case.data_size() - HEADER;
                write_ring(&case, at, kind | (size << SIZE_SHIFT));
                let stale_flags = kind == PERF_RECORD_AUX && published <= FLAGS_AT;
                if stale_flags {
                    write_ring(&case, at + FLAGS_AT, TRUNCATED);
                }
                put_u64(&case.base, DATA_TAIL, at);
                put_u64(&case.base, DATA_HEAD, at + published);
                assert_eq!(drain(&case), (vec![], false));
                let tail = || {
                    u64::from_le_bytes(
                        bytes_mut(&case.base)[DATA_TAIL..DATA_TAIL + size_of::<u64>()]
                            .try_into()
                            .unwrap(),
                    )
                };
                assert_eq!(tail(), at);
                if stale_flags {
                    write_ring(&case, at + FLAGS_AT, 0);
                }
                put_u64(&case.base, DATA_HEAD, at + size);
                assert_eq!(drain(&case), (vec![], kind == PERF_RECORD_LOST));
                assert_eq!(tail(), at + size);
            }
        }
    }
}

#[test]
fn perf_next_watches_only_the_named_child_and_leaves_status_for_its_owner() {
    use std::os::fd::AsRawFd;
    use std::process::{Command, Stdio};
    const SIGINFO_BYTES: usize = 128;
    assert_eq!(std::mem::size_of::<libc::siginfo_t>(), SIGINFO_BYTES);
    let case = Case::new(1, 1);
    let file = std::fs::File::open("/dev/null").unwrap();
    let session = perf::repr::Capture {
        fd: file.as_raw_fd() as u64,
        rings: case.rings(),
    };
    for pid in [0, u32::MAX] {
        assert_eq!(
            perf::perf_next(&session, pid),
            perf::CapturePoll::WaitError(-i64::from(libc::EINVAL))
        );
    }
    let mut child = Command::new("/bin/cat")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    let mut other = Command::new("/bin/false").spawn().unwrap();
    assert!(matches!(
        perf::perf_next(&session, other.id()),
        perf::CapturePoll::Final(_)
    ));
    let mut capture = linux_vesper::Rings::default();
    let mut take = |snapshot: perf::CapturePoll| {
        let perf::CapturePoll::More(window) = snapshot else {
            panic!("the blocked child has not exited: {snapshot:?}");
        };
        capture.consume(&session.rings, &perf::repr::AuxWindow::from_value(&window));
    };
    // A loss record alone must wake the collector even while AUX is empty.
    write_ring(&case, 0, PERF_RECORD_LOST | (8 << 48));
    put_u64(&case.base, DATA_HEAD, 8);
    take(perf::perf_next(&session, child.id()));
    bytes_mut(&case.aux)[PAGE - 1] = 10;
    bytes_mut(&case.aux)[..2].copy_from_slice(&[20, 30]);
    put_u64(&case.base, AUX_TAIL, case.aux_size() - 1);
    put_u64(&case.base, AUX_HEAD, case.aux_size() + 1);
    let snapshot = perf::perf_next(&session, child.id());
    put_u64(&case.base, AUX_HEAD, case.aux_size() + 2);
    take(snapshot);
    assert_eq!(capture.bytes, [10, 20]);
    assert!(capture.truncated);
    drop(child.stdin.take());
    let status = capture.collect(&session, &mut child).unwrap();
    assert!(status.success());
    assert_eq!(capture.bytes, [10, 20, 30]);
    assert!(capture.truncated);
    // WNOWAIT never consumed the other child's status. The final drain
    // must include bytes published after the previous observation.
    bytes_mut(&case.aux)[2] = 40;
    put_u64(&case.base, AUX_HEAD, case.aux_size() + 3);
    assert_eq!(
        capture.collect(&session, &mut other).unwrap().code(),
        Some(1)
    );
    assert_eq!(capture.bytes, [10, 20, 30, 40]);
    assert_eq!(
        perf::perf_next(&session, other.id()),
        perf::CapturePoll::WaitError(-i64::from(libc::ECHILD))
    );
}

#[test]
fn snapshot_stops_at_published_head_and_short_drain_is_retryable() {
    let case = Case::new(1, 1);
    let rings = case.rings();
    let boundary = case.aux_size();
    bytes_mut(&case.aux)[PAGE - 2..].copy_from_slice(&[10, 20]);
    bytes_mut(&case.aux)[..3].copy_from_slice(&[30, 40, 50]);
    put_u64(&case.base, AUX_TAIL, boundary - 2);
    put_u64(&case.base, AUX_HEAD, boundary + 1);
    let window = perf::perf_snapshot(&rings);
    assert_eq!(window.count, 3);
    put_u64(&case.base, AUX_HEAD, boundary + 3);
    let before = bytes_mut(&case.base).to_vec();
    let mut bytes = [0; 3];
    assert_eq!(perf::perf_drain(&rings, &window, &mut bytes[..2]), None);
    assert_eq!(&before, bytes_mut(&case.base));
    assert_eq!(bytes, [0; 3]);
    assert_eq!(perf::perf_drain(&rings, &window, &mut bytes), Some(false));
    assert_eq!(bytes, [10, 20, 30]);
    assert_eq!(drain_port(&case), (vec![40, 50], false));
    assert_eq!(drain_port(&case), (vec![], false));
}

#[test]
fn data_record_ending_at_max_head_does_not_wrap() {
    let case = Case::new(1, 1);
    let tail = u64::MAX - 8;
    put_u64(&case.base, DATA_HEAD, u64::MAX);
    put_u64(&case.base, DATA_TAIL, tail);
    write_ring(&case, tail, PERF_RECORD_LOST | (8 << 48));
    assert_eq!(drain_port(&case), (vec![], true));
    assert_eq!(
        &bytes_mut(&case.base)[DATA_TAIL..DATA_TAIL + 8],
        &u64::MAX.to_le_bytes()
    );
    assert_eq!(drain_port(&case), (vec![], false));
}

#[test]
fn ring_setup_rejects_invalid_geometry_before_mapping() {
    let bad_fd = u64::MAX;
    for pages in [0, 3, 1 << 63] {
        assert_eq!(
            perf::perf_setup(bad_fd, pages, 1),
            perf::PerfSetup::BadGeometry
        );
        assert_eq!(
            perf::perf_setup(bad_fd, 1, pages),
            perf::PerfSetup::BadGeometry
        );
    }
    assert_eq!(
        perf::perf_setup(bad_fd, 1, 1),
        perf::PerfSetup::DataFailed(-i64::from(libc::EBADF))
    );
}

#[test]
fn capture_attach_releases_owned_descriptor_on_setup_errors() {
    use std::io::Read;
    use std::os::fd::IntoRawFd;
    use std::os::unix::net::UnixStream;

    let denied = -i64::from(libc::EACCES);
    assert_eq!(
        perf::perf_attach(denied, 1, 1),
        perf::CaptureStart::OpenFailed(denied)
    );
    for pages in [0, 1] {
        let (socket, mut peer) = UnixStream::pair().unwrap();
        peer.set_read_timeout(Some(CLOSE_TIMEOUT)).unwrap();
        let result = perf::perf_attach(i64::from(socket.into_raw_fd()), pages, 1);
        if pages == 0 {
            assert_eq!(result, perf::CaptureStart::BadGeometry);
        } else {
            assert!(matches!(result, perf::CaptureStart::DataFailed(e) if e < 0));
        }
        assert_eq!(peer.read(&mut [0]).unwrap(), 0);
    }
}

#[test]
fn file_backed_setup_publishes_aux_layout_and_drains_mapped_bytes() {
    use std::os::fd::{AsRawFd, IntoRawFd};
    use std::os::unix::fs::FileExt;
    let path =
        std::env::temp_dir().join(format!("vesper-chrono-perf-setup-{}", std::process::id()));
    let file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .open(&path)
        .unwrap();
    std::fs::remove_file(path).unwrap();
    let page = perf::perf_page_size();
    let offset = 3 * page;
    let size = 4 * page;
    file.set_len(offset + size).unwrap();
    let perf::PerfSetup::Ready(map) = perf::perf_setup(file.as_raw_fd() as u64, 2, 4) else {
        panic!("expected both mappings");
    };
    let rings = perf::repr::RingMap::from_value(&map);
    let read_header = |at: usize| {
        let mut word = [0; 8];
        file.read_exact_at(&mut word, at as u64).unwrap();
        u64::from_le_bytes(word)
    };
    assert_eq!(read_header(AUX_OFFSET), offset);
    assert_eq!(read_header(AUX_SIZE), size);
    let trace = b"recorded AUX bytes";
    file.write_all_at(trace, offset).unwrap();
    file.write_all_at(&(trace.len() as u64).to_le_bytes(), AUX_HEAD as u64)
        .unwrap();
    let mut result = linux_vesper::Rings::default();
    result.drain(&rings);
    perf::perf_release(&rings);
    assert_eq!(result.bytes, trace);
    assert!(!result.truncated);
    assert_eq!(read_header(AUX_TAIL), trace.len() as u64);
    let fd = file.try_clone().unwrap().into_raw_fd();
    let perf::CaptureStart::Ready(session) = perf::perf_attach(i64::from(fd), 2, 4) else {
        panic!("expected owned mapping");
    };
    let session = perf::repr::Capture::from_value(&session);
    assert_eq!(session.fd, fd as u64);
    result.drain(&session.rings);
    perf::perf_end(&session);
    assert_eq!(result.bytes, trace);
    assert_eq!(read_header(AUX_TAIL), trace.len() as u64);
}

#[test]
fn perf_collect_releases_and_drains_real_children_against_rust() {
    use std::os::fd::IntoRawFd;
    use std::process::{Command, Stdio};

    const SESSION_CASES: usize = 64;
    let mut rng = Rng(0x95a2_f27e_1fb3_7564);
    let mut losses = 0;
    for index in 0..SESSION_CASES {
        let reference = generate(&mut rng);
        let mapped = Case::new(reference.data_pages, reference.aux_pages);
        mapped.copy_from(&reference);
        let (expected, lost) = drain_rust(&reference);
        losses += usize::from(lost);
        // cat echoes the release byte and exits only when its stdin closes.
        let mut child = Command::new("/bin/cat")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let pipe = child.stdin.take().unwrap();
        let session = perf::repr::Capture {
            fd: std::fs::File::open("/dev/null").unwrap().into_raw_fd() as u64,
            rings: mapped.rings(),
        };
        // perf_collect takes ownership and unmaps both anonymous mappings.
        std::mem::forget(mapped);
        let mut bytes = vec![0xff];
        let result = perf::perf_collect(&session, child.id(), pipe.into_raw_fd(), &mut bytes);
        let output = child.wait_with_output().unwrap();
        assert!(output.status.success());
        assert_eq!(output.stdout, b"\n");
        assert_eq!(result, perf::CaptureResult::Complete(lost), "case {index}");
        assert!(bytes == expected, "AUX mismatch in case {index}");
    }
    assert!((1..SESSION_CASES).contains(&losses));
    println!("flip-gate differential differences=0 cases={SESSION_CASES}");
}

#[test]
fn perf_collect_retains_data_only_loss_across_publications() {
    use std::io::Read;
    use std::os::fd::IntoRawFd;
    use std::os::unix::fs::FileExt;
    use std::os::unix::net::UnixStream;
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    const DEADLINE: Duration = Duration::from_secs(10);
    const POLL: Duration = Duration::from_millis(1);
    const RECORD_BYTES: u64 = 8;
    const SIZE_SHIFT: u32 = 48;
    let path = std::env::temp_dir().join(format!("vesper-chrono-publish-{}", std::process::id()));
    let file = std::fs::File::create_new(&path).unwrap();
    std::fs::remove_file(path).unwrap();
    let page = perf::perf_page_size();
    let aux = 2 * page;
    file.set_len(aux + page).unwrap();
    let fd = file.try_clone().unwrap().into_raw_fd();
    let perf::CaptureStart::Ready(session) = perf::perf_attach(i64::from(fd), 1, 1) else {
        panic!("failed to map test rings");
    };
    let session = perf::repr::Capture::from_value(&session);
    let (mut reader, writer) = UnixStream::pair().unwrap();
    reader.set_read_timeout(Some(DEADLINE)).unwrap();
    let mut child = Command::new("/bin/cat")
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    let stdin = child.stdin.take().unwrap();
    // Keep the child alive until the collector acknowledges each publication.
    // File I/O keeps the producer independent of the mappings' lifetime.
    let producer = std::thread::spawn(move || {
        let mut release = [0];
        reader.read_exact(&mut release).unwrap();
        assert_eq!(release, *b"\n");
        let deadline = Instant::now() + DEADLINE;
        let wait_for = |tail: usize, expected: u64| {
            let mut word = [0; 8];
            loop {
                file.read_exact_at(&mut word, tail as u64).unwrap();
                if u64::from_le_bytes(word) == expected {
                    break;
                }
                assert!(
                    Instant::now() < deadline,
                    "tail {tail} failed to reach {expected}"
                );
                std::thread::sleep(POLL);
            }
        };
        let lost = PERF_RECORD_LOST | (RECORD_BYTES << SIZE_SHIFT);
        file.write_all_at(&lost.to_le_bytes(), page).unwrap();
        file.write_all_at(&RECORD_BYTES.to_le_bytes(), DATA_HEAD as u64)
            .unwrap();
        wait_for(DATA_TAIL, RECORD_BYTES);
        file.write_all_at(b"abc", aux).unwrap();
        file.write_all_at(&3u64.to_le_bytes(), AUX_HEAD as u64)
            .unwrap();
        wait_for(AUX_TAIL, 3);
        file.write_all_at(b"def", aux + 3).unwrap();
        file.write_all_at(&6u64.to_le_bytes(), AUX_HEAD as u64)
            .unwrap();
        drop(stdin);
    });
    let mut bytes = Vec::new();
    let result = perf::perf_collect(&session, child.id(), writer.into_raw_fd(), &mut bytes);
    assert!(child.wait().unwrap().success());
    producer.join().unwrap();
    assert_eq!(result, perf::CaptureResult::Complete(true));
    assert_eq!(bytes, b"abcdef");
}

#[test]
fn perf_collect_releases_maps_and_descriptors_on_child_errors() {
    use std::io::Read;
    use std::os::fd::IntoRawFd;
    use std::os::unix::net::UnixStream;

    let name = format!("vesper-chrono-perf-collect-{}", std::process::id());
    let path = std::env::temp_dir().join(&name);
    let has_mapping = || {
        std::fs::read_to_string("/proc/self/maps")
            .unwrap()
            .contains(&name)
    };
    let has_fd = || {
        std::fs::read_dir("/proc/self/fd").unwrap().any(|entry| {
            std::fs::read_link(entry.unwrap().path())
                .is_ok_and(|target| target.to_string_lossy().contains(&name))
        })
    };
    let pages = 3; // header, data, AUX
    for release_fails in [true, false] {
        let file = std::fs::File::create_new(&path).unwrap();
        file.set_len(pages * perf::perf_page_size()).unwrap();
        let (mut peer, writer) = UnixStream::pair().unwrap();
        let release_fd = if release_fails {
            // An owned read-only descriptor gives a deterministic EBADF.
            std::fs::File::open(&path).unwrap().into_raw_fd()
        } else {
            writer.into_raw_fd()
        };
        std::fs::remove_file(&path).unwrap();
        let perf::CaptureStart::Ready(session) =
            perf::perf_attach(i64::from(file.into_raw_fd()), 1, 1)
        else {
            panic!("failed to map test rings");
        };
        assert!(has_mapping() && has_fd());
        let session = perf::repr::Capture::from_value(&session);
        let mut bytes = vec![1, 2];
        // A process is never its own child, so waitid reports ECHILD.
        let result = perf::perf_collect(&session, std::process::id(), release_fd, &mut bytes);
        if release_fails {
            assert_eq!(
                result,
                perf::CaptureResult::ReleaseError(-i64::from(libc::EBADF))
            );
        } else {
            assert_eq!(
                result,
                perf::CaptureResult::WaitError(-i64::from(libc::ECHILD))
            );
            peer.set_read_timeout(Some(CLOSE_TIMEOUT)).unwrap();
            let mut sent = vec![];
            peer.read_to_end(&mut sent).unwrap();
            assert_eq!(sent, b"\n");
        }
        assert!(bytes.is_empty());
        assert!(!has_mapping());
        assert!(!has_fd());
    }
}

#[test]
fn ring_drains_agree_on_generated_rings() {
    let mut r = Rng(0x9e37_79b9_7f4a_7c15);
    let (mut lapped, mut lost_or_cut, mut empty) = (0, 0, 0);
    for case in 0..CASES {
        let rust_case = generate(&mut r);
        let port_case = Case::new(rust_case.data_pages, rust_case.aux_pages);
        port_case.copy_from(&rust_case);
        let rust = drain_rust(&rust_case);
        let port = drain_port(&port_case);
        assert_eq!(rust.1, port.1, "case {case}: truncated");
        assert!(rust.0 == port.0, "case {case}: AUX bytes differ");
        // The kernel-visible header: both advanced the same tails.
        assert!(
            bytes_mut(&rust_case.base) == bytes_mut(&port_case.base),
            "case {case}: ring header or data ring differ"
        );
        lapped += usize::from(rust.1);
        lost_or_cut += usize::from(rust.1 && rust.0.len() as u64 <= rust_case.aux_size());
        empty += usize::from(rust.0.is_empty());
    }
    // Truncation, plain drains and empty drains are all well covered.
    assert!((2_000..18_000).contains(&lapped), "{lapped} truncated");
    assert!(lost_or_cut > 500, "{lost_or_cut} truncated within one lap");
    assert!(empty > 500, "{empty} empty");
    println!("flip-gate differential differences=0 cases={CASES}");
}

/// The raw `perf_event_open` of the Rust capture, as `linux::trace_child`
/// makes it: the descriptor, or `-errno`.
fn open_rust(event_type: u64, config: u64, user_only: bool, pid: u64) -> i64 {
    let mut attr = [0u64; ATTR_WORDS];
    attr[0] = event_type | (ATTR_SIZE << 32);
    attr[1] = config;
    let mut flags = FLAG_DISABLED | FLAG_ENABLE_ON_EXEC;
    if user_only {
        flags |= FLAG_EXCLUDE_KERNEL | FLAG_EXCLUDE_HV;
    }
    attr[ATTR_FLAGS_WORD] = flags;
    // SAFETY: a fully initialised 112-byte attribute that declares its size.
    let fd = unsafe {
        libc::syscall(
            libc::SYS_perf_event_open,
            attr.as_ptr(),
            pid as libc::pid_t,
            -1 as libc::c_int,
            -1 as libc::c_int,
            PERF_FLAG_FD_CLOEXEC,
        )
    };
    if fd < 0 {
        -i64::from(std::io::Error::last_os_error().raw_os_error().unwrap_or(0))
    } else {
        fd
    }
}

fn close_fd(fd: i64) {
    if fd >= 0 {
        // SAFETY: a descriptor this test opened.
        unsafe { libc::close(fd as libc::c_int) };
    }
}

#[test]
fn perf_attribute_distinguishes_empty_and_failed_reads_and_closes_fds() {
    use std::os::unix::ffi::OsStrExt;

    let temp = std::env::temp_dir().join(format!("chrono-attribute-{}", std::process::id()));
    std::fs::create_dir(&temp).unwrap();
    let dir = temp.canonicalize().unwrap();
    let file = dir.join("type");
    let mut output = b"stale".to_vec();
    let path = file.as_os_str().as_bytes();
    assert!(!perf::perf_read_attribute(path, &mut output));
    assert!(output.is_empty());
    const CONTENT_LENGTHS: [usize; 5] = [0, 1, PAGE - 1, PAGE, PAGE * 3 + 1];
    for len in CONTENT_LENGTHS {
        let bytes = vec![b'5'; len];
        std::fs::write(&file, &bytes).unwrap();
        assert!(perf::perf_read_attribute(path, &mut output));
        assert_eq!(output, bytes);
    }
    let bad_path = [path, b"\0ignored"].concat();
    assert!(!perf::perf_read_attribute(&bad_path, &mut output));
    assert!(output.is_empty());
    assert!(!perf::perf_read_attribute(
        dir.as_os_str().as_bytes(),
        &mut output
    ));
    assert!(output.is_empty());

    const OWN_FDS: &str = "/proc/self/fd";
    for entry in std::fs::read_dir(OWN_FDS).unwrap().flatten() {
        if let Ok(target) = entry.path().read_link() {
            assert!(!target.starts_with(&dir), "leaked descriptor to {target:?}");
        }
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn perf_event_open_agrees_with_the_system_call() {
    let mut r = Rng(0x1234_5678_9abc_def1);
    let me = u64::from(std::process::id());
    let mut errors = std::collections::BTreeSet::new();
    for case in 0..2_000 {
        let event_type = match r.below(8) {
            0..=3 => r.below(4),
            4 => 9_999,
            5 => 0xffff_fff0,
            _ => r.below(16),
        };
        let config = if r.below(2) == 0 { 0 } else { r.below(1 << 12) };
        let user_only = r.below(2) == 0;
        let pid = if r.below(4) == 0 { NO_SUCH_PID } else { me };
        let rust = open_rust(event_type, config, user_only, pid);
        let port = perf::perf_open(event_type, config, u64::from(user_only), pid);
        assert_eq!(
            rust < 0,
            port < 0,
            "case {case}: type {event_type} config {config} pid {pid}: {rust} vs {port}"
        );
        if rust < 0 {
            assert_eq!(rust, port, "case {case}: errno");
            errors.insert(-rust);
        }
        close_fd(rust);
        close_fd(port);
    }
    eprintln!("perf_event_open errnos seen on this host: {errors:?}");
}

#[test]
fn perf_map_agrees_with_mmap() {
    let path = std::env::temp_dir().join(format!("vesper-chrono-perf-map-{}", std::process::id()));
    let file = std::fs::File::create(&path).unwrap();
    file.set_len((4 * PAGE) as u64).unwrap();
    drop(file);
    let file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(&path)
        .unwrap();
    use std::os::fd::AsRawFd;
    let fd = i64::from(file.as_raw_fd());
    let mut r = Rng(0x0bad_cafe_f00d_0001);
    for case in 0..500 {
        let fd = if r.below(8) == 0 { -1 } else { fd };
        let len = [0, 1, PAGE as u64, 2 * PAGE as u64, 8 * PAGE as u64][r.below(5) as usize];
        let offset = [0, PAGE as u64, 3 * PAGE as u64, 1, 64 * PAGE as u64][r.below(5) as usize];
        // SAFETY: a plain mmap whose result is checked and unmapped below.
        let rust = unsafe {
            libc::mmap(
                std::ptr::null_mut(),
                len as usize,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_SHARED,
                fd as libc::c_int,
                offset as libc::off_t,
            )
        };
        let rust_errno = std::io::Error::last_os_error().raw_os_error().unwrap_or(0);
        let port = perf::perf_map(fd as u64, len, offset);
        assert_eq!(
            rust == libc::MAP_FAILED,
            port < 0,
            "case {case}: fd {fd} len {len} offset {offset}"
        );
        if port < 0 {
            assert_eq!(-port, i64::from(rust_errno), "case {case}: errno");
        } else {
            perf::perf_unmap(port as u64, len);
        }
        if rust != libc::MAP_FAILED {
            // SAFETY: the mapping made above.
            unsafe { libc::munmap(rust, len as usize) };
        }
    }
    let _ = std::fs::remove_file(&path);
}

#[test]
fn page_size_agrees_with_sysconf() {
    // SAFETY: sysconf has no preconditions.
    let page = unsafe { libc::sysconf(libc::_SC_PAGESIZE) } as u64;
    assert_eq!(perf::perf_page_size(), page);
}

struct Arm<F: FnMut() -> u64>(F);

impl<F: FnMut() -> u64> BenchCase for Arm<F> {
    type Input = ();
    type Output = u64;
    type Error = ();
    fn setup(&mut self, _: Invocation) -> Result<(), ()> {
        Ok(())
    }
    fn run(&mut self, (): ()) -> Result<u64, ()> {
        Ok((self.0)())
    }
}

fn report(name: &str, run: RunConfig, rust: impl FnMut() -> u64, port: impl FnMut() -> u64) {
    let report = run_abba(run, &mut Arm(rust), &mut Arm(port)).expect("ABBA run");
    let pairs = report.pairs();
    let line: Vec<String> = pairs
        .iter()
        .map(|p| format!("{}:{}", p.baseline_total(), p.candidate_total()))
        .collect();
    println!("flip-gate pairs {name} {}", line.join(" "));
    let analysis = analyze_pairs(pairs, 5_000).expect("analysis");
    if let Some(i) = analysis.interval {
        println!("{name}: Vesper/Rust 95% median interval {i:?}");
    }
}

const ABBA_DATA_PAGES: usize = 8;
const ABBA_AUX_PAGES: usize = 256;
const ABBA_PENDING_BYTES: u64 = 128 * 1024;

type Collector = fn(
    perf::repr::Capture,
    &mut std::process::Child,
    TracePmu,
) -> Result<CapturedTrace, CaptureError>;

fn collect_host(
    session: perf::repr::Capture,
    child: &mut std::process::Child,
    pmu: TracePmu,
) -> Result<CapturedTrace, CaptureError> {
    let mut ring = linux_vesper::Rings::default();
    let status = linux::release_child(child).and_then(|()| ring.collect(&session, child));
    perf::perf_end(&session);
    Ok(CapturedTrace {
        pmu,
        aux: ring.bytes,
        wrapped: ring.truncated,
        exit_code: status?.code(),
    })
}

fn collect_child(collector: Collector, program: &str) -> CapturedTrace {
    use std::os::fd::IntoRawFd;

    let mapped = Case::new(ABBA_DATA_PAGES, ABBA_AUX_PAGES);
    put_u64(&mapped.base, AUX_HEAD, ABBA_PENDING_BYTES);
    let mut child = linux::spawn_child(program, &[]).unwrap();
    let session = perf::repr::Capture {
        fd: std::fs::File::open("/dev/null").unwrap().into_raw_fd() as u64,
        rings: mapped.rings(),
    };
    // Both session owners release the mappings and event descriptor.
    std::mem::forget(mapped);
    collector(session, &mut child, TracePmu::IntelPt).unwrap()
}

#[test]
fn session_collectors_agree_on_missing_release_and_wait_errors() {
    use std::os::fd::{IntoRawFd, OwnedFd};
    use std::process::{Command, Stdio};

    // Reap first, retaining the write end. A broken release pipe takes
    // precedence over ECHILD. A writable substitute exposes the wait error.
    for collector in [collect_host, linux_vesper::collect_session] {
        for error in [None, Some(libc::EPIPE), Some(libc::ECHILD)] {
            let mut child = Command::new("/bin/true")
                .stdin(Stdio::piped())
                .spawn()
                .unwrap();
            let pipe = child.stdin.take().unwrap();
            assert!(child.wait().unwrap().success());
            let detail = match error {
                None => "child stdin missing".to_owned(),
                Some(code) => {
                    child.stdin = Some(if code == libc::EPIPE {
                        pipe
                    } else {
                        let sink = std::fs::OpenOptions::new()
                            .write(true)
                            .open("/dev/null")
                            .unwrap();
                        OwnedFd::from(sink).into()
                    });
                    std::io::Error::from_raw_os_error(code).to_string()
                }
            };
            let mapped = Case::new(1, 1);
            let session = perf::repr::Capture {
                fd: std::fs::File::open("/dev/null").unwrap().into_raw_fd() as u64,
                rings: mapped.rings(),
            };
            // The selected collector owns both mappings, including on failure.
            std::mem::forget(mapped);
            assert_eq!(
                collector(session, &mut child, TracePmu::IntelPt),
                Err(CaptureError::Child { detail })
            );
            assert!(child.stdin.is_none());
        }
    }
}

#[test]
fn session_collectors_agree_on_child_status_and_payload() {
    for (program, status) in [("/bin/true", 0), ("/bin/false", 1)] {
        let host = collect_child(collect_host, program);
        let vesper = collect_child(linux_vesper::collect_session, program);
        assert_eq!(host.exit_code, Some(status));
        assert_eq!(host.aux.len() as u64, ABBA_PENDING_BYTES);
        assert!(!host.wrapped);
        assert!(host == vesper, "session mismatch for {program}");
    }
}

/// Include the same anonymous ring creation and child launch on both arms.
/// The host arm invokes perf_next and perf_drain from Rust for each window.
#[test]
#[ignore = "timing; launches a real child per invocation"]
fn abba_collect() {
    let run = RunConfig {
        epochs: 30,
        warmup_epochs: 2,
        operations_per_window: 1,
        max_total_calls: 1_000,
        max_elapsed_nanos: 600_000_000_000,
        layout_seed: 1,
    };
    let arm = |collector| {
        let trace = collect_child(collector, "/bin/true");
        assert_eq!(trace.exit_code, Some(0));
        assert_eq!(trace.aux.len() as u64, ABBA_PENDING_BYTES);
        black_box(trace.aux).len() as u64
    };
    report(
        "collect",
        run,
        || arm(collect_host),
        || arm(linux_vesper::collect_session),
    );
}

/// Drain 128 KiB of a 1 MiB AUX area (the default capture's rings) and its
/// data ring, resetting the header each call.
#[test]
#[ignore = "timing; run by the flip gate"]
fn abba_drain() {
    let mut r = Rng(0xfeed_beef_0000_0007);
    let case = Case::new(ABBA_DATA_PAGES, ABBA_AUX_PAGES);
    for b in bytes_mut(&case.aux) {
        *b = r.next() as u8;
    }
    for k in 0..(case.data_size() / 8) {
        write_ring(&case, 8 * k, 0x0020_0000_0000_0001);
    }
    let reset = |case: &Case| {
        put_u64(
            &case.base,
            AUX_HEAD,
            3 * case.aux_size() / 2 + ABBA_PENDING_BYTES,
        );
        put_u64(&case.base, AUX_TAIL, 3 * case.aux_size() / 2);
        put_u64(&case.base, DATA_HEAD, case.data_size());
        put_u64(&case.base, DATA_TAIL, 0);
    };
    reset(&case);
    assert_eq!(drain_rust(&case), {
        reset(&case);
        drain_port(&case)
    });
    let run = RunConfig {
        epochs: 30,
        warmup_epochs: 2,
        operations_per_window: 8,
        max_total_calls: 100_000,
        max_elapsed_nanos: 600_000_000_000,
        layout_seed: 1,
    };
    report(
        "drain",
        run,
        || {
            reset(&case);
            let (bytes, truncated) = drain_rust(black_box(&case));
            bytes.len() as u64 ^ u64::from(truncated)
        },
        || {
            reset(&case);
            let (bytes, truncated) = drain_port(black_box(&case));
            bytes.len() as u64 ^ u64::from(truncated)
        },
    );
}
