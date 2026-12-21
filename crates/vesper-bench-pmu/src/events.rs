//! Extended hardware-event selection (§41.1): L1D and LLC read misses,
//! branch mispredictions, reference cycles, SIMD operations and Top-Down
//! (TMA) slots, each encoded only where the OS exposes it.
//!
//! Encodings come from two places, in order:
//!
//! 1. Linux generic events (`PERF_TYPE_HARDWARE`, `PERF_TYPE_HW_CACHE`),
//!    which the kernel maps to the CPU's own event or rejects.
//! 2. Named sysfs aliases of a core PMU device
//!    (`/sys/bus/event_source/devices/<pmu>/events/<alias>`), encoded with
//!    that device's `format/` bit layout. Intel publishes `slots` and
//!    `topdown-be-bound`; Arm PMUv3 publishes `stall_slot`,
//!    `stall_slot_backend`, `ase_spec` and `sve_inst_spec`.
//!
//! An event with neither encoding is [`UnavailableReason::EventNotExposed`].
//! Parsing is pure and tested on fixtures; opening events is Linux-only.
use crate::{Unavailable, UnavailableReason};
use std::collections::BTreeMap;

/// Where Linux lists PMU devices (`<pmu>/type`, `events/`, `format/`).
pub(crate) const EVENT_SOURCE_DEVICES: &str = "/sys/bus/event_source/devices";
/// Core PMU device names: x86 (`cpu`), the hybrid P-core PMU (`cpu_core`),
/// and the prefix of Arm PMUv3 devices (`armv8_pmuv3_0`, ...).
pub(crate) const CPU_PMU: &str = "cpu";
#[cfg(any(not(vesper_port), test))]
const CPU_CORE_PMU: &str = "cpu_core";
#[cfg(any(not(vesper_port), test))]
const ARMV8_PMUV3_PREFIX: &str = "armv8_pmuv3";
/// Rust reference for [`is_core_pmu`].
#[cfg(any(not(vesper_port), test))]
fn is_core_pmu_rust(name: &str) -> bool {
    name == CPU_PMU || name == CPU_CORE_PMU || name.starts_with(ARMV8_PMUV3_PREFIX)
}
/// Whether `name` is a core PMU device under [`EVENT_SOURCE_DEVICES`].
pub(crate) fn is_core_pmu(name: &str) -> bool {
    #[cfg(vesper_port)]
    {
        crate::binding::pmu_core_device(name.as_bytes())
    }
    #[cfg(not(vesper_port))]
    {
        is_core_pmu_rust(name)
    }
}

/// [`EventEncoding::source`] of a Linux generic event.
const GENERIC_SOURCE: &str = "generic";

/// `format/<term>` word names and their [`FormatSpec::word`] indices; only
/// the words of perf_event_attr v0 (`config`, `config1`) are encodable.
#[cfg(any(not(vesper_port), test))]
const CONFIG_TERM: &str = "config";
#[cfg(any(not(vesper_port), test))]
const CONFIG1_TERM: &str = "config1";
const CONFIG_WORD: u8 = 0;
const CONFIG1_WORD: u8 = 1;
const CONFIG_WORDS: usize = 2;
/// Most bit ranges accepted in one `format/<term>` file.
const MAX_FORMAT_RANGES: usize = 8;
/// Most `format/` terms read from one device.
const MAX_FORMAT_TERMS: usize = 64;
/// Longest sysfs event string accepted, in bytes.
const MAX_SYSFS_EVENT_LEN: usize = 512;
/// Most bytes read from one sysfs file.
const MAX_SYSFS_FILE_BYTES: u64 = 4096;
/// The value of a bare event term such as `edge`.
const BARE_TERM_VALUE: &str = "1";

/// Events beyond the cycles/instructions pair every provider reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum HardwareEvent {
    RefCycles,
    L1dReadMisses,
    LlcReadMisses,
    BranchMispredicts,
    SimdOperations,
    TmaSlots,
    TmaBackendBoundSlots,
}
impl HardwareEvent {
    pub const ALL: [HardwareEvent; 7] = [
        Self::RefCycles,
        Self::L1dReadMisses,
        Self::LlcReadMisses,
        Self::BranchMispredicts,
        Self::SimdOperations,
        Self::TmaSlots,
        Self::TmaBackendBoundSlots,
    ];
    pub const fn name(self) -> &'static str {
        match self {
            Self::RefCycles => "ref-cycles",
            Self::L1dReadMisses => "l1d-read-misses",
            Self::LlcReadMisses => "llc-read-misses",
            Self::BranchMispredicts => "branch-mispredicts",
            Self::SimdOperations => "simd-ops",
            Self::TmaSlots => "tma-slots",
            Self::TmaBackendBoundSlots => "tma-backend-bound",
        }
    }
    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|e| e.name() == name)
    }
    /// The Linux generic encoding `(type, config)`, if one exists.
    #[cfg(vesper_port)]
    pub fn generic(self) -> Option<(u32, u64)> {
        let id = match self {
            Self::RefCycles => 0,
            Self::L1dReadMisses => 1,
            Self::LlcReadMisses => 2,
            Self::BranchMispredicts => 3,
            Self::SimdOperations => 4,
            Self::TmaSlots => 5,
            Self::TmaBackendBoundSlots => 6,
        };
        let r = crate::binding::pmu_generic_encoding(id);
        if r.ok.get() {
            Some((r.event_type.get(), r.config))
        } else {
            None
        }
    }

    #[cfg(any(not(vesper_port), test))]
    const fn generic_rust(self) -> Option<(u32, u64)> {
        // include/uapi/linux/perf_event.h
        const PERF_TYPE_HARDWARE: u32 = 0;
        const PERF_TYPE_HW_CACHE: u32 = 3;
        const PERF_COUNT_HW_BRANCH_MISSES: u64 = 5;
        const PERF_COUNT_HW_REF_CPU_CYCLES: u64 = 9;
        const PERF_COUNT_HW_CACHE_L1D: u64 = 0;
        const PERF_COUNT_HW_CACHE_LL: u64 = 2;
        const PERF_COUNT_HW_CACHE_OP_READ: u64 = 0;
        const PERF_COUNT_HW_CACHE_RESULT_MISS: u64 = 1;
        // PERF_TYPE_HW_CACHE config: id | (op_id << 8) | (op_result_id << 16).
        const CACHE_OP_SHIFT: u64 = 8;
        const CACHE_RESULT_SHIFT: u64 = 16;
        const fn read_misses(cache: u64) -> u64 {
            cache
                | (PERF_COUNT_HW_CACHE_OP_READ << CACHE_OP_SHIFT)
                | (PERF_COUNT_HW_CACHE_RESULT_MISS << CACHE_RESULT_SHIFT)
        }
        match self {
            Self::RefCycles => Some((PERF_TYPE_HARDWARE, PERF_COUNT_HW_REF_CPU_CYCLES)),
            Self::BranchMispredicts => Some((PERF_TYPE_HARDWARE, PERF_COUNT_HW_BRANCH_MISSES)),
            Self::L1dReadMisses => Some((PERF_TYPE_HW_CACHE, read_misses(PERF_COUNT_HW_CACHE_L1D))),
            Self::LlcReadMisses => Some((PERF_TYPE_HW_CACHE, read_misses(PERF_COUNT_HW_CACHE_LL))),
            _ => None,
        }
    }
    /// sysfs alias names, Intel first, then Arm.
    pub const fn sysfs_aliases(self) -> &'static [&'static str] {
        match self {
            Self::TmaSlots => &["slots", "stall_slot"],
            Self::TmaBackendBoundSlots => &["topdown-be-bound", "stall_slot_backend"],
            Self::SimdOperations => &["ase_spec", "sve_inst_spec"],
            _ => &[],
        }
    }
}

/// One resolved event encoding for `perf_event_open`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EventEncoding {
    pub event: HardwareEvent,
    pub event_type: u32,
    pub config: u64,
    pub config1: u64,
    /// `generic` or `sysfs:<pmu>/<alias>`.
    pub source: String,
}

/// A parsed `format/<term>` file such as `config:0-7,21` or `config1:0-15`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FormatSpec {
    /// 0 = config, 1 = config1.
    pub word: u8,
    /// Inclusive bit ranges, low to high.
    pub ranges: Vec<(u32, u32)>,
}

fn bad(what: &'static str) -> Unavailable {
    Unavailable::new(UnavailableReason::InvalidMetadata, what)
}

#[cfg(vesper_port)]
fn format_error(code: u32) -> Unavailable {
    const ERR_FORMAT_WORD: u32 = 2;
    const ERR_FORMAT_BIT: u32 = 3;
    const ERR_FORMAT_RANGE: u32 = 4;
    const ERR_FORMAT_RANGES: u32 = 5;
    bad(match code {
        ERR_FORMAT_WORD => "sysfs format word",
        ERR_FORMAT_BIT => "sysfs format bit",
        ERR_FORMAT_RANGE => "sysfs format range",
        ERR_FORMAT_RANGES => "sysfs format ranges",
        _ => "sysfs format",
    })
}

#[cfg(vesper_port)]
pub fn parse_format(text: &str) -> Result<FormatSpec, Unavailable> {
    const PACKED_HI_SHIFT: u64 = 8;
    const PACKED_MASK: u64 = 0xff;

    let mut raw = [0u64; MAX_FORMAT_RANGES];
    let r = crate::binding::pmu_parse_format(text.as_bytes(), &mut raw);
    if !r.ok.get() {
        return Err(format_error(r.err_code.get()));
    }
    let count = r.count as usize;
    let ranges = raw[..count]
        .iter()
        .map(|&p| {
            (
                (p & PACKED_MASK) as u32,
                ((p >> PACKED_HI_SHIFT) & PACKED_MASK) as u32,
            )
        })
        .collect();
    Ok(FormatSpec {
        word: r.word.get() as u8,
        ranges,
    })
}

#[cfg(any(not(vesper_port), test))]
fn parse_format_rust(text: &str) -> Result<FormatSpec, Unavailable> {
    let (word, bits) = text
        .trim()
        .split_once(':')
        .ok_or_else(|| bad("sysfs format"))?;
    let word = match word {
        CONFIG_TERM => CONFIG_WORD,
        CONFIG1_TERM => CONFIG1_WORD,
        // config2/config3 need a larger perf_event_attr than this crate's v0.
        _ => return Err(bad("sysfs format word")),
    };
    let mut ranges = Vec::new();
    for part in bits.split(',') {
        let (lo, hi) = match part.split_once('-') {
            Some((lo, hi)) => (lo, hi),
            None => (part, part),
        };
        let lo: u32 = lo.parse().map_err(|_| bad("sysfs format bit"))?;
        let hi: u32 = hi.parse().map_err(|_| bad("sysfs format bit"))?;
        if lo > hi || hi >= u64::BITS {
            return Err(bad("sysfs format range"));
        }
        ranges.push((lo, hi));
    }
    if ranges.is_empty() || ranges.len() > MAX_FORMAT_RANGES {
        return Err(bad("sysfs format ranges"));
    }
    Ok(FormatSpec { word, ranges })
}

/// Scatters `value` into the format's bit ranges, low bits first.
#[cfg(vesper_port)]
fn place(spec: &FormatSpec, value: u64) -> Result<u64, Unavailable> {
    const PACKED_HI_SHIFT: u64 = 8;
    let mut packed = [0u64; MAX_FORMAT_RANGES];
    let n = spec.ranges.len().min(MAX_FORMAT_RANGES);
    for (slot, &(lo, hi)) in packed[..n].iter_mut().zip(&spec.ranges) {
        *slot = u64::from(lo) | (u64::from(hi) << PACKED_HI_SHIFT);
    }
    let r = crate::binding::pmu_place_bits(&packed[..n], value);
    if r.ok.get() {
        Ok(r.word)
    } else {
        Err(bad("sysfs event value exceeds format"))
    }
}

#[cfg(any(not(vesper_port), test))]
fn place_rust(spec: &FormatSpec, mut value: u64) -> Result<u64, Unavailable> {
    let mut out = 0u64;
    for &(lo, hi) in &spec.ranges {
        let width = hi - lo + 1;
        let mask = if width == u64::BITS {
            u64::MAX
        } else {
            (1u64 << width) - 1
        };
        out |= (value & mask) << lo;
        value = if width == u64::BITS {
            0
        } else {
            value >> width
        };
    }
    if value != 0 {
        return Err(bad("sysfs event value exceeds format"));
    }
    Ok(out)
}

/// Encodes a sysfs event string such as `event=0x00,umask=0x81` with the
/// device's format files. A bare term (`edge`) means value 1.
pub fn encode_sysfs_event(
    text: &str,
    formats: &BTreeMap<String, FormatSpec>,
) -> Result<(u64, u64), Unavailable> {
    encode_with(text, formats, place)
}

fn encode_with(
    text: &str,
    formats: &BTreeMap<String, FormatSpec>,
    scatter: impl Fn(&FormatSpec, u64) -> Result<u64, Unavailable>,
) -> Result<(u64, u64), Unavailable> {
    let mut words = [0u64; CONFIG_WORDS];
    let text = text.trim();
    if text.is_empty() || text.len() > MAX_SYSFS_EVENT_LEN {
        return Err(bad("sysfs event"));
    }
    for term in text.split(',') {
        let (name, value) = match term.split_once('=') {
            Some((n, v)) => (n.trim(), v.trim()),
            None => (term.trim(), BARE_TERM_VALUE),
        };
        let value = if let Some(hex) = value.strip_prefix("0x") {
            u64::from_str_radix(hex, 16)
        } else {
            value.parse()
        }
        .map_err(|_| bad("sysfs event value"))?;
        let spec = formats.get(name).ok_or_else(|| bad("sysfs event term"))?;
        words[usize::from(spec.word)] |= scatter(spec, value)?;
    }
    Ok((
        words[usize::from(CONFIG_WORD)],
        words[usize::from(CONFIG1_WORD)],
    ))
}

/// A read-only view of one PMU device directory, so resolution can be
/// tested without sysfs.
pub trait PmuDevice {
    fn name(&self) -> &str;
    fn type_id(&self) -> Option<u32>;
    fn event(&self, alias: &str) -> Option<String>;
    fn format(&self, term: &str) -> Option<String>;
    fn format_terms(&self) -> Vec<String>;
}

#[cfg(vesper_port)]
pub use resolve_event_vesper as resolve_event;

#[cfg(test)]
fn formats_of(device: &dyn PmuDevice) -> Result<BTreeMap<String, FormatSpec>, Unavailable> {
    let mut formats = BTreeMap::new();
    for term in device.format_terms().into_iter().take(MAX_FORMAT_TERMS) {
        if let Some(text) = device.format(&term) {
            formats.insert(term, parse_format_rust(&text)?);
        }
    }
    Ok(formats)
}

/// Resolves `event` to an encoding: generic first, then the first device
/// alias that encodes. Malformed sysfs data is an error, not a skip.
#[cfg(test)]
fn resolve_event_rust(
    event: HardwareEvent,
    devices: &[&dyn PmuDevice],
) -> Result<EventEncoding, Unavailable> {
    if let Some((event_type, config)) = event.generic_rust() {
        return Ok(EventEncoding {
            event,
            event_type,
            config,
            config1: 0,
            source: GENERIC_SOURCE.into(),
        });
    }
    for device in devices {
        for alias in event.sysfs_aliases() {
            let Some(text) = device.event(alias) else {
                continue;
            };
            let event_type = device.type_id().ok_or_else(|| bad("sysfs pmu type"))?;
            let (config, config1) = encode_with(&text, &formats_of(*device)?, place_rust)?;
            return Ok(EventEncoding {
                event,
                event_type,
                config,
                config1,
                source: format!("sysfs:{}/{alias}", device.name()),
            });
        }
    }
    Err(Unavailable::new(
        UnavailableReason::EventNotExposed,
        event.name(),
    ))
}

#[cfg(all(vesper_port, test))]
fn encoded_words(
    text: &str,
    formats: &BTreeMap<String, FormatSpec>,
) -> Result<(u64, u64), Unavailable> {
    let mut names = Vec::new();
    let mut name_ends = Vec::new();
    let mut words = Vec::new();
    let mut ends = Vec::new();
    let mut lows = Vec::new();
    let mut highs = Vec::new();
    for (name, spec) in formats {
        names.extend_from_slice(name.as_bytes());
        name_ends.push(names.len() as u64);
        words.push(spec.word);
        for &(lo, hi) in &spec.ranges {
            lows.push(lo);
            highs.push(hi);
        }
        ends.push(lows.len() as u64);
    }
    let result = crate::binding::pmu_encode_event(
        text.as_bytes(),
        &names,
        &name_ends,
        &words,
        &ends,
        &lows,
        &highs,
        false,
    );
    event_words(result)
}

#[cfg(vesper_port)]
fn event_words(result: crate::binding::repr::EventWords) -> Result<(u64, u64), Unavailable> {
    const INVALID_TEXT: u32 = 1;
    const INVALID_VALUE: u32 = 2;
    const UNKNOWN_TERM: u32 = 3;
    const EXCESS_BITS: u32 = 4;
    let actual = match result.status.get() {
        0 => Ok((result.config, result.config1)),
        INVALID_TEXT => Err(bad("sysfs event")),
        INVALID_VALUE => Err(bad("sysfs event value")),
        UNKNOWN_TERM => Err(bad("sysfs event term")),
        EXCESS_BITS => Err(bad("sysfs event value exceeds format")),
        code => panic!("unknown status {code}"),
    };

    #[cfg(test)]
    if actual.is_err() {
        assert_eq!((result.config, result.config1), (0, 0));
    }
    actual
}

/// Resolve generic events first, then probe devices in order. Vesper selects
/// the first matching alias and encodes it. Malformed sysfs data stops lookup.
#[cfg(vesper_port)]
pub fn resolve_event_vesper(
    event: HardwareEvent,
    devices: &[&dyn PmuDevice],
) -> Result<EventEncoding, Unavailable> {
    use crate::binding::{pmu_alias_request, pmu_parse_event};
    const ALIAS_BYTES: usize = "stall_slot_backend".len();
    if let Some((event_type, config)) = event.generic() {
        return Ok(EventEncoding {
            event,
            event_type,
            config,
            config1: 0,
            source: GENERIC_SOURCE.into(),
        });
    }
    let id = pmu_parse_event(event.name().as_bytes()).ok_or_else(|| bad("event name"))?;
    let mut alias = [0; ALIAS_BYTES];
    let mut ordinal = 0;
    loop {
        let request = pmu_alias_request(id, devices.len() as u64, ordinal, &mut alias);
        if request.length == 0 {
            return Err(Unavailable::new(
                UnavailableReason::EventNotExposed,
                event.name(),
            ));
        }
        let device = devices
            .get(request.device as usize)
            .ok_or_else(|| bad("sysfs pmu index"))?;
        let name = alias
            .get(..request.length as usize)
            .and_then(|bytes| std::str::from_utf8(bytes).ok())
            .ok_or_else(|| bad("sysfs event alias"))?;
        let Some(text) = device.event(name) else {
            ordinal += 1;
            continue;
        };
        let event_type = device.type_id().ok_or_else(|| bad("sysfs pmu type"))?;
        let mut table = crate::binding::pmu_table_new();
        for term in device.format_terms().into_iter().take(MAX_FORMAT_TERMS) {
            if let Some(spec) = device.format(&term) {
                let status =
                    crate::binding::pmu_table_add(&mut table, term.as_bytes(), spec.as_bytes());
                if status != 0 {
                    return Err(format_error(status));
                }
            }
        }
        let (config, config1) =
            event_words(crate::binding::pmu_table_encode(&table, text.as_bytes()))?;
        return Ok(EventEncoding {
            event,
            event_type,
            config,
            config1,
            source: format!("sysfs:{}/{name}", device.name()),
        });
    }
}

/// The host's core PMU devices under `/sys/bus/event_source/devices`.
pub struct SysfsDevice {
    name: String,
    path: std::path::PathBuf,
}
fn read_small(path: &std::path::Path) -> Option<String> {
    use std::io::Read;
    let file = std::fs::File::open(path).ok()?;
    let mut text = String::new();
    file.take(MAX_SYSFS_FILE_BYTES)
        .read_to_string(&mut text)
        .ok()?;
    Some(text.trim().to_string())
}
impl PmuDevice for SysfsDevice {
    fn name(&self) -> &str {
        &self.name
    }
    fn type_id(&self) -> Option<u32> {
        read_small(&self.path.join("type"))?.parse().ok()
    }
    fn event(&self, alias: &str) -> Option<String> {
        read_small(&self.path.join("events").join(alias))
    }
    fn format(&self, term: &str) -> Option<String> {
        read_small(&self.path.join("format").join(term))
    }
    fn format_terms(&self) -> Vec<String> {
        std::fs::read_dir(self.path.join("format"))
            .map(|d| {
                d.flatten()
                    .filter_map(|e| e.file_name().into_string().ok())
                    .collect()
            })
            .unwrap_or_default()
    }
}
/// Core PMU devices (`cpu`, `cpu_core`, `armv8_pmuv3*`); empty off Linux.
pub fn host_core_pmus() -> Vec<SysfsDevice> {
    let root = std::path::Path::new(EVENT_SOURCE_DEVICES);
    let mut devices: Vec<SysfsDevice> = std::fs::read_dir(root)
        .map(|d| {
            d.flatten()
                .filter_map(|e| e.file_name().into_string().ok())
                .filter(|n| is_core_pmu(n))
                .map(|name| SysfsDevice {
                    path: root.join(&name),
                    name,
                })
                .collect()
        })
        .unwrap_or_default();
    devices.sort_by(|a, b| a.name.cmp(&b.name));
    devices
}
/// [`resolve_event`] against [`host_core_pmus`].
pub fn resolve_host_event(event: HardwareEvent) -> Result<EventEncoding, Unavailable> {
    let devices = host_core_pmus();
    let refs: Vec<&dyn PmuDevice> = devices.iter().map(|d| d as &dyn PmuDevice).collect();
    resolve_event(event, &refs)
}

#[cfg(test)]
mod tests {
    use super::*;
    struct Fixture {
        name: &'static str,
        type_id: Option<u32>,
        events: &'static [(&'static str, &'static str)],
        formats: &'static [(&'static str, &'static str)],
    }
    impl PmuDevice for Fixture {
        fn name(&self) -> &str {
            self.name
        }
        fn type_id(&self) -> Option<u32> {
            self.type_id
        }
        fn event(&self, alias: &str) -> Option<String> {
            self.events
                .iter()
                .find(|(a, _)| *a == alias)
                .map(|(_, t)| t.to_string())
        }
        fn format(&self, term: &str) -> Option<String> {
            self.formats
                .iter()
                .find(|(a, _)| *a == term)
                .map(|(_, t)| t.to_string())
        }
        fn format_terms(&self) -> Vec<String> {
            self.formats.iter().map(|(t, _)| t.to_string()).collect()
        }
    }
    // Shapes copied from an Intel Ice Lake and an Arm Neoverse N1 sysfs tree.
    const INTEL: Fixture = Fixture {
        name: "cpu",
        type_id: Some(4),
        events: &[
            ("slots", "event=0x00,umask=0x4"),
            ("topdown-be-bound", "event=0x00,umask=0x83"),
        ],
        formats: &[
            ("event", "config:0-7"),
            ("umask", "config:8-15"),
            ("edge", "config:18"),
            ("cmask", "config:24-31"),
        ],
    };
    const ARM: Fixture = Fixture {
        name: "armv8_pmuv3_0",
        type_id: Some(8),
        events: &[
            ("stall_slot", "event=0x003F"),
            ("stall_slot_backend", "event=0x003D"),
            ("ase_spec", "event=0x0074"),
        ],
        formats: &[("event", "config:0-15"), ("long", "config1:0")],
    };

    #[test]
    fn generic_events_use_the_kernel_abi_encodings() {
        let l1 = resolve_event(HardwareEvent::L1dReadMisses, &[]).unwrap();
        assert_eq!((l1.event_type, l1.config), (3, 0x10000));
        let llc = resolve_event(HardwareEvent::LlcReadMisses, &[]).unwrap();
        assert_eq!((llc.event_type, llc.config), (3, 0x10002));
        let br = resolve_event(HardwareEvent::BranchMispredicts, &[]).unwrap();
        assert_eq!(
            (br.event_type, br.config, br.source.as_str()),
            (0, 5, "generic")
        );
        let refc = resolve_event(HardwareEvent::RefCycles, &[]).unwrap();
        assert_eq!((refc.event_type, refc.config), (0, 9));
    }

    #[test]
    fn tma_and_simd_come_from_sysfs_aliases_or_are_not_exposed() {
        let slots = resolve_event(HardwareEvent::TmaSlots, &[&INTEL]).unwrap();
        assert_eq!((slots.event_type, slots.config), (4, 0x0400));
        assert_eq!(slots.source, "sysfs:cpu/slots");
        let be = resolve_event(HardwareEvent::TmaBackendBoundSlots, &[&INTEL]).unwrap();
        assert_eq!(be.config, 0x8300);
        let arm = resolve_event(HardwareEvent::TmaBackendBoundSlots, &[&ARM]).unwrap();
        assert_eq!((arm.event_type, arm.config), (8, 0x3d));
        let simd = resolve_event(HardwareEvent::SimdOperations, &[&INTEL, &ARM]).unwrap();
        assert_eq!(simd.source, "sysfs:armv8_pmuv3_0/ase_spec");
        assert_eq!(
            resolve_event(HardwareEvent::SimdOperations, &[&INTEL])
                .unwrap_err()
                .reason,
            UnavailableReason::EventNotExposed
        );
        assert_eq!(
            resolve_event(HardwareEvent::TmaSlots, &[])
                .unwrap_err()
                .reason,
            UnavailableReason::EventNotExposed
        );
    }

    #[test]
    fn formats_scatter_bits_and_reject_malformed_data() {
        let split = parse_format("config:0-3,8-11").unwrap();
        assert_eq!(split.ranges, [(0, 3), (8, 11)]);
        assert_eq!(place(&split, 0xab).unwrap(), 0xa0b);
        assert!(place(&split, 0x1ab).is_err());
        let mut formats = BTreeMap::new();
        formats.insert("event".to_string(), parse_format("config:0-7").unwrap());
        formats.insert("edge".to_string(), parse_format("config:18").unwrap());
        formats.insert("long".to_string(), parse_format("config1:0").unwrap());
        assert_eq!(
            encode_sysfs_event("event=0x3c,edge,long=1", &formats).unwrap(),
            (0x3c | 1 << 18, 1)
        );
        for bad in ["event=0x100", "nope=1", "event=zz", "", "event=0x1,edge=2"] {
            assert!(encode_sysfs_event(bad, &formats).is_err(), "{bad}");
        }
        for bad in [
            "config2:0-7",
            "config:7-0",
            "config:64",
            "config",
            "config:a",
        ] {
            assert!(parse_format(bad).is_err(), "{bad}");
        }
        let broken = Fixture {
            formats: &[("event", "config:0-3")],
            ..ARM
        };
        assert_eq!(
            resolve_event(HardwareEvent::TmaSlots, &[&broken])
                .unwrap_err()
                .reason,
            UnavailableReason::InvalidMetadata
        );
        let untyped = Fixture {
            type_id: None,
            ..ARM
        };
        assert!(resolve_event(HardwareEvent::TmaSlots, &[&untyped]).is_err());
    }

    #[test]
    fn names_round_trip() {
        for event in HardwareEvent::ALL {
            assert_eq!(HardwareEvent::parse(event.name()), Some(event));
        }
        assert_eq!(HardwareEvent::parse("cycles"), None);
    }

    #[cfg(vesper_port)]
    #[test]
    fn event_discovery_matches_rust() {
        use crate::binding::{pmu_alias, pmu_core_device, pmu_parse_event};
        const SENTINEL: u8 = 0xa5;
        for (index, event) in HardwareEvent::ALL.into_iter().enumerate() {
            let id = u32::try_from(index).unwrap();
            let name = event.name().as_bytes();
            assert_eq!(pmu_parse_event(name), Some(id));
            for end in 0..name.len() {
                assert_eq!(pmu_parse_event(&name[..end]), None);
            }
            for pos in 0..name.len() {
                let mut invalid = name.to_vec();
                invalid[pos] = 0;
                assert_eq!(pmu_parse_event(&invalid), None);
            }
            let aliases = event.sysfs_aliases();
            for (slot, alias) in aliases.iter().enumerate() {
                for capacity in 0..=alias.len() + 1 {
                    let mut bytes = vec![SENTINEL; capacity];
                    let len = pmu_alias(id, slot as u32, &mut bytes);
                    assert_eq!(len, alias.len() as u64);
                    let mut expected = vec![SENTINEL; capacity];
                    if capacity >= alias.len() {
                        expected[..alias.len()].copy_from_slice(alias.as_bytes());
                    }
                    assert_eq!(bytes, expected);
                }
            }
            assert_eq!(pmu_alias(id, aliases.len() as u32, &mut []), 0);
        }
        assert_eq!(pmu_alias(u32::MAX, 0, &mut []), 0);
        for device in [
            "",
            "cpu",
            "cpu_core",
            "cpu_atom",
            "uncore",
            "armv8_pmuv3",
            "armv8_pmuv3_0",
            "armv8_pmuv",
            "CPU",
            "cpu\0",
        ] {
            assert_eq!(is_core_pmu(device), is_core_pmu_rust(device));
            assert_eq!(pmu_core_device(device.as_bytes()), is_core_pmu_rust(device));
        }
        if let Ok(entries) = std::fs::read_dir(EVENT_SOURCE_DEVICES) {
            for entry in entries.flatten() {
                if let Some(name) = entry.file_name().to_str() {
                    assert_eq!(is_core_pmu(name), is_core_pmu_rust(name), "{name}");
                    assert_eq!(
                        pmu_core_device(name.as_bytes()),
                        is_core_pmu_rust(name),
                        "{name}"
                    );
                }
            }
        }
    }

    #[cfg(vesper_port)]
    #[test]
    fn ordered_device_resolution_matches_rust() {
        let fixtures = [
            INTEL,
            ARM,
            Fixture {
                events: &[],
                ..INTEL
            },
            Fixture {
                type_id: None,
                ..ARM
            },
            Fixture {
                formats: &[("event", "unknown:0")],
                ..ARM
            },
            Fixture {
                events: &[("slots", "unknown=1"), ("stall_slot", "event=1")],
                ..INTEL
            },
            Fixture {
                events: &[("sve_inst_spec", "event=0x42,long")],
                ..ARM
            },
            Fixture {
                events: &[("slots", "event=256")],
                ..INTEL
            },
            Fixture {
                events: &[("slots", "event=+"), ("ase_spec", "")],
                ..INTEL
            },
        ];
        let host = host_core_pmus();
        let devices: Vec<&dyn PmuDevice> = host.iter().map(|d| d as &dyn PmuDevice).collect();
        let mut comparisons = 0;
        for event in HardwareEvent::ALL {
            let mut check = |input: &[&dyn PmuDevice]| {
                assert_eq!(
                    resolve_event(event, input),
                    resolve_event_rust(event, input),
                    "{event:?}"
                );
                comparisons += 1;
            };
            check(&[]);
            check(&devices);
            for first in &fixtures {
                check(&[first]);
                for second in &fixtures {
                    check(&[first, second]);
                }
            }
        }
        println!("flip-gate differential differences=0 cases={comparisons}");
    }

    #[cfg(vesper_port)]
    #[test]
    fn ordered_device_resolution_preserves_reads_and_format_limits() {
        use std::cell::RefCell;

        // An implementation can return the same encoding while incorrectly
        // probing another alias or reading files after a malformed format.
        struct Recording<'a> {
            reads: &'a RefCell<Vec<(&'static str, String)>>,
            name: &'static str,
            alias: &'static str,
            value: &'a str,
            format_index: usize,
        }
        impl Recording<'_> {
            fn record(&self, path: &str) {
                self.reads.borrow_mut().push((self.name, path.to_owned()));
            }
        }
        impl PmuDevice for Recording<'_> {
            fn name(&self) -> &str {
                self.record("name");
                self.name
            }
            fn type_id(&self) -> Option<u32> {
                self.record("type");
                Some(4)
            }
            fn event(&self, alias: &str) -> Option<String> {
                self.record(&format!("events/{alias}"));
                (alias == self.alias).then(|| self.value.to_owned())
            }
            fn format_terms(&self) -> Vec<String> {
                self.record("format");
                let mut terms = vec!["missing".to_owned(); MAX_FORMAT_TERMS + 1];
                terms[self.format_index] = "event".into();
                terms
            }
            fn format(&self, term: &str) -> Option<String> {
                self.record(&format!("format/{term}"));
                (term == "event").then(|| "config:0-7".into())
            }
        }

        let mut comparisons = 0;
        let reads = RefCell::new(Vec::new());
        for index in [0, MAX_FORMAT_TERMS - 1, MAX_FORMAT_TERMS] {
            for alias in [
                "slots",
                "stall_slot",
                "stall_slot_backend",
                "ase_spec",
                "sve_inst_spec",
            ] {
                for value in ["event=0", "event=0xff", "event=256", "unknown", "event=+"] {
                    let device = Recording {
                        reads: &reads,
                        name: "first",
                        alias,
                        value,
                        format_index: index,
                    };
                    let fallback = Recording {
                        name: "second",
                        alias: "slots",
                        value: "event=42",
                        format_index: 0,
                        ..device
                    };
                    let devices: &[&dyn PmuDevice] = &[&device, &fallback];
                    for event in HardwareEvent::ALL {
                        let expected = resolve_event_rust(event, devices);
                        let order = reads.take();
                        let actual = resolve_event(event, devices);
                        assert_eq!(actual, expected, "{event:?} {alias} {value} at {index}");
                        assert_eq!(reads.take(), order, "{event:?} {alias} {value} at {index}");
                        comparisons += 1;
                    }
                }
            }
        }
        println!("flip-gate differential differences=0 cases={comparisons}");
    }

    #[cfg(vesper_port)]
    #[test]
    fn table_replaces_duplicate_rows_only_after_successful_parse() {
        use crate::binding::{pmu_table_add, pmu_table_encode, pmu_table_new};
        let mut table = pmu_table_new();
        assert_eq!(pmu_table_add(&mut table, b"event", b"config:1-4"), 0);
        assert_eq!(pmu_table_add(&mut table, b"edge", b"config:5"), 0);
        for invalid in [
            "",
            "word:1",
            "config:x",
            "config:64",
            "config:0,1,2,3,4,5,6,7,8",
        ] {
            let error = pmu_table_add(&mut table, b"event", invalid.as_bytes());
            assert_ne!(error, 0);
            assert_eq!(format_error(error), parse_format(invalid).unwrap_err());
            assert_eq!(
                event_words(pmu_table_encode(&table, b"event=7,edge")),
                Ok((46, 0))
            );
        }
        assert_eq!(pmu_table_add(&mut table, b"event", b"config1:0,3-4"), 0);
        assert_eq!(
            event_words(pmu_table_encode(&table, b"event=7,edge")),
            Ok((32, 25))
        );
        assert!(event_words(pmu_table_encode(&table, b"event=8")).is_err());
    }

    #[cfg(vesper_port)]
    #[test]
    fn sysfs_event_words_match_rust() {
        let rows = [
            ("event", "config:0-7"),
            ("umask", "config:8-15"),
            ("edge", "config:18"),
            ("split", "config1:1-2,10-12,63"),
            ("full", "config1:0-63"),
        ];
        let mut table = crate::binding::pmu_table_new();
        for (name, spec) in rows {
            assert_eq!(
                crate::binding::pmu_table_add(&mut table, name.as_bytes(), spec.as_bytes()),
                0
            );
        }
        let formats: BTreeMap<_, _> = rows
            .into_iter()
            .map(|(name, spec)| (name.to_owned(), parse_format_rust(spec).unwrap()))
            .collect();
        let check = |text: &str| {
            assert_eq!(
                event_words(crate::binding::pmu_table_encode(&table, text.as_bytes())),
                encode_sysfs_event(text, &formats),
                "{text:?}"
            );
            assert_eq!(
                encoded_words(text, &formats),
                encode_sysfs_event(text, &formats),
                "{text:?}"
            );
        };
        for text in [
            "",
            " ",
            "edge",
            "edge,edge",
            "event=0x00,umask=0x81",
            "event=1,event=2",
            "event=0x+f",
            "event=0Xff",
            "edge=0,",
            ",edge",
            "edge=2",
            "event=+",
            "event=0x",
            "event=-1",
            "event=1=2",
            "missing",
            "unknown=bad",
            "edge,unknown",
            "edge,split=64",
            "full=18446744073709551615",
            "full=18446744073709551616",
            "full=0xffffffffffffffff",
            "full=0x10000000000000000",
            "\u{2003}event\u{85}=\u{a0}+12\u{3000},\tedge\r\n",
        ] {
            check(text);
        }
        for size in [
            MAX_SYSFS_EVENT_LEN - 1,
            MAX_SYSFS_EVENT_LEN,
            MAX_SYSFS_EVENT_LEN + 1,
        ] {
            let prefix = "event=";
            check(&format!("{prefix}{}", "0".repeat(size - prefix.len())));
        }
        const TWICE_BYTE_RANGE: usize = 2 * (u8::MAX as usize + 1);
        for value in 0..=TWICE_BYTE_RANGE {
            check(&format!("event={value},umask=0x{value:X},edge"));
            check(&format!("split=0x{value:x}"));
        }
    }

    #[test]
    fn events_port_matches_rust() {
        for event in HardwareEvent::ALL {
            assert_eq!(event.generic(), event.generic_rust(), "{event:?}");
        }
        let format_cases = [
            "config:0-7",
            "config:0-7,16-23",
            "config1:0-15,32",
            " config:18 ",
            "config:0-63",
            "config2:0-7",
            "config:7-0",
            "config:64",
            "config",
            "config:a",
            "config:0,1,2,3,4,5,6,7,8",
        ];
        for text in format_cases {
            let port_res = parse_format(text);
            let rust_res = parse_format_rust(text);
            assert_eq!(port_res.is_ok(), rust_res.is_ok(), "{text}");
            if let (Ok(p), Ok(r)) = (port_res, rust_res) {
                assert_eq!(p, r, "{text}");
                for v in [0u64, 1, 0x3c, 0xff, 0x100, 0x1234, u64::MAX] {
                    assert_eq!(
                        place(&p, v).is_ok(),
                        place_rust(&r, v).is_ok(),
                        "{text} v={v}"
                    );
                    if let (Ok(pw), Ok(rw)) = (place(&p, v), place_rust(&r, v)) {
                        assert_eq!(pw, rw, "{text} v={v}");
                    }
                }
            }
        }
    }

    #[cfg(vesper_port)]
    #[test]
    #[ignore = "manual release timing for sysfs resolution"]
    fn abba_sysfs_resolution() {
        use std::hint::black_box;
        const ROUNDS: usize = 30;
        const LOOKUPS: usize = 4096;
        type Resolver = fn(HardwareEvent, &[&dyn PmuDevice]) -> Result<EventEncoding, Unavailable>;
        let cases: [(HardwareEvent, &dyn PmuDevice); 3] = [
            (HardwareEvent::TmaSlots, &INTEL),
            (HardwareEvent::TmaBackendBoundSlots, &ARM),
            (HardwareEvent::SimdOperations, &ARM),
        ];
        for (event, device) in cases {
            let devices = [device];
            let expected = resolve_event_rust(event, &devices).unwrap();
            assert_eq!(resolve_event(event, &devices).unwrap(), expected);
            let time = |resolve: Resolver| {
                let start = std::time::Instant::now();
                for _ in 0..LOOKUPS {
                    black_box(resolve(black_box(event), black_box(&devices)).unwrap());
                }
                start.elapsed().as_nanos()
            };
            let mut ratios = [0.0; ROUNDS];
            let mut pairs = Vec::with_capacity(ROUNDS);
            for ratio in &mut ratios {
                let a = time(resolve_event_rust);
                let b = time(resolve_event);
                let b2 = time(resolve_event);
                let a2 = time(resolve_event_rust);
                let rust = a + a2;
                let vesper = b + b2;
                pairs.push(format!("{rust}:{vesper}"));
                *ratio = vesper as f64 / rust as f64;
            }
            println!("flip-gate pairs {} {}", event.name(), pairs.join(" "));
            ratios.sort_by(f64::total_cmp);
            eprintln!(
                "{event:?} Vesper/default median {:.3}x {ratios:?}",
                ratios[ROUNDS / 2]
            );
        }
    }

    #[cfg(vesper_port)]
    #[test]
    #[ignore = "ABBA speed benchmark; run with --ignored --nocapture"]
    fn abba_parse_format_and_place() {
        use std::hint::black_box;
        use std::time::Instant;

        const WARMUP_ITERS: usize = 200;
        const BENCH_ITERS: usize = 20_000;
        const ROUNDS: usize = 5;
        const INPUT: &str = "config:0-7,16-23";
        const VALUE: u64 = 0x1234;

        let run_port = |iters: usize| -> u64 {
            let mut acc = 0u64;
            for _ in 0..iters {
                if let Ok(spec) = parse_format(black_box(INPUT))
                    && let Ok(w) = place(&spec, black_box(VALUE))
                {
                    acc = acc.wrapping_add(w);
                }
            }
            acc
        };
        let run_rust = |iters: usize| -> u64 {
            let mut acc = 0u64;
            for _ in 0..iters {
                if let Ok(spec) = parse_format_rust(black_box(INPUT))
                    && let Ok(w) = place_rust(&spec, black_box(VALUE))
                {
                    acc = acc.wrapping_add(w);
                }
            }
            acc
        };

        black_box(run_port(WARMUP_ITERS));
        black_box(run_rust(WARMUP_ITERS));

        let mut ratios = Vec::with_capacity(ROUNDS);
        for _ in 0..ROUNDS {
            let t0 = Instant::now();
            black_box(run_port(BENCH_ITERS));
            let a1 = t0.elapsed().as_nanos() as f64;

            let t1 = Instant::now();
            black_box(run_rust(BENCH_ITERS));
            let b1 = t1.elapsed().as_nanos() as f64;

            let t2 = Instant::now();
            black_box(run_rust(BENCH_ITERS));
            let b2 = t2.elapsed().as_nanos() as f64;

            let t3 = Instant::now();
            black_box(run_port(BENCH_ITERS));
            let a2 = t3.elapsed().as_nanos() as f64;

            ratios.push((a1 + a2) / (b1 + b2));
        }
        ratios.sort_by(|x, y| x.total_cmp(y));
        let median = ratios[ROUNDS / 2];
        println!(
            "abba_parse_format_and_place: median={median:.3}x [{:.3}, {:.3}]",
            ratios[0],
            ratios[ROUNDS - 1]
        );
    }
}
