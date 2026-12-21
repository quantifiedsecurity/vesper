//! What to execute: one macro component invocation with declared inputs,
//! deterministic settings and explicit budgets.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use vesper_loom_sandbox::{Determinism, OUTPUT_GUEST_PATH, ResourceLimits, StepKind};

use crate::record::{DIAGNOSTIC, HEADER, RecordLimits, SCOPE, STDIO_STREAMS, TEXT_SECTIONS, TOKEN};

/// Longest exported entry point name a request may name.
pub(crate) const MAX_ENTRY_BYTES: usize = 256;
pub(crate) const MAX_COMPONENT_BYTES: usize = 16 << 20;
const MAX_INPUTS: usize = 32;
const MAX_INPUT_PATH_BYTES: usize = 4096;

/// The two macro step kinds. Build scripts are deliberately not
/// representable: they belong to `vesper-loom-build`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum MacroKind {
    ProcMacro,
    DeriveMacro,
}

impl MacroKind {
    pub fn step(self) -> StepKind {
        match self {
            MacroKind::ProcMacro => StepKind::ProcMacro,
            MacroKind::DeriveMacro => StepKind::DeriveMacro,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            MacroKind::ProcMacro => "proc-macro",
            MacroKind::DeriveMacro => "derive-macro",
        }
    }
}

/// A read-only host directory snapshotted into the CAS and mounted at
/// `guest_path`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct InputSpec {
    pub host_path: PathBuf,
    pub guest_path: String,
}

/// A host grant pairs the exact guest mount with a canonical directory.
/// Preserve non-Unicode paths losslessly in the local approval digest.
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub(crate) struct MountGrants(BTreeMap<String, BTreeSet<Vec<u8>>>);

impl MountGrants {
    pub fn capture(inputs: &[InputSpec]) -> std::io::Result<Self> {
        let mut mounts = Self::default();
        for input in inputs {
            let host = input.host_path.canonicalize()?;
            mounts
                .0
                .entry(input.guest_path.clone())
                .or_default()
                .insert(host.as_os_str().as_encoded_bytes().to_vec());
        }
        Ok(mounts)
    }

    pub fn permits(&self, guest: &str, host: &Path) -> bool {
        self.0
            .get(guest)
            .is_some_and(|paths| paths.contains(host.as_os_str().as_encoded_bytes()))
    }
}

/// One macro execution request. The token input comes from the hygiene
/// session at expansion time; everything else is here.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MacroRequest {
    /// Exact `wasm32-wasip2` component bytes.
    pub component: Vec<u8>,
    pub kind: MacroKind,
    /// Exported entry point name.
    pub entry: String,
    pub args: Vec<String>,
    pub inputs: Vec<InputSpec>,
    pub limits: ResourceLimits,
    pub determinism: Determinism,
}

impl MacroRequest {
    /// A request with conservative default budgets (see [`RunnerLimits`]).
    pub fn new(component: Vec<u8>, kind: MacroKind, entry: impl Into<String>) -> Self {
        let caps = RunnerLimits::default();
        let limits = ResourceLimits {
            transport: caps.transport,
            max_memory_bytes: caps.max_memory_bytes,
            fuel: caps.max_fuel,
            max_output_entries: 1,
            max_output_bytes: 0,
            max_stdio_bytes: caps.max_stdio_bytes,
            ..ResourceLimits::default()
        };
        Self {
            component,
            kind,
            entry: entry.into(),
            args: Vec::new(),
            inputs: Vec::new(),
            limits,
            determinism: Determinism::default(),
        }
    }

    pub fn with_args<I, S>(mut self, args: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.args = args.into_iter().map(Into::into).collect();
        self
    }

    pub fn with_input(
        mut self,
        host_path: impl Into<PathBuf>,
        guest_path: impl Into<String>,
    ) -> Self {
        self.inputs.push(InputSpec {
            host_path: host_path.into(),
            guest_path: guest_path.into(),
        });
        self
    }

    /// Bounds a stored record of this request must satisfy.
    pub(crate) fn record_limits(&self, caps: &RunnerLimits) -> RecordLimits {
        RecordLimits {
            transport: self.limits.transport,
            max_stdio_bytes: self.limits.max_stdio_bytes,
            max_record_bytes: caps.max_record_bytes,
        }
    }

    pub(crate) fn admits_metering(&self, fuel: u64, peak: u64) -> bool {
        crate::ported::binding::forge_admits_metering(
            fuel,
            self.limits.fuel,
            peak,
            self.limits.max_memory_bytes as u64,
        )
    }

    /// Bound data before hashing a component, copying names or resolving
    /// paths, even when constructing a quotation binding.
    pub(crate) fn validate_metadata(&self) -> Result<(), RequestError> {
        match crate::ported::binding::forge_metadata_check(
            self.component.len() as u64,
            MAX_COMPONENT_BYTES as u64,
            self.inputs.len() as u64,
            MAX_INPUTS as u64,
            &self.entry,
            MAX_ENTRY_BYTES as u64,
        ) {
            META_OK => {}
            META_ERR_COMPONENT_BYTES => {
                return Err(RequestError::LimitAboveCap {
                    field: "component_bytes",
                    value: self.component.len() as u128,
                    cap: MAX_COMPONENT_BYTES as u128,
                });
            }
            META_ERR_INPUT_COUNT => {
                return Err(RequestError::LimitAboveCap {
                    field: "input_count",
                    value: self.inputs.len() as u128,
                    cap: MAX_INPUTS as u128,
                });
            }
            _ => return Err(RequestError::BadEntry),
        }
        for i in &self.inputs {
            check_cap(
                "input_path_bytes",
                i.host_path.as_os_str().len().max(i.guest_path.len()) as u128,
                MAX_INPUT_PATH_BYTES as u128,
            )?;
        }
        Ok(())
    }

    /// Each argument occupies at least one slot even when empty. Bound
    /// both the slot count and the byte sum before cloning into an invocation.
    pub(crate) fn preflight(&self, caps: &RunnerLimits) -> Result<(), RequestError> {
        self.validate_metadata()?;
        let max_text = self
            .limits
            .transport
            .max_text_bytes
            .min(caps.transport.max_text_bytes);
        let arg_lens: Vec<u64> = self.args.iter().map(|s| s.len() as u64).collect();
        match crate::ported::binding::forge_preflight_text_sum(
            self.entry.len() as u64,
            &arg_lens,
            max_text as u64,
        ) {
            PREFLIGHT_OK => Ok(()),
            PREFLIGHT_ERR_ARG_COUNT => Err(RequestError::LimitAboveCap {
                field: "argument_count",
                value: self.args.len() as u128,
                cap: max_text as u128,
            }),
            _ => {
                let text = self.entry.len() as u128
                    + self.args.iter().map(|s| s.len() as u128).sum::<u128>();
                Err(RequestError::LimitAboveCap {
                    field: "invocation_text_bytes",
                    value: text,
                    cap: max_text as u128,
                })
            }
        }
    }

    /// Check limits and the sandbox's mount layout rules before snapshot or
    /// cache lookup, even for a request prepared by another runner.
    pub fn validate(&self, caps: &RunnerLimits) -> Result<(), RequestError> {
        self.preflight(caps)?;
        let mut seen: Vec<&str> = Vec::new();
        for i in &self.inputs {
            let bad = |reason: &str| RequestError::Mount {
                guest_path: i.guest_path.clone(),
                reason: reason.to_owned(),
            };
            guest_components(&i.guest_path).map_err(bad)?;
            if crate::ported::binding::forge_mount_overlaps(&i.guest_path, OUTPUT_GUEST_PATH) {
                return Err(bad("overlaps the output mount"));
            }
            for other in &seen {
                if crate::ported::binding::forge_mount_overlaps(other, &i.guest_path) {
                    return Err(bad(&format!("nests with {other}")));
                }
            }
            seen.push(&i.guest_path);
        }
        let l = &self.limits;
        let t = &l.transport;
        let c = &caps.transport;
        let transport = [
            (
                "transport.max_tokens",
                t.max_tokens as u64,
                c.max_tokens as u64,
            ),
            (
                "transport.max_text_bytes",
                t.max_text_bytes as u64,
                c.max_text_bytes as u64,
            ),
            (
                "transport.max_scopes_per_token",
                t.max_scopes_per_token as u64,
                c.max_scopes_per_token as u64,
            ),
            (
                "transport.max_total_scopes",
                t.max_total_scopes as u64,
                c.max_total_scopes as u64,
            ),
            (
                "transport.max_diagnostics",
                t.max_diagnostics as u64,
                c.max_diagnostics as u64,
            ),
            (
                "max_memory_bytes",
                l.max_memory_bytes as u64,
                caps.max_memory_bytes as u64,
            ),
            (
                "max_stdio_bytes",
                l.max_stdio_bytes as u64,
                caps.max_stdio_bytes as u64,
            ),
        ];
        let execution = [
            ("fuel", l.fuel, caps.max_fuel),
            (
                "max_table_elements",
                l.max_table_elements as u64,
                caps.max_table_elements as u64,
            ),
            (
                "max_instances",
                l.max_instances as u64,
                caps.max_instances as u64,
            ),
            (
                "max_memories",
                l.max_memories as u64,
                caps.max_memories as u64,
            ),
            ("max_tables", l.max_tables as u64, caps.max_tables as u64),
            (
                "max_output_entries",
                l.max_output_entries as u64,
                caps.max_output_entries as u64,
            ),
            (
                "max_output_bytes",
                l.max_output_bytes,
                caps.max_output_bytes,
            ),
        ];
        check_limits(l, &transport)?;
        check_limits(l, &execution)?;
        if !crate::ported::binding::forge_wall_clock_backstop_ok(
            l.wall_clock_backstop.as_secs(),
            u64::from(l.wall_clock_backstop.subsec_nanos()),
            caps.max_wall_clock_backstop.as_secs(),
            u64::from(caps.max_wall_clock_backstop.subsec_nanos()),
        ) {
            return Err(RequestError::LimitAboveCap {
                field: "wall_clock_backstop",
                value: l.wall_clock_backstop.as_nanos(),
                cap: caps.max_wall_clock_backstop.as_nanos(),
            });
        }
        // Even at the caps, a maximal record must stay storable.
        let worst = worst_case_record(&self.record_limits(caps));
        if worst.is_none_or(|w| w > caps.max_record_bytes) {
            return Err(RequestError::RecordBoundTooLarge {
                worst_case: worst,
                cap: caps.max_record_bytes,
            });
        }
        Ok(())
    }
}

const META_OK: u8 = 0;
const META_ERR_COMPONENT_BYTES: u8 = 1;
const META_ERR_INPUT_COUNT: u8 = 2;
const PREFLIGHT_OK: u8 = 0;
const PREFLIGHT_ERR_ARG_COUNT: u8 = 1;
const LIMITS_PER_CHECK: usize = 7;
const ZERO_FIELDS: [&str; 4] = [
    "fuel",
    "max_memory_bytes",
    "max_instances",
    "wall_clock_backstop",
];
const ACCEPTED: u8 = 0;

fn check_limits(
    limits: &ResourceLimits,
    fields: &[(&'static str, u64, u64); LIMITS_PER_CHECK],
) -> Result<(), RequestError> {
    let [a, b, c, d, e, f, g] = *fields;
    let code = crate::ported::binding::forge_request_limits_check(
        limits.fuel == 0,
        limits.max_memory_bytes == 0,
        limits.max_instances == 0,
        limits.wall_clock_backstop.is_zero(),
        a.1,
        a.2,
        b.1,
        b.2,
        c.1,
        c.2,
        d.1,
        d.2,
        e.1,
        e.2,
        f.1,
        f.2,
        g.1,
        g.2,
    );
    if code == ACCEPTED {
        return Ok(());
    }
    let index = usize::from(code) - 1;
    if let Some(&field) = ZERO_FIELDS.get(index) {
        return Err(RequestError::ZeroLimit { field });
    }
    let Some(&(field, value, cap)) = fields.get(index - ZERO_FIELDS.len()) else {
        return Err(RequestError::InvalidLimitCode(code));
    };
    Err(RequestError::LimitAboveCap {
        field,
        value: value.into(),
        cap: cap.into(),
    })
}

fn check_cap(field: &'static str, value: u128, cap: u128) -> Result<(), RequestError> {
    if value > cap {
        return Err(RequestError::LimitAboveCap { field, value, cap });
    }
    Ok(())
}

fn guest_components(path: &str) -> Result<Vec<&str>, &'static str> {
    match crate::ported::binding::forge_guest_path_ok(path) {
        0 => Ok(path[1..].split('/').collect()),
        1 => Err("not absolute"),
        2 => Err("is the root"),
        _ => Err("not normalized"),
    }
}

fn worst_case_record(l: &RecordLimits) -> Option<usize> {
    let t = &l.transport;
    let mut out = [0u64; 1];
    if crate::ported::binding::forge_worst_case_record(
        HEADER as u64,
        TOKEN as u64,
        DIAGNOSTIC as u64,
        SCOPE as u64,
        TEXT_SECTIONS as u64,
        STDIO_STREAMS as u64,
        t.max_tokens as u64,
        t.max_diagnostics as u64,
        t.max_total_scopes as u64,
        t.max_text_bytes as u64,
        l.max_stdio_bytes as u64,
        &mut out,
    ) {
        usize::try_from(out[0]).ok()
    } else {
        None
    }
}

/// Upper bounds a runner accepts for any request. They bound host
/// allocation: Wasmtime's canonical-ABI lifting of the packed result is
/// bounded by guest linear memory (`max_memory_bytes`), the sandbox then
/// checks the transport limits before allocating any per-token value, and
/// stored records are bounded by `max_record_bytes`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunnerLimits {
    pub transport: vesper_loom_sandbox::TransportLimits,
    pub max_memory_bytes: usize,
    pub max_stdio_bytes: usize,
    pub max_record_bytes: usize,
    pub max_fuel: u64,
    pub max_table_elements: usize,
    pub max_instances: usize,
    pub max_memories: usize,
    pub max_tables: usize,
    pub max_output_bytes: u64,
    pub max_output_entries: usize,
    pub max_wall_clock_backstop: Duration,
}

impl Default for RunnerLimits {
    fn default() -> Self {
        let sandbox = ResourceLimits::default();
        Self {
            transport: vesper_loom_sandbox::TransportLimits {
                max_tokens: 1 << 16,
                max_text_bytes: 1 << 20,
                max_scopes_per_token: 64,
                max_total_scopes: 1 << 16,
                max_diagnostics: 256,
            },
            max_memory_bytes: sandbox.max_memory_bytes,
            max_stdio_bytes: sandbox.max_stdio_bytes,
            max_record_bytes: 8 << 20,
            max_fuel: 2_000_000_000,
            max_table_elements: sandbox.max_table_elements,
            max_instances: sandbox.max_instances,
            max_memories: sandbox.max_memories,
            max_tables: sandbox.max_tables,
            max_output_bytes: sandbox.max_output_bytes,
            max_output_entries: sandbox.max_output_entries,
            max_wall_clock_backstop: sandbox.wall_clock_backstop,
        }
    }
}

/// A request the runner refuses before touching inputs or the cache.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RequestError {
    BadEntry,
    InvalidLimitCode(u8),
    ZeroLimit {
        field: &'static str,
    },
    Mount {
        guest_path: String,
        reason: String,
    },
    LimitAboveCap {
        field: &'static str,
        /// Wall clock values use nanoseconds.
        value: u128,
        cap: u128,
    },
    RecordBoundTooLarge {
        worst_case: Option<usize>,
        cap: usize,
    },
    /// An input overlaps the store or scratch area.
    LayoutOverlap {
        input: PathBuf,
        area: PathBuf,
    },
}

impl std::fmt::Display for RequestError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}

#[cfg(test)]
mod port_differential {
    use super::*;
    use crate::record::{DIAGNOSTIC, HEADER, SCOPE, STDIO_STREAMS, TEXT_SECTIONS, TOKEN};

    fn entry_valid_ref(entry: &str) -> bool {
        !entry.is_empty() && entry.len() <= MAX_ENTRY_BYTES && !entry.chars().any(char::is_control)
    }

    fn worst_case_record_ref(
        max_tokens: usize,
        max_diagnostics: usize,
        max_total_scopes: usize,
        max_text_bytes: usize,
        max_stdio_bytes: usize,
    ) -> Option<usize> {
        HEADER
            .checked_add(max_tokens.checked_mul(TOKEN)?)?
            .checked_add(max_diagnostics.checked_mul(DIAGNOSTIC)?)?
            .checked_add(max_total_scopes.checked_mul(SCOPE)?)?
            .checked_add(max_text_bytes.checked_mul(TEXT_SECTIONS)?)?
            .checked_add(max_stdio_bytes.checked_mul(STDIO_STREAMS)?)
    }

    #[test]
    fn vesper_forge_runner_matches_rust_reference() {
        let entries = [
            "",
            "expand",
            "derive_builder_entry",
            "bad\x00entry",
            "bad\x7fentry",
            "bad\u{0080}entry",
            "bad\u{009f}entry",
            "ok\u{00a0}entry",
            &"a".repeat(MAX_ENTRY_BYTES),
            &"a".repeat(MAX_ENTRY_BYTES + 1),
        ];
        for e in entries {
            assert_eq!(
                crate::ported::binding::forge_entry_valid(e, MAX_ENTRY_BYTES as u64),
                entry_valid_ref(e),
                "entry_valid mismatch for {e:?}"
            );
        }

        let cases = [
            (0usize, 0usize, 0usize, 0usize, 0usize),
            (1 << 16, 256, 1 << 16, 1 << 20, 64 << 10),
            (usize::MAX, 1, 1, 1, 1),
            (1, usize::MAX, 1, 1, 1),
        ];
        for (mt, md, ms, mtx, msd) in cases {
            let mut out = [0u64; 1];
            let ok = crate::ported::binding::forge_worst_case_record(
                HEADER as u64,
                TOKEN as u64,
                DIAGNOSTIC as u64,
                SCOPE as u64,
                TEXT_SECTIONS as u64,
                STDIO_STREAMS as u64,
                mt as u64,
                md as u64,
                ms as u64,
                mtx as u64,
                msd as u64,
                &mut out,
            );
            let got = if ok {
                usize::try_from(out[0]).ok()
            } else {
                None
            };
            assert_eq!(got, worst_case_record_ref(mt, md, ms, mtx, msd));
        }

        for (b, n, cap) in [
            (0u64, 0u64, 0u64),
            (100, 10, 420),
            (100, 10, 419),
            (u64::MAX / 4 + 1, 0, u64::MAX),
            (u64::MAX / 4, 2, u64::MAX),
        ] {
            let expected = (b as usize)
                .checked_mul(4)
                .and_then(|bw| {
                    (n as usize)
                        .checked_mul(2)
                        .and_then(|nw| bw.checked_add(nw))
                })
                .map_or(1u8, |t| if t > cap as usize { 2 } else { 0 });
            assert_eq!(
                crate::ported::binding::forge_quote_preflight_work(b, n, cap),
                expected
            );
        }

        for (len, max_inv, max_work) in [
            (0u64, 0u64, 0u64),
            (10, 10, 30),
            (11, 10, 100),
            (10, 10, 29),
            (u64::MAX / 3 + 1, u64::MAX, u64::MAX),
        ] {
            let expected = if len > max_inv {
                1u8
            } else if len.checked_mul(3).is_none_or(|w| w > max_work) {
                2u8
            } else {
                0u8
            };
            assert_eq!(
                crate::ported::binding::forge_quote_invocation_budget_ok(len, max_inv, max_work),
                expected
            );
        }

        for (path, expected_err) in [
            ("/in", None),
            ("/in/a/b.c", None),
            ("/in/..a/.b", None),
            ("", Some("not absolute")),
            ("in", Some("not absolute")),
            ("/", Some("is the root")),
            ("/in/", Some("not normalized")),
            ("/in//a", Some("not normalized")),
            ("/in/./a", Some("not normalized")),
            ("/in/../a", Some("not normalized")),
            ("/.", Some("not normalized")),
            ("/..", Some("not normalized")),
            ("/in\\a", Some("not normalized")),
            ("/in\0a", Some("not normalized")),
        ] {
            let got = guest_components(path).err();
            assert_eq!(got, expected_err, "guest_components mismatch for {path:?}");
        }

        assert_eq!(
            crate::ported::binding::forge_record_encoded_len(
                HEADER as u64,
                TOKEN as u64,
                DIAGNOSTIC as u64,
                SCOPE as u64,
                3,
                2,
                5,
                40,
                12,
                8,
            ) as usize,
            HEADER + 3 * TOKEN + 2 * DIAGNOSTIC + 5 * SCOPE + 40 + 12 + 8
        );
    }

    #[test]
    fn slice_f1_validation_matches_rust_reference() {
        fn is_prefix_ref(a: &str, b: &str) -> bool {
            if a.is_empty() || b.is_empty() {
                return false;
            }
            let ap: Vec<&str> = a[1..].split('/').collect();
            let bp: Vec<&str> = b[1..].split('/').collect();
            if a == "/" {
                return b.starts_with('/');
            }
            ap.len() <= bp.len() && ap.iter().zip(&bp).all(|(x, y)| x == y)
        }

        let pairs = [
            ("/in", "/in"),
            ("/in", "/in/sub"),
            ("/in/sub", "/in"),
            ("/in", "/input"),
            ("/a/b", "/a/c"),
            ("/out", "/out/x"),
            ("/out", "/output"),
            ("/", "/in"),
            ("", "/in"),
            ("/in", ""),
        ];
        for (a, b) in pairs {
            assert_eq!(
                crate::ported::binding::forge_mount_prefix(a, b),
                is_prefix_ref(a, b),
                "mount_prefix mismatch for ({a:?}, {b:?})"
            );
            assert_eq!(
                crate::ported::binding::forge_mount_overlaps(a, b),
                is_prefix_ref(a, b) || is_prefix_ref(b, a),
                "mount_overlaps mismatch for ({a:?}, {b:?})"
            );
        }

        for (fuel, max_fuel, peak, max_mem) in [
            (0, 0, 0, 0),
            (10, 10, 20, 20),
            (11, 10, 20, 20),
            (10, 10, 21, 20),
            (u64::MAX, u64::MAX, u64::MAX, u64::MAX),
        ] {
            assert_eq!(
                crate::ported::binding::forge_admits_metering(fuel, max_fuel, peak, max_mem),
                fuel <= max_fuel && peak <= max_mem
            );
        }

        for (s, ns, cs, cns) in [
            (0, 0, 0, 0),
            (1, 0, 1, 0),
            (1, 500, 1, 499),
            (1, 499, 1, 500),
            (2, 0, 1, 999_999_999),
            (1, 999_999_999, 2, 0),
            (u64::MAX, 0, u64::MAX, 1),
        ] {
            assert_eq!(
                crate::ported::binding::forge_wall_clock_backstop_ok(s, ns, cs, cns),
                (s, ns) <= (cs, cns)
            );
        }

        for (comp, inputs, entry, expected) in [
            (10u64, 0u64, "expand", META_OK),
            (
                MAX_COMPONENT_BYTES as u64 + 1,
                0,
                "expand",
                META_ERR_COMPONENT_BYTES,
            ),
            (10, MAX_INPUTS as u64 + 1, "expand", META_ERR_INPUT_COUNT),
            (10, 0, "", 3u8),
            (10, 0, "bad\x00entry", 3u8),
        ] {
            assert_eq!(
                crate::ported::binding::forge_metadata_check(
                    comp,
                    MAX_COMPONENT_BYTES as u64,
                    inputs,
                    MAX_INPUTS as u64,
                    entry,
                    MAX_ENTRY_BYTES as u64,
                ),
                expected
            );
        }

        for (entry_len, args, max_text, expected) in [
            (4u64, vec![], 4u64, PREFLIGHT_OK),
            (4, vec![1, 2, 3], 10, PREFLIGHT_OK),
            (4, vec![1, 2, 4], 10, 2u8),
            (0, vec![0, 0, 0], 2, PREFLIGHT_ERR_ARG_COUNT),
            (u64::MAX, vec![1], u64::MAX, 2u8),
            (1, vec![u64::MAX], u64::MAX, 2u8),
        ] {
            assert_eq!(
                crate::ported::binding::forge_preflight_text_sum(entry_len, &args, max_text),
                expected
            );
        }

        for ids in [
            vec![],
            vec![42u64],
            vec![1, 2, 3, 4],
            vec![1, 2, 1, 3, 2],
            vec![10, 20, 30, 30],
            vec![u64::MAX, 0, u64::MAX],
        ] {
            let mut seen = BTreeSet::new();
            let expected_dup = ids.iter().position(|id| !seen.insert(*id));
            let mut dup = [99u64; 1];
            let unique = crate::ported::binding::forge_ids_unique(&ids, &mut dup);
            assert_eq!(unique, expected_dup.is_none());
            if let Some(idx) = expected_dup {
                assert_eq!(dup[0] as usize, idx);
            }
        }
    }

    #[test]
    fn slice_f2_codecs_match_rust_reference() {
        // VFQI header, string, slot header, and token byte-for-byte check.
        let mut buf = vec![0u8; 64];
        let mut expected = Vec::new();
        expected.extend_from_slice(b"VFQI");
        expected.extend_from_slice(&1u32.to_le_bytes());
        expected.push(1);
        expected.extend_from_slice(&2u32.to_le_bytes());
        expected.extend_from_slice(&3u32.to_le_bytes());
        expected.extend_from_slice(&4u32.to_le_bytes());
        expected.extend_from_slice(b"main");
        expected.push(0);
        expected.extend_from_slice(&1u32.to_le_bytes());
        expected.push(0);
        expected.push(0);
        expected.push(1);
        expected.extend_from_slice(&7u32.to_le_bytes());
        expected.extend_from_slice(&8u32.to_le_bytes());
        expected.extend_from_slice(&9u32.to_le_bytes());
        expected.extend_from_slice(&2u32.to_le_bytes());
        expected.extend_from_slice(b"hi");

        let mut at = crate::ported::binding::forge_vfqi_write_header(1, 2, 3, &mut buf);
        assert_eq!(at, 17);
        at = crate::ported::binding::forge_vfqi_write_string("main", at, &mut buf);
        at = crate::ported::binding::forge_vfqi_write_slot_header(0, 1, at, &mut buf);
        at =
            crate::ported::binding::forge_vfqi_write_token(0, 0, true, 7, 8, 9, "hi", at, &mut buf);
        assert_eq!(&buf[..at as usize], expected.as_slice());

        // Hostile VFQI inputs return 0 cleanly.
        assert_eq!(
            crate::ported::binding::forge_vfqi_write_header(9, 0, 0, &mut buf),
            0
        );
        assert_eq!(
            crate::ported::binding::forge_vfqi_write_slot_header(1, 0, 0, &mut buf),
            0
        );
        assert_eq!(
            crate::ported::binding::forge_vfqi_write_token(0, 1, false, 0, 0, 0, "x", 0, &mut buf),
            0
        );

        // VFRX header write/check round-trip and hostile truncation/bad-magic/schema.
        let key = [0xABu8; crate::wire::KEY_BYTES];
        let mut hdr = vec![0u8; HEADER];
        assert!(crate::ported::binding::forge_vfrx_write_header(
            &key, 42, 4096, 0, 0, 0, 0, 0, 0, &mut hdr
        ));
        let mut counts = [0u64; 8];
        assert_eq!(
            crate::ported::binding::forge_vfrx_check_header(
                &hdr,
                4096,
                8,
                2,
                4,
                64,
                16,
                &mut counts
            ),
            0
        );
        assert_eq!(counts[0], 42);
        assert_eq!(counts[1], 4096);
        assert_eq!(&counts[2..], &[0, 0, 0, 0, 0, 0]);
        assert_eq!(
            crate::ported::binding::forge_vfrx_check_header(
                &hdr[..10],
                4096,
                8,
                2,
                4,
                64,
                16,
                &mut counts
            ),
            2
        );
        let mut bad_magic = hdr.clone();
        bad_magic[0] ^= 0xFF;
        assert_eq!(
            crate::ported::binding::forge_vfrx_check_header(
                &bad_magic,
                4096,
                8,
                2,
                4,
                64,
                16,
                &mut counts
            ),
            3
        );
        let mut bad_schema = hdr.clone();
        bad_schema[4..8].copy_from_slice(&99u32.to_le_bytes());
        assert_eq!(
            crate::ported::binding::forge_vfrx_check_header(
                &bad_schema,
                4096,
                8,
                2,
                4,
                64,
                16,
                &mut counts
            ),
            4
        );
        assert_eq!(counts[0], 99);

        // VFRQ header write/check and optional span/claim checks.
        let mut qhdr = vec![0u8; 72];
        assert!(crate::ported::binding::forge_vfrq_write_header(
            &key, 7, 1024, 0, 0, 0, 0, &mut qhdr
        ));
        let mut qcounts = [0u64; 6];
        assert_eq!(
            crate::ported::binding::forge_vfrq_check_header(
                &qhdr,
                4096,
                8,
                2,
                16,
                10_000,
                &mut qcounts
            ),
            0
        );
        assert_eq!(qcounts[0], 7);
        assert_eq!(qcounts[1], 1024);

        let absent_span = [0u8; 13];
        let mut noncanon_span = [0u8; 13];
        noncanon_span[12] = 1;
        let mut bad_flag_span = [2u8; 13];
        bad_flag_span[1..].fill(0);
        assert_eq!(
            crate::ported::binding::forge_vfrq_check_optional_span(&absent_span, 0),
            0
        );
        assert_eq!(
            crate::ported::binding::forge_vfrq_check_optional_span(&noncanon_span, 0),
            2
        );
        assert_eq!(
            crate::ported::binding::forge_vfrq_check_optional_span(&bad_flag_span, 0),
            1
        );
        assert_eq!(
            crate::ported::binding::forge_vfrq_check_optional_span(&absent_span[..5], 0),
            3
        );

        let absent_claim = [0u8; 9];
        let mut noncanon_claim = [0u8; 9];
        noncanon_claim[8] = 1;
        assert_eq!(
            crate::ported::binding::forge_vfrq_check_optional_claim(&absent_claim, 0),
            0
        );
        assert_eq!(
            crate::ported::binding::forge_vfrq_check_optional_claim(&noncanon_claim, 0),
            2
        );
    }

    #[test]
    #[ignore]
    fn abba_forge_runner_pure_logic() {
        use std::hint::black_box;
        use std::time::Instant;

        let caps = RunnerLimits::default();
        let entry = "derive_macro_entry";
        let iters = 200_000usize;
        let mut rust_ns = Vec::with_capacity(5);
        let mut vesper_ns = Vec::with_capacity(5);
        for round in 0..5 {
            let mut out = [0u64; 1];
            let rust_first = round % 2 == 0;
            let run_rust = || {
                let t0 = Instant::now();
                let mut acc = 0usize;
                for i in 0..iters {
                    let ok = entry_valid_ref(black_box(entry));
                    let w = worst_case_record_ref(
                        black_box(caps.transport.max_tokens + (i & 7)),
                        black_box(caps.transport.max_diagnostics),
                        black_box(caps.transport.max_total_scopes),
                        black_box(caps.transport.max_text_bytes),
                        black_box(caps.max_stdio_bytes),
                    )
                    .unwrap_or(0);
                    acc ^= (ok as usize) ^ w;
                }
                black_box(acc);
                t0.elapsed().as_nanos()
            };
            let mut run_vesper = || {
                let t0 = Instant::now();
                let mut acc = 0u64;
                for i in 0..iters {
                    let ok = crate::ported::binding::forge_entry_valid(
                        black_box(entry),
                        MAX_ENTRY_BYTES as u64,
                    );
                    let w_ok = crate::ported::binding::forge_worst_case_record(
                        HEADER as u64,
                        TOKEN as u64,
                        DIAGNOSTIC as u64,
                        SCOPE as u64,
                        TEXT_SECTIONS as u64,
                        STDIO_STREAMS as u64,
                        black_box((caps.transport.max_tokens + (i & 7)) as u64),
                        black_box(caps.transport.max_diagnostics as u64),
                        black_box(caps.transport.max_total_scopes as u64),
                        black_box(caps.transport.max_text_bytes as u64),
                        black_box(caps.max_stdio_bytes as u64),
                        &mut out,
                    );
                    acc ^= (ok as u64) ^ (w_ok as u64) ^ out[0];
                }
                black_box(acc);
                t0.elapsed().as_nanos()
            };
            if rust_first {
                rust_ns.push(run_rust());
                vesper_ns.push(run_vesper());
            } else {
                vesper_ns.push(run_vesper());
                rust_ns.push(run_rust());
            }
        }
        rust_ns.sort_unstable();
        vesper_ns.sort_unstable();
        let r_med = rust_ns[2] as f64;
        let v_med = vesper_ns[2] as f64;
        eprintln!(
            "abba_forge_runner_pure_logic: vesper={:.2}ms rust={:.2}ms ratio={:.3}x",
            v_med / 1e6,
            r_med / 1e6,
            v_med / r_med
        );
    }
}
