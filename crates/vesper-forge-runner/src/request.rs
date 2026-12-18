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
        fuel <= self.limits.fuel && peak <= self.limits.max_memory_bytes as u64
    }

    /// Bound data before hashing a component, copying names or resolving
    /// paths, even when constructing a quotation binding.
    pub(crate) fn validate_metadata(&self) -> Result<(), RequestError> {
        check_cap(
            "component_bytes",
            self.component.len() as u128,
            MAX_COMPONENT_BYTES as u128,
        )?;
        check_cap("input_count", self.inputs.len() as u128, MAX_INPUTS as u128)?;
        if self.entry.len() > MAX_ENTRY_BYTES
            || !crate::ported::binding::forge_entry_valid(&self.entry, MAX_ENTRY_BYTES as u64)
        {
            return Err(RequestError::BadEntry);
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
            .min(caps.transport.max_text_bytes) as u128;
        check_cap("argument_count", self.args.len() as u128, max_text)?;
        let text =
            self.entry.len() as u128 + self.args.iter().map(|s| s.len() as u128).sum::<u128>();
        check_cap("invocation_text_bytes", text, max_text)
    }

    /// Check limits and the sandbox's mount layout rules before snapshot or
    /// cache lookup, even for a request prepared by another runner.
    pub fn validate(&self, caps: &RunnerLimits) -> Result<(), RequestError> {
        self.preflight(caps)?;
        let out = guest_components(OUTPUT_GUEST_PATH).expect("constant is valid");
        let mut seen: Vec<(&str, Vec<&str>)> = Vec::new();
        for i in &self.inputs {
            let bad = |reason: &str| RequestError::Mount {
                guest_path: i.guest_path.clone(),
                reason: reason.to_owned(),
            };
            let parts = guest_components(&i.guest_path).map_err(bad)?;
            if is_prefix(&parts, &out) || is_prefix(&out, &parts) {
                return Err(bad("overlaps the output mount"));
            }
            for (other, other_parts) in &seen {
                if is_prefix(other_parts, &parts) || is_prefix(&parts, other_parts) {
                    return Err(bad(&format!("nests with {other}")));
                }
            }
            seen.push((&i.guest_path, parts));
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
        // A Duration's nanosecond count can exceed a machine word.
        check_cap(
            "wall_clock_backstop",
            l.wall_clock_backstop.as_nanos(),
            caps.max_wall_clock_backstop.as_nanos(),
        )?;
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

fn is_prefix(a: &[&str], b: &[&str]) -> bool {
    a.len() <= b.len() && a.iter().zip(b).all(|(x, y)| x == y)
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
