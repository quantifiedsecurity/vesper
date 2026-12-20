//! Gated hardware trace capture through `perf_event_open` (Linux only).
//!
//! [`probe`] looks for a branch-trace PMU under
//! `/sys/bus/event_source/devices` (`intel_pt`, `cs_etm`, or the
//! statistical-profiling `arm_spe_*`). [`capture_command`] opens an AUX-area
//! perf event for a child process on that PMU, lets the child run, and returns
//! the raw trace bytes. Without the PMU, or when the kernel refuses the event
//! (for example `perf_event_paranoid` above 1 without `CAP_PERFMON`), it
//! returns [`CaptureError::Unavailable`] with the reason; nothing is
//! simulated.
//!
//! The child is started as `sh -c 'read _; exec "$0" "$@"' program args...`:
//! it waits on its stdin pipe, the event is opened with `enable_on_exec` on
//! its pid, and a newline releases it, so tracing begins at the `exec` of the
//! program and no code of it runs untraced. The AUX ring is drained while the
//! child runs, and `PERF_RECORD_AUX` truncation or `PERF_RECORD_LOST` marks
//! the capture as lossy.
//!
//! This is the only module of the crate with `unsafe` code (the design
//! contract allows `perf_event_open` capture here). On the development host
//! there is no `intel_pt`, `cs_etm` or `arm_spe` PMU, so only the unavailable
//! path has been exercised; the open/mmap/AUX path has not run on hardware.

use std::fmt;
use std::path::{Path, PathBuf};

/// Default sysfs directory of perf PMUs.
pub const SYSFS_PMU_ROOT: &str = "/sys/bus/event_source/devices";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TracePmu {
    /// Intel Processor Trace (decode with [`crate::ipt`]).
    IntelPt,
    /// Arm CoreSight ETM/ETE (decode with [`crate::ete`] after removing the
    /// CoreSight frame formatter, when the sink uses one).
    CoreSight,
    /// Arm Statistical Profiling Extension: sampled records, not a branch
    /// trace; returned raw, not decoded by this crate.
    ArmSpe,
}

const INTEL_PT: &str = "intel_pt";
const CORESIGHT: &str = "cs_etm";
const ARM_SPE_ZERO: &str = "arm_spe_0";
const ARM_SPE: &str = "arm_spe";
const TYPE_FILE: &str = "type";
const FORMAT_DIR: &str = "format";
const TSC: &str = "tsc";
const TIMESTAMP: &str = "timestamp";
const BRANCH: &str = "branch";
const TS_ENABLE: &str = "ts_enable";

impl TracePmu {
    pub fn sysfs_names(self) -> &'static [&'static str] {
        match self {
            Self::IntelPt => &[INTEL_PT],
            Self::CoreSight => &[CORESIGHT],
            Self::ArmSpe => &[ARM_SPE_ZERO, ARM_SPE],
        }
    }
}

/// A PMU found in sysfs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PmuProbe {
    pub pmu: TracePmu,
    /// The dynamic perf event type from `<pmu>/type`.
    pub event_type: u32,
    pub dir: PathBuf,
    /// `config` bits enabling timestamps and branch tracing, from the PMU's
    /// `format/` directory where present.
    pub config: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CaptureError {
    /// Hardware tracing cannot run here; `reason` says why.
    Unavailable {
        reason: String,
    },
    /// The PMU exists but a sysfs file is malformed.
    BadSysfs {
        path: PathBuf,
        detail: String,
    },
    /// An OS call failed for another reason.
    Os {
        call: &'static str,
        errno: i32,
    },
    /// The child could not be started or waited for.
    Child {
        detail: String,
    },
    InvalidConfig(&'static str),
}

impl fmt::Display for CaptureError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "chrono capture: {self:?}")
    }
}
impl std::error::Error for CaptureError {}

/// Parse a sysfs format file such as `config:10` or `config:0-3`, returning
/// the mask it selects in `config` (other config words are ignored).
/// The prefix of a sysfs format that selects bits of `config`.
#[cfg(any(not(vesper_port), test))]
const CONFIG_FORMAT_PREFIX: &str = "config:";

#[cfg(vesper_port)]
pub fn parse_format(text: &str) -> Option<u64> {
    let mask = crate::port::vesper::chrono_capture_parse_format(text.as_bytes());
    if mask == 0 { None } else { Some(mask) }
}

#[cfg(any(not(vesper_port), test))]
fn parse_format_rust(text: &str) -> Option<u64> {
    let text = text.trim();
    let bits = text.strip_prefix(CONFIG_FORMAT_PREFIX)?;
    let (lo, hi) = match bits.split_once('-') {
        Some((a, b)) => (a.parse::<u32>().ok()?, b.parse::<u32>().ok()?),
        None => {
            let b = bits.parse::<u32>().ok()?;
            (b, b)
        }
    };
    if lo > hi || hi >= u64::BITS {
        return None;
    }
    let width = hi - lo + 1;
    let mask = if width == u64::BITS {
        u64::MAX
    } else {
        (1u64 << width) - 1
    };
    Some(mask << lo)
}

fn read_trim(path: &Path) -> Option<String> {
    std::fs::read_to_string(path)
        .ok()
        .map(|s| s.trim().to_string())
}

#[cfg(all(vesper_port, not(vesper_perf)))]
use self::read_trim as read_trim_vesper;

#[cfg(vesper_perf)]
fn read_trim_vesper(path: &Path) -> Option<String> {
    use std::os::unix::ffi::OsStrExt;

    let mut bytes = Vec::new();
    if !crate::port::perf::perf_read_attribute(path.as_os_str().as_bytes(), &mut bytes) {
        return None;
    }
    std::str::from_utf8(&bytes)
        .ok()
        .map(|s| s.trim().to_owned())
}

/// Look for a trace PMU under `root` (normally [`SYSFS_PMU_ROOT`]), in the
/// order Intel PT, CoreSight, SPE.
pub fn probe(root: &Path) -> Result<PmuProbe, CaptureError> {
    for pmu in [TracePmu::IntelPt, TracePmu::CoreSight, TracePmu::ArmSpe] {
        for name in pmu.sysfs_names() {
            let dir = root.join(name);
            let type_path = dir.join(TYPE_FILE);
            let Some(text) = read_trim(&type_path) else {
                continue;
            };
            let event_type = text.parse::<u32>().map_err(|e| CaptureError::BadSysfs {
                path: type_path.clone(),
                detail: e.to_string(),
            })?;
            let mut config = 0u64;
            // Timestamps (`tsc` on PT, `timestamp` on ETM) and branch
            // tracing (`branch`, PT's default but explicit when listed).
            for field in [TSC, TIMESTAMP, BRANCH, TS_ENABLE] {
                let path = dir.join(FORMAT_DIR).join(field);
                if let Some(text) = read_trim(&path) {
                    config |= parse_format(&text).ok_or_else(|| CaptureError::BadSysfs {
                        path: path.clone(),
                        detail: format!("unsupported format {text:?}"),
                    })?;
                }
            }
            return Ok(PmuProbe {
                pmu,
                event_type,
                dir,
                config,
            });
        }
    }
    no_pmu(root, read_trim)
}

/// Opt-in sysfs discovery. The Linux perf backend reads the requested files
/// where available. Rust trims Unicode text and translates the selected
/// device and errors to the existing public API.
#[cfg(vesper_port)]
pub fn probe_vesper(root: &Path) -> Result<PmuProbe, CaptureError> {
    use crate::port::vesper::{
        ProbeDevice, ProbeField, ProbeStep, chrono_probe_next, chrono_probe_start,
    };
    let mut state = chrono_probe_start();
    loop {
        let (pmu, name) = match state.device {
            ProbeDevice::IntelPt => (TracePmu::IntelPt, INTEL_PT),
            ProbeDevice::CoreSight => (TracePmu::CoreSight, CORESIGHT),
            ProbeDevice::ArmSpeZero => (TracePmu::ArmSpe, ARM_SPE_ZERO),
            ProbeDevice::ArmSpe => (TracePmu::ArmSpe, ARM_SPE),
        };
        let dir = root.join(name);
        let path = match state.field {
            ProbeField::EventType => dir.join(TYPE_FILE),
            ProbeField::TscFormat => dir.join(FORMAT_DIR).join(TSC),
            ProbeField::TimestampFormat => dir.join(FORMAT_DIR).join(TIMESTAMP),
            ProbeField::Branch => dir.join(FORMAT_DIR).join(BRANCH),
            ProbeField::TsEnable => dir.join(FORMAT_DIR).join(TS_ENABLE),
        };
        let input = read_trim_vesper(&path);
        let text = input.as_deref().unwrap_or_default();
        let detail = match chrono_probe_next(state, input.is_some(), text.as_bytes()) {
            ProbeStep::Read(next) => {
                state = next;
                continue;
            }
            ProbeStep::Absent => return no_pmu(root, read_trim_vesper),
            ProbeStep::Found(found) => {
                return Ok(PmuProbe {
                    pmu,
                    dir,
                    event_type: found.event_type,
                    config: found.config,
                });
            }
            ProbeStep::EmptyType => "cannot parse integer from empty string".into(),
            ProbeStep::InvalidType => "invalid digit found in string".into(),
            ProbeStep::OverflowType => "number too large to fit in target type".into(),
            ProbeStep::InvalidFormat => format!("unsupported format {text:?}"),
        };
        return Err(CaptureError::BadSysfs { path, detail });
    }
}

fn no_pmu(root: &Path, read: fn(&Path) -> Option<String>) -> Result<PmuProbe, CaptureError> {
    const PARANOID: &str = "/proc/sys/kernel/perf_event_paranoid";
    let paranoid = read(Path::new(PARANOID))
        .map(|p| format!(", perf_event_paranoid = {p}"))
        .unwrap_or_default();
    Err(CaptureError::Unavailable {
        reason: format!(
            "no intel_pt, cs_etm or arm_spe PMU under {}{paranoid}",
            root.display()
        ),
    })
}

/// Capture parameters.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CaptureConfig {
    /// Data ring pages (a power of two).
    pub data_pages: usize,
    /// AUX (trace) area pages (a power of two).
    pub aux_pages: usize,
    /// Trace user space only.
    pub user_only: bool,
}

impl Default for CaptureConfig {
    fn default() -> Self {
        Self {
            data_pages: 8,
            aux_pages: 256,
            user_only: true,
        }
    }
}

/// Raw trace bytes captured from a child process.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CapturedTrace {
    pub pmu: TracePmu,
    pub aux: Vec<u8>,
    /// True when trace data was lost: the kernel reported a truncated AUX
    /// record or lost records, or the AUX ring was overrun.
    pub wrapped: bool,
    pub exit_code: Option<i32>,
}

const BAD_RING_SIZE: CaptureError = CaptureError::InvalidConfig("ring sizes must be powers of two");

/// Trace a child using Vesper for device selection, ring validation and
/// perf capture. Discovery errors take precedence over invalid page counts.
#[cfg(vesper_perf)]
pub fn capture_command_vesper(
    root: &Path,
    program: &str,
    args: &[&str],
    config: CaptureConfig,
) -> Result<CapturedTrace, CaptureError> {
    let probe = probe_vesper(root)?;
    if !crate::port::vesper::chrono_capture_pages(config.data_pages as u64, config.aux_pages as u64)
    {
        return Err(BAD_RING_SIZE);
    }
    linux_vesper::capture(
        &probe,
        program,
        args,
        config,
        linux_vesper::Collector::Vesper,
    )
}

/// Trace `program args...` from its `exec` to its exit.
pub fn capture_command(
    root: &Path,
    program: &str,
    args: &[&str],
    config: CaptureConfig,
) -> Result<CapturedTrace, CaptureError> {
    let probe = probe(root)?;
    if !config.data_pages.is_power_of_two() || !config.aux_pages.is_power_of_two() {
        return Err(BAD_RING_SIZE);
    }
    #[cfg(vesper_perf)]
    {
        linux_vesper::capture(&probe, program, args, config, linux_vesper::Collector::Host)
    }
    #[cfg(all(target_os = "linux", not(vesper_perf)))]
    {
        linux::capture(&probe, program, args, config)
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (probe, program, args);
        Err(CaptureError::Unavailable {
            reason: "perf_event_open capture is Linux-only".into(),
        })
    }
}

// The Rust capture: the differential reference of `linux_vesper`, and the
// capture of a build without the Vesper edge (`vesper_perf` unset).
#[cfg(target_os = "linux")]
#[allow(unsafe_code)]
#[cfg_attr(vesper_perf, allow(dead_code))]
pub(crate) mod linux {
    use super::{CaptureConfig, CaptureError, CapturedTrace, PmuProbe};
    use std::io::Write;
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    use std::process::{Command, Stdio};
    use std::sync::atomic::{Ordering, fence};

    /// `perf_event_attr` up to `PERF_ATTR_SIZE_VER5` (112 bytes). No implicit
    /// padding: every field is naturally aligned and the tail is explicit.
    #[repr(C)]
    #[derive(Default)]
    struct Attr {
        event_type: u32,
        size: u32,
        config: u64,
        sample_period: u64,
        sample_type: u64,
        read_format: u64,
        flags: u64,
        wakeup_events: u32,
        bp_type: u32,
        config1: u64,
        config2: u64,
        branch_sample_type: u64,
        sample_regs_user: u64,
        sample_stack_user: u32,
        clockid: i32,
        sample_regs_intr: u64,
        aux_watermark: u32,
        sample_max_stack: u16,
        reserved: u16,
    }
    /// `PERF_ATTR_SIZE_VER5`.
    const PERF_ATTR_SIZE_VER5: usize = 112;
    const _: () = assert!(std::mem::size_of::<Attr>() == PERF_ATTR_SIZE_VER5);

    const FLAG_DISABLED: u64 = 1 << 0;
    const FLAG_EXCLUDE_KERNEL: u64 = 1 << 5;
    const FLAG_EXCLUDE_HV: u64 = 1 << 6;
    const FLAG_ENABLE_ON_EXEC: u64 = 1 << 12;
    const PERF_FLAG_FD_CLOEXEC: libc::c_ulong = 1 << 3;
    // _IO('$', 1)
    const PERF_EVENT_IOC_DISABLE: libc::c_ulong = 0x2401;
    /// `perf_event_open`'s `cpu` for any CPU and `group_fd` for no group.
    const ANY_CPU: libc::c_int = -1;
    const NO_GROUP_FD: libc::c_int = -1;
    /// Pause between drains while the child runs.
    pub(crate) const DRAIN_PAUSE: std::time::Duration = std::time::Duration::from_millis(1);

    // Offsets in `struct perf_event_mmap_page` (uapi/linux/perf_event.h).
    const AUX_HEAD: usize = 1056;
    const AUX_TAIL: usize = 1064;
    const AUX_OFFSET: usize = 1072;
    const AUX_SIZE: usize = 1080;

    pub(crate) struct Mapping {
        pub(crate) ptr: *mut u8,
        pub(crate) len: usize,
    }
    impl Drop for Mapping {
        fn drop(&mut self) {
            // SAFETY: an mmap we own, unmapped once.
            unsafe { libc::munmap(self.ptr.cast(), self.len) };
        }
    }

    fn errno() -> i32 {
        std::io::Error::last_os_error().raw_os_error().unwrap_or(0)
    }

    fn map(
        fd: &OwnedFd,
        len: usize,
        offset: usize,
        call: &'static str,
    ) -> Result<Mapping, CaptureError> {
        // SAFETY: a fresh shared mapping of the perf fd; no address hint.
        let ptr = unsafe {
            libc::mmap(
                std::ptr::null_mut(),
                len,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_SHARED,
                fd.as_raw_fd(),
                offset as libc::off_t,
            )
        };
        if ptr == libc::MAP_FAILED {
            return Err(CaptureError::Os {
                call,
                errno: errno(),
            });
        }
        Ok(Mapping {
            ptr: ptr.cast(),
            len,
        })
    }

    // perf_event_mmap_page data ring fields and record types.
    const DATA_HEAD: usize = 1024;
    const DATA_TAIL: usize = 1032;
    const PERF_RECORD_AUX: u32 = 11;
    const PERF_RECORD_LOST: u32 = 2;
    const PERF_AUX_FLAG_TRUNCATED: u64 = 1;
    /// `struct perf_event_header`: type `u32`, misc `u16`, size `u16`.
    const PERF_EVENT_HEADER_BYTES: u64 = 8;
    const PERF_EVENT_HEADER_SIZE_SHIFT: u32 = 48;
    /// `PERF_RECORD_AUX`: the header, aux_offset, aux_size, then flags.
    const PERF_RECORD_AUX_FLAGS_AT: u64 = 24;
    const PERF_RECORD_AUX_BYTES: u64 = 32;

    pub(crate) struct Rings<'m> {
        pub(crate) base: &'m Mapping,
        pub(crate) aux: &'m Mapping,
        pub(crate) aux_size: u64,
        pub(crate) data_offset: usize,
        pub(crate) data_size: u64,
        pub(crate) bytes: Vec<u8>,
        pub(crate) truncated: bool,
    }

    impl Rings<'_> {
        fn read_u64(&self, offset: usize) -> u64 {
            // SAFETY: `offset` is a u64 field of the mapped header page.
            unsafe { self.base.ptr.add(offset).cast::<u64>().read_volatile() }
        }
        fn write_u64(&self, offset: usize, value: u64) {
            // SAFETY: as above; the tail fields are ours to write.
            unsafe {
                self.base
                    .ptr
                    .add(offset)
                    .cast::<u64>()
                    .write_volatile(value)
            }
        }
        fn data_byte(&self, at: u64) -> u8 {
            let off = self.data_offset + (at % self.data_size) as usize;
            // SAFETY: `off` lies inside the mapped data ring.
            unsafe { self.base.ptr.add(off).read_volatile() }
        }
        fn data_u64(&self, at: u64) -> u64 {
            (0..size_of::<u64>() as u64).fold(0u64, |v, i| {
                v | (u64::from(self.data_byte(at + i)) << (u64::from(u8::BITS) * i))
            })
        }

        /// Copy new AUX bytes and consume data-ring records.
        pub(crate) fn drain(&mut self) {
            let head = self.read_u64(AUX_HEAD);
            fence(Ordering::Acquire);
            let mut at = self.read_u64(AUX_TAIL);
            if head.saturating_sub(at) > self.aux_size {
                self.truncated = true;
                at = head - self.aux_size;
            }
            while at < head {
                let off = (at % self.aux_size) as usize;
                let run = (self.aux_size - at % self.aux_size).min(head - at) as usize;
                // SAFETY: [off, off + run) lies inside the mapped AUX area.
                self.bytes.extend_from_slice(unsafe {
                    std::slice::from_raw_parts(self.aux.ptr.add(off), run)
                });
                at += run as u64;
            }
            fence(Ordering::Release);
            self.write_u64(AUX_TAIL, head);

            let head = self.read_u64(DATA_HEAD);
            fence(Ordering::Acquire);
            let mut at = self.read_u64(DATA_TAIL);
            while at + PERF_EVENT_HEADER_BYTES <= head {
                let header = self.data_u64(at);
                let kind = header as u32;
                let size = u64::from((header >> PERF_EVENT_HEADER_SIZE_SHIFT) as u16);
                if size < PERF_EVENT_HEADER_BYTES {
                    break;
                }
                // PERF_RECORD_AUX: aux_offset, aux_size, flags.
                if kind == PERF_RECORD_AUX
                    && size >= PERF_RECORD_AUX_BYTES
                    && self.data_u64(at + PERF_RECORD_AUX_FLAGS_AT) & PERF_AUX_FLAG_TRUNCATED != 0
                {
                    self.truncated = true;
                }
                if kind == PERF_RECORD_LOST {
                    self.truncated = true;
                }
                at += size;
            }
            fence(Ordering::Release);
            self.write_u64(DATA_TAIL, at.min(head));
        }
    }

    /// The error for a refused `perf_event_open` with `e` as `errno`.
    pub(crate) fn open_error(e: i32) -> CaptureError {
        match e {
            libc::EACCES | libc::EPERM => CaptureError::Unavailable {
                reason: format!(
                    "perf_event_open denied (errno {e}); needs CAP_PERFMON or perf_event_paranoid <= 1"
                ),
            },
            libc::ENOENT | libc::ENODEV | libc::EOPNOTSUPP | libc::EINVAL => {
                CaptureError::Unavailable {
                    reason: format!("the kernel rejected the trace event (errno {e})"),
                }
            }
            _ => CaptureError::Os {
                call: "perf_event_open",
                errno: e,
            },
        }
    }

    /// Start `program args...` waiting on its stdin for the release byte.
    pub(crate) fn spawn_child(
        program: &str,
        args: &[&str],
    ) -> Result<std::process::Child, CaptureError> {
        Command::new("/bin/sh")
            .arg("-c")
            .arg("read _ ; exec \"$0\" \"$@\"")
            .arg(program)
            .args(args)
            .stdin(Stdio::piped())
            .spawn()
            .map_err(|e| CaptureError::Child {
                detail: e.to_string(),
            })
    }

    /// Release the child into `exec` with a newline on its stdin.
    pub(crate) fn release_child(child: &mut std::process::Child) -> Result<(), CaptureError> {
        child
            .stdin
            .take()
            .ok_or_else(|| CaptureError::Child {
                detail: "child stdin missing".into(),
            })?
            .write_all(b"\n")
            .map_err(|e| CaptureError::Child {
                detail: e.to_string(),
            })
    }

    pub(super) fn capture(
        probe: &PmuProbe,
        program: &str,
        args: &[&str],
        config: CaptureConfig,
    ) -> Result<CapturedTrace, CaptureError> {
        let mut child = spawn_child(program, args)?;
        let result = trace_child(probe, &mut child, config);
        if result.is_err() {
            let _ = child.kill();
            let _ = child.wait();
        }
        result
    }

    fn trace_child(
        probe: &PmuProbe,
        child: &mut std::process::Child,
        config: CaptureConfig,
    ) -> Result<CapturedTrace, CaptureError> {
        let mut flags = FLAG_DISABLED | FLAG_ENABLE_ON_EXEC;
        if config.user_only {
            flags |= FLAG_EXCLUDE_KERNEL | FLAG_EXCLUDE_HV;
        }
        let attr = Attr {
            event_type: probe.event_type,
            size: std::mem::size_of::<Attr>() as u32,
            config: probe.config,
            flags,
            ..Default::default()
        };
        // SAFETY: `attr` is a valid, fully initialised perf_event_attr of
        // the size it declares; the other arguments are plain integers.
        let fd = unsafe {
            libc::syscall(
                libc::SYS_perf_event_open,
                &attr as *const Attr,
                child.id() as libc::pid_t,
                ANY_CPU,
                NO_GROUP_FD,
                PERF_FLAG_FD_CLOEXEC,
            )
        };
        if fd < 0 {
            return Err(open_error(errno()));
        }
        // SAFETY: a new descriptor returned by the kernel, owned here.
        let fd = unsafe { OwnedFd::from_raw_fd(fd as libc::c_int) };
        // SAFETY: sysconf has no preconditions.
        let page = unsafe { libc::sysconf(libc::_SC_PAGESIZE) } as usize;
        let base_len = (1 + config.data_pages) * page;
        let aux_len = config.aux_pages * page;
        let base = map(&fd, base_len, 0, "mmap(perf data)")?;
        // SAFETY: the header page is mapped and these u64 fields lie inside it;
        // the kernel reads them at the AUX mmap below.
        unsafe {
            base.ptr
                .add(AUX_OFFSET)
                .cast::<u64>()
                .write_volatile(base_len as u64);
            base.ptr
                .add(AUX_SIZE)
                .cast::<u64>()
                .write_volatile(aux_len as u64);
        }
        let aux = map(&fd, aux_len, base_len, "mmap(perf aux)")?;

        // Release the child into `exec`, which enables the event.
        release_child(child)?;
        // The AUX mapping is writable, so the kernel never overwrites unread
        // data: drain it (advancing aux_tail) while the child runs, and read
        // PERF_RECORD_AUX records to learn whether the kernel had to stop.
        let mut ring = Rings {
            base: &base,
            aux: &aux,
            aux_size: aux_len as u64,
            data_offset: page,
            data_size: (config.data_pages * page) as u64,
            bytes: Vec::new(),
            truncated: false,
        };
        let status = loop {
            ring.drain();
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) => std::thread::sleep(DRAIN_PAUSE),
                Err(e) => {
                    return Err(CaptureError::Child {
                        detail: e.to_string(),
                    });
                }
            }
        };
        // SAFETY: an ioctl without argument on our perf fd.
        unsafe { libc::ioctl(fd.as_raw_fd(), PERF_EVENT_IOC_DISABLE, 0) };
        ring.drain();
        let (bytes, wrapped) = (std::mem::take(&mut ring.bytes), ring.truncated);
        drop(aux);
        drop(base);
        Ok(CapturedTrace {
            pmu: probe.pmu,
            aux: bytes,
            wrapped,
            exit_code: status.code(),
        })
    }
}

/// The capture over the Vesper edge (`vesper-perf/<arch>/src/lib.ves`): the
/// system call, the two mmaps, the ring header and the ring drains are
/// Vesper code over direct C library imports. The host owns the child,
/// result allocation and error conversion.
#[cfg(vesper_perf)]
pub(crate) mod linux_vesper {
    use super::linux::{open_error, release_child, spawn_child};
    use super::{CaptureConfig, CaptureError, CapturedTrace, PmuProbe};
    use crate::port::perf;
    use std::os::fd::IntoRawFd;

    struct Capture(perf::repr::Capture);

    #[derive(Clone, Copy)]
    pub(crate) enum Collector {
        Host,
        Vesper,
    }

    impl Drop for Capture {
        fn drop(&mut self) {
            perf::perf_end(&self.0);
        }
    }

    /// The result allocation belongs to the host. Vesper chooses the exact
    /// extent and consumes both rings in one call, even across the wrap.
    #[derive(Default)]
    pub(crate) struct Rings {
        pub(crate) bytes: Vec<u8>,
        pub(crate) truncated: bool,
    }

    impl Rings {
        #[cfg(test)]
        pub(crate) fn drain(&mut self, map: &perf::repr::RingMap) {
            self.consume(map, &perf::perf_snapshot(map));
        }

        pub(crate) fn consume(
            &mut self,
            map: &perf::repr::RingMap,
            snapshot: &perf::repr::AuxWindow,
        ) {
            let end = self.bytes.len();
            self.bytes.resize(end + snapshot.count as usize, 0);
            self.truncated |= perf::perf_drain(map, snapshot, &mut self.bytes[end..])
                .expect("destination sized to AUX snapshot");
        }

        pub(crate) fn collect(
            &mut self,
            session: &perf::repr::Capture,
            child: &mut std::process::Child,
        ) -> Result<std::process::ExitStatus, CaptureError> {
            loop {
                let (window, final_drain) = match perf::perf_next(session, child.id()) {
                    perf::CapturePoll::More(window) => (window, false),
                    perf::CapturePoll::Final(window) => (window, true),
                    perf::CapturePoll::WaitError(error) => {
                        return Err(CaptureError::Child {
                            detail: std::io::Error::from_raw_os_error((-error) as i32).to_string(),
                        });
                    }
                };
                self.consume(&session.rings, &perf::repr::AuxWindow::from_value(&window));
                if final_drain {
                    return child.wait().map_err(|error| CaptureError::Child {
                        detail: error.to_string(),
                    });
                }
            }
        }
    }

    pub(super) fn capture(
        probe: &PmuProbe,
        program: &str,
        args: &[&str],
        config: CaptureConfig,
        collector: Collector,
    ) -> Result<CapturedTrace, CaptureError> {
        let mut child = spawn_child(program, args)?;
        let result = trace_child(probe, &mut child, config, collector);
        if result.is_err() {
            let _ = child.kill();
            let _ = child.wait();
        }
        result
    }

    fn trace_child(
        probe: &PmuProbe,
        child: &mut std::process::Child,
        config: CaptureConfig,
        collector: Collector,
    ) -> Result<CapturedTrace, CaptureError> {
        let capture = match perf::perf_start(
            u64::from(probe.event_type),
            probe.config,
            u64::from(config.user_only),
            u64::from(child.id()),
            config.data_pages as u64,
            config.aux_pages as u64,
        ) {
            perf::CaptureStart::Ready(session) => perf::repr::Capture::from_value(&session),
            perf::CaptureStart::OpenFailed(error) => return Err(open_error((-error) as i32)),
            perf::CaptureStart::BadGeometry => {
                return Err(CaptureError::InvalidConfig("invalid perf ring layout"));
            }
            perf::CaptureStart::DataFailed(error) => {
                return Err(CaptureError::Os {
                    call: "mmap(perf data)",
                    errno: (-error) as i32,
                });
            }
            perf::CaptureStart::AuxFailed(error) => {
                return Err(CaptureError::Os {
                    call: "mmap(perf aux)",
                    errno: (-error) as i32,
                });
            }
        };
        collect_session(capture, child, probe.pmu, collector)
    }

    pub(crate) fn collect_session(
        capture: perf::repr::Capture,
        child: &mut std::process::Child,
        pmu: super::TracePmu,
        collector: Collector,
    ) -> Result<CapturedTrace, CaptureError> {
        let mut ring = Rings::default();
        let status = match collector {
            Collector::Host => {
                let capture = Capture(capture);
                release_child(child)?;
                ring.collect(&capture.0, child)?
            }
            Collector::Vesper => {
                let Some(pipe) = child.stdin.take() else {
                    perf::perf_end(&capture);
                    return Err(CaptureError::Child {
                        detail: "child stdin missing".into(),
                    });
                };
                // The call consumes both the release pipe and the session.
                ring.truncated = match perf::perf_collect(
                    &capture,
                    child.id(),
                    pipe.into_raw_fd(),
                    &mut ring.bytes,
                ) {
                    perf::CaptureResult::Complete(lost) => lost,
                    perf::CaptureResult::ReleaseError(code)
                    | perf::CaptureResult::WaitError(code) => {
                        return Err(CaptureError::Child {
                            detail: std::io::Error::from_raw_os_error((-code) as i32).to_string(),
                        });
                    }
                    perf::CaptureResult::DrainError(code) => {
                        return Err(CaptureError::Os {
                            call: "drain(perf aux)",
                            errno: (-code) as i32,
                        });
                    }
                };
                child.wait().map_err(|error| CaptureError::Child {
                    detail: error.to_string(),
                })?
            }
        };
        Ok(CapturedTrace {
            pmu,
            aux: ring.bytes,
            wrapped: ring.truncated,
            exit_code: status.code(),
        })
    }
}

#[cfg(test)]
mod capture_port_tests {
    use super::*;

    #[cfg(vesper_perf)]
    #[test]
    fn live_capture_agrees_with_the_rust_host() {
        const REQUIRE_CAPTURE: &str = "VESPER_CHRONO_REQUIRE_CAPTURE";
        const PROGRAM: &str = "/bin/true";
        let required = std::env::var_os(REQUIRE_CAPTURE).is_some();
        let root = Path::new(SYSFS_PMU_ROOT);
        let config = CaptureConfig::default();
        let reference = probe(root).and_then(|found| linux::capture(&found, PROGRAM, &[], config));
        let observed = capture_command_vesper(root, PROGRAM, &[], config);
        match (reference, observed) {
            (Ok(expected), Ok(actual)) => {
                assert_eq!(actual.pmu, expected.pmu);
                assert_eq!(actual.exit_code, expected.exit_code);
                assert_eq!(actual.exit_code, Some(0));
                eprintln!(
                    "captured {:?} AUX bytes, Rust {} and Vesper {}",
                    actual.pmu,
                    expected.aux.len(),
                    actual.aux.len()
                );
                if required {
                    assert!(!expected.aux.is_empty() && !actual.aux.is_empty());
                }
                if actual.pmu == TracePmu::IntelPt {
                    // Different executions need not follow identical paths.
                    // Compare both decoders on each actual AUX stream.
                    for bytes in [&expected.aux, &actual.aux] {
                        let packets =
                            crate::ipt::PtDecoder::sync(bytes).and_then(Iterator::collect);
                        assert_eq!(crate::trace::decode_packets(bytes, true), packets);
                    }
                }
            }
            (Err(expected), Err(actual)) => {
                assert_eq!(actual, expected);
                assert!(
                    !required,
                    "{REQUIRE_CAPTURE} set but acquisition failed: {actual}"
                );
                eprintln!("hardware trace acquisition unavailable: {actual}");
            }
            (rust, vesper) => panic!("capture disagreed: Rust {rust:?}, Vesper {vesper:?}"),
        }
    }

    #[test]
    fn capture_parse_format_matches_rust() {
        let cases = [
            "",
            "config:",
            "config:10",
            " config:0-3\n",
            "config:0-63",
            "config1:0-7",
            "config:7-0",
            "config:64",
            "config:a",
            "config:0-1-2",
            "config:+1",
        ];
        for text in cases {
            assert_eq!(parse_format(text), parse_format_rust(text), "text={text:?}");
        }
    }
}
