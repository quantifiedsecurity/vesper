//! What to execute: one macro component invocation with declared inputs,
//! deterministic settings and explicit budgets.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use vesper_loom_sandbox::{Determinism, OUTPUT_GUEST_PATH, ResourceLimits, StepKind};

use crate::record::{DIAGNOSTIC, HEADER, RecordLimits, SCOPE, STDIO_STREAMS, TEXT_SECTIONS, TOKEN};

/// Longest exported entry point name a request may name.
pub(crate) const MAX_ENTRY_BYTES: usize = 256;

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
            fuel: 2_000_000_000,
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

    /// Checks the request against the runner's caps. Mount layout and zero
    /// limits are additionally checked by the sandbox's own `StepConfig`
    /// validation, which the runner performs before any snapshot or cache
    /// lookup.
    pub fn validate(&self, caps: &RunnerLimits) -> Result<(), RequestError> {
        if !crate::ported::binding::forge_entry_valid(&self.entry, MAX_ENTRY_BYTES as u64) {
            return Err(RequestError::BadEntry);
        }
        // Mirrors the sandbox's own `StepConfig` layout rules so that a request
        // that could never run is rejected before a cache lookup, too.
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
        match crate::ported::binding::forge_request_limits_check(
            l.fuel == 0,
            l.max_memory_bytes == 0,
            l.max_instances == 0,
            l.wall_clock_backstop.is_zero(),
            t.max_tokens as u64,
            c.max_tokens as u64,
            t.max_text_bytes as u64,
            c.max_text_bytes as u64,
            t.max_scopes_per_token as u64,
            c.max_scopes_per_token as u64,
            t.max_total_scopes as u64,
            c.max_total_scopes as u64,
            t.max_diagnostics as u64,
            c.max_diagnostics as u64,
            l.max_memory_bytes as u64,
            caps.max_memory_bytes as u64,
            l.max_stdio_bytes as u64,
            caps.max_stdio_bytes as u64,
        ) {
            0 => {}
            1 => return Err(RequestError::ZeroLimit { field: "fuel" }),
            2 => {
                return Err(RequestError::ZeroLimit {
                    field: "max_memory_bytes",
                });
            }
            3 => {
                return Err(RequestError::ZeroLimit {
                    field: "max_instances",
                });
            }
            4 => {
                return Err(RequestError::ZeroLimit {
                    field: "wall_clock_backstop",
                });
            }
            5 => {
                return Err(RequestError::LimitAboveCap {
                    field: "transport.max_tokens",
                    value: t.max_tokens,
                    cap: c.max_tokens,
                });
            }
            6 => {
                return Err(RequestError::LimitAboveCap {
                    field: "transport.max_text_bytes",
                    value: t.max_text_bytes,
                    cap: c.max_text_bytes,
                });
            }
            7 => {
                return Err(RequestError::LimitAboveCap {
                    field: "transport.max_scopes_per_token",
                    value: t.max_scopes_per_token,
                    cap: c.max_scopes_per_token,
                });
            }
            8 => {
                return Err(RequestError::LimitAboveCap {
                    field: "transport.max_total_scopes",
                    value: t.max_total_scopes,
                    cap: c.max_total_scopes,
                });
            }
            9 => {
                return Err(RequestError::LimitAboveCap {
                    field: "transport.max_diagnostics",
                    value: t.max_diagnostics,
                    cap: c.max_diagnostics,
                });
            }
            10 => {
                return Err(RequestError::LimitAboveCap {
                    field: "max_memory_bytes",
                    value: l.max_memory_bytes,
                    cap: caps.max_memory_bytes,
                });
            }
            _ => {
                return Err(RequestError::LimitAboveCap {
                    field: "max_stdio_bytes",
                    value: l.max_stdio_bytes,
                    cap: caps.max_stdio_bytes,
                });
            }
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
}

impl Default for RunnerLimits {
    fn default() -> Self {
        Self {
            transport: vesper_loom_sandbox::TransportLimits {
                max_tokens: 1 << 16,
                max_text_bytes: 1 << 20,
                max_scopes_per_token: 64,
                max_total_scopes: 1 << 16,
                max_diagnostics: 256,
            },
            max_memory_bytes: 64 << 20,
            max_stdio_bytes: 64 << 10,
            max_record_bytes: 8 << 20,
        }
    }
}

/// A request the runner refuses before touching inputs or the cache.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RequestError {
    BadEntry,
    ZeroLimit {
        field: &'static str,
    },
    Mount {
        guest_path: String,
        reason: String,
    },
    LimitAboveCap {
        field: &'static str,
        value: usize,
        cap: usize,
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
