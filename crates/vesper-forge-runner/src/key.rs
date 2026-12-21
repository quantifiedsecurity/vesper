//! The execution key: a `vesper-loom-cas` [`DerivationInputs`] binding
//! everything that can change what a macro component observably returns.
//!
//! ```text
//! output_domain   = Artifact
//! builder         = "vesper-forge-runner"
//! builder_version = "<crate version>"
//! options:
//!   vfr.key-schema / vfr.step / vfr.network
//!   host.*, sandbox.*, vfr.record-schema       (HostIdentity)
//!   determinism.{wall-clock-ns,monotonic-ns,random-seed}
//!   limits.{fuel,...,wall-clock-backstop-ns}
//!   limits.transport.{max-tokens,...}
//! inputs:
//!   component          Artifact blob of the exact component bytes
//!   invocation         Source blob of the canonical invocation JSON
//!                      (step kind, entry, args, input token text/kinds/spans)
//!   mount:<guest path> Source tree of each input snapshot
//! ```
//!
//! Nothing about approval is in the key: registry, environments, graph,
//! policies, ceilings and component bindings are rechecked by every session.

use vesper_loom_cas::{DerivationInputs, Domain, ObjectId};
use vesper_loom_sandbox::{Determinism, Invocation, ResourceLimits, TransportLimits};

use crate::identity::HostIdentity;
use crate::request::MacroRequest;

pub const KEY_SCHEMA_VERSION: u32 = 1;
pub const RUNNER_NAME: &str = "vesper-forge-runner";

/// Derivation input naming the exact component bytes.
pub(crate) const COMPONENT_INPUT: &str = "component";
/// Derivation input naming the canonical flat invocation.
#[cfg(any(not(vesper_port), test))]
const INVOCATION_INPUT: &str = "invocation";
/// Prefix of the derivation input naming each input snapshot, followed by
/// its guest path.
pub(crate) const MOUNT_INPUT_PREFIX: &str = "mount:";

/// Canonical bytes of an invocation: `serde_json` emits fields in
/// declaration order and sequences in order, and the transport definition
/// is bound through the executable digest.
pub fn canonical_invocation(invocation: &Invocation) -> Vec<u8> {
    serde_json::to_vec(invocation).expect("invocation serialization is infallible")
}

#[cfg(not(vesper_port))]
pub(crate) fn derivation_inputs(
    request: &MacroRequest,
    identity: &HostIdentity,
    component: ObjectId,
    invocation: ObjectId,
    mounts: &[(String, ObjectId)],
) -> DerivationInputs {
    let mut d = DerivationInputs::new(Domain::Artifact, RUNNER_NAME, &identity.runner_version);
    let mut opt = |k: &str, v: String| {
        d.options.insert(k.to_owned(), v);
    };
    opt("vfr.key-schema", KEY_SCHEMA_VERSION.to_string());
    opt("vfr.step", request.kind.as_str().into());
    opt("vfr.network", "denied".into());
    for (k, v) in identity.key_options() {
        opt(k, v);
    }
    for (k, v) in determinism_options(&request.determinism) {
        opt(&k, v);
    }
    for (k, v) in limit_options(&request.limits) {
        opt(&k, v);
    }
    d = d
        .with_input(COMPONENT_INPUT, component)
        .with_input(INVOCATION_INPUT, invocation);
    for (guest, tree) in mounts {
        d = d.with_input(format!("{MOUNT_INPUT_PREFIX}{guest}"), *tree);
    }
    d
}

#[cfg(vesper_port)]
pub(crate) fn derivation_inputs(
    request: &MacroRequest,
    identity: &HostIdentity,
    component: ObjectId,
    invocation: ObjectId,
    mounts: &[(String, ObjectId)],
) -> DerivationInputs {
    let runner = port_runner_name();
    let mut d = DerivationInputs::new(Domain::Artifact, &runner, &identity.runner_version);
    let mut opt = |k: &str, v: String| {
        d.options.insert(k.to_owned(), v);
    };
    opt(
        &port_base_option_key(BASE_OPT_KEY_SCHEMA),
        port_format_u64(KEY_SCHEMA_VERSION as u64),
    );
    opt(
        &port_base_option_key(BASE_OPT_STEP),
        request.kind.as_str().into(),
    );
    opt(
        &port_base_option_key(BASE_OPT_NETWORK),
        port_network_denied_value(),
    );
    for (k, v) in identity.key_options() {
        opt(k, v);
    }
    for (k, v) in determinism_options(&request.determinism) {
        opt(&k, v);
    }
    for (k, v) in limit_options(&request.limits) {
        opt(&k, v);
    }
    d = d
        .with_input(port_input_name(INPUT_COMPONENT), component)
        .with_input(port_input_name(INPUT_INVOCATION), invocation);
    for (guest, tree) in mounts {
        d = d.with_input(port_format_mount_input(guest), *tree);
    }
    d
}

// No `..` in these destructurings: a new sandbox setting fails to compile
// until it is bound into the key.

#[cfg(vesper_port)]
const MAX_KEY_BYTES: usize = 64;
#[cfg(vesper_port)]
const MAX_DECIMAL_BYTES: usize = 40;
#[cfg(vesper_port)]
const WORD_BITS: u32 = 64;

#[cfg(vesper_port)]
fn port_format_u64(val: u64) -> String {
    let mut buf = [0u8; MAX_DECIMAL_BYTES];
    let len = crate::ported::binding::forge_format_u64_decimal(val, &mut buf) as usize;
    debug_assert!(len > 0 && len <= MAX_DECIMAL_BYTES);
    String::from_utf8(buf[..len].to_vec()).expect("Vesper decimal output is ASCII")
}

#[cfg(vesper_port)]
fn port_format_u128(val: u128) -> String {
    let mut buf = [0u8; MAX_DECIMAL_BYTES];
    let hi = (val >> WORD_BITS) as u64;
    let lo = val as u64;
    let len = crate::ported::binding::forge_format_u128_decimal(hi, lo, &mut buf) as usize;
    debug_assert!(len > 0 && len <= MAX_DECIMAL_BYTES);
    String::from_utf8(buf[..len].to_vec()).expect("Vesper decimal output is ASCII")
}

#[cfg(vesper_port)]
fn port_determinism_key(index: u8) -> String {
    let mut buf = [0u8; MAX_KEY_BYTES];
    let len = crate::ported::binding::forge_determinism_option_key(index, &mut buf) as usize;
    debug_assert!(len > 0 && len <= MAX_KEY_BYTES);
    String::from_utf8(buf[..len].to_vec()).expect("Vesper key output is ASCII")
}

#[cfg(vesper_port)]
fn port_limit_key(index: u8) -> String {
    let mut buf = [0u8; MAX_KEY_BYTES];
    let len = crate::ported::binding::forge_limit_option_key(index, &mut buf) as usize;
    debug_assert!(len > 0 && len <= MAX_KEY_BYTES);
    String::from_utf8(buf[..len].to_vec()).expect("Vesper key output is ASCII")
}

#[cfg(vesper_port)]
const DET_OPT_WALL_CLOCK: u8 = 0;
#[cfg(vesper_port)]
const DET_OPT_MONOTONIC: u8 = 1;
#[cfg(vesper_port)]
const DET_OPT_RANDOM_SEED: u8 = 2;

#[cfg(vesper_port)]
const LIMIT_OPT_FUEL: u8 = 0;
#[cfg(vesper_port)]
const LIMIT_OPT_MAX_MEMORY_BYTES: u8 = 1;
#[cfg(vesper_port)]
const LIMIT_OPT_MAX_TABLE_ELEMENTS: u8 = 2;
#[cfg(vesper_port)]
const LIMIT_OPT_MAX_INSTANCES: u8 = 3;
#[cfg(vesper_port)]
const LIMIT_OPT_MAX_MEMORIES: u8 = 4;
#[cfg(vesper_port)]
const LIMIT_OPT_MAX_TABLES: u8 = 5;
#[cfg(vesper_port)]
const LIMIT_OPT_MAX_STDIO_BYTES: u8 = 6;
#[cfg(vesper_port)]
const LIMIT_OPT_MAX_OUTPUT_BYTES: u8 = 7;
#[cfg(vesper_port)]
const LIMIT_OPT_MAX_OUTPUT_ENTRIES: u8 = 8;
#[cfg(vesper_port)]
const LIMIT_OPT_WALL_CLOCK_BACKSTOP_NS: u8 = 9;
#[cfg(vesper_port)]
const LIMIT_OPT_TRANSPORT_MAX_TOKENS: u8 = 10;
#[cfg(vesper_port)]
const LIMIT_OPT_TRANSPORT_MAX_TEXT_BYTES: u8 = 11;
#[cfg(vesper_port)]
const LIMIT_OPT_TRANSPORT_MAX_SCOPES_PER_TOKEN: u8 = 12;
#[cfg(vesper_port)]
const LIMIT_OPT_TRANSPORT_MAX_TOTAL_SCOPES: u8 = 13;
#[cfg(vesper_port)]
const LIMIT_OPT_TRANSPORT_MAX_DIAGNOSTICS: u8 = 14;

#[cfg(vesper_port)]
const BASE_OPT_KEY_SCHEMA: u8 = 0;
#[cfg(vesper_port)]
const BASE_OPT_STEP: u8 = 1;
#[cfg(vesper_port)]
const BASE_OPT_NETWORK: u8 = 2;
#[cfg(vesper_port)]
const INPUT_COMPONENT: u8 = 0;
#[cfg(vesper_port)]
const INPUT_INVOCATION: u8 = 1;

#[cfg(vesper_port)]
fn port_runner_name() -> String {
    let mut buf = [0u8; MAX_KEY_BYTES];
    let len = crate::ported::binding::forge_runner_name(&mut buf) as usize;
    debug_assert!(len > 0 && len <= MAX_KEY_BYTES);
    String::from_utf8(buf[..len].to_vec()).expect("Vesper runner name is ASCII")
}

#[cfg(vesper_port)]
fn port_network_denied_value() -> String {
    let mut buf = [0u8; MAX_KEY_BYTES];
    let len = crate::ported::binding::forge_network_denied_value(&mut buf) as usize;
    debug_assert!(len > 0 && len <= MAX_KEY_BYTES);
    String::from_utf8(buf[..len].to_vec()).expect("Vesper network value is ASCII")
}

#[cfg(vesper_port)]
fn port_base_option_key(index: u8) -> String {
    let mut buf = [0u8; MAX_KEY_BYTES];
    let len = crate::ported::binding::forge_base_option_key(index, &mut buf) as usize;
    debug_assert!(len > 0 && len <= MAX_KEY_BYTES);
    String::from_utf8(buf[..len].to_vec()).expect("Vesper base option key is ASCII")
}

#[cfg(vesper_port)]
fn port_input_name(index: u8) -> String {
    let mut buf = [0u8; MAX_KEY_BYTES];
    let len = crate::ported::binding::forge_input_name(index, &mut buf) as usize;
    debug_assert!(len > 0 && len <= MAX_KEY_BYTES);
    String::from_utf8(buf[..len].to_vec()).expect("Vesper input name is ASCII")
}

#[cfg(vesper_port)]
fn port_format_mount_input(guest: &str) -> String {
    let cap = MOUNT_INPUT_PREFIX.len() + guest.len();
    let mut buf = vec![0u8; cap];
    let len = crate::ported::binding::forge_format_mount_input(guest, &mut buf) as usize;
    debug_assert_eq!(len, cap);
    String::from_utf8(buf[..len].to_vec()).expect("mount input is valid UTF-8")
}

#[cfg(all(test, vesper_port))]
fn port_json_escape_string(src: &str) -> String {
    let expected_len = crate::ported::binding::forge_json_escape_len(src) as usize;
    let mut buf = vec![0u8; expected_len];
    let written = crate::ported::binding::forge_json_escape_bytes(src, &mut buf) as usize;
    assert_eq!(written, expected_len);
    String::from_utf8(buf[..written].to_vec()).expect("JSON escaped output is valid UTF-8")
}

#[cfg(not(vesper_port))]
fn determinism_options(d: &Determinism) -> [(&'static str, String); 3] {
    let Determinism {
        wall_clock_ns,
        monotonic_ns,
        random_seed,
    } = *d;
    [
        ("determinism.wall-clock-ns", wall_clock_ns.to_string()),
        ("determinism.monotonic-ns", monotonic_ns.to_string()),
        ("determinism.random-seed", random_seed.to_string()),
    ]
}

#[cfg(vesper_port)]
fn determinism_options(d: &Determinism) -> [(String, String); 3] {
    let Determinism {
        wall_clock_ns,
        monotonic_ns,
        random_seed,
    } = *d;
    [
        (
            port_determinism_key(DET_OPT_WALL_CLOCK),
            port_format_u64(wall_clock_ns),
        ),
        (
            port_determinism_key(DET_OPT_MONOTONIC),
            port_format_u64(monotonic_ns),
        ),
        (
            port_determinism_key(DET_OPT_RANDOM_SEED),
            port_format_u64(random_seed),
        ),
    ]
}

#[cfg(not(vesper_port))]
fn limit_options(l: &ResourceLimits) -> Vec<(&'static str, String)> {
    let ResourceLimits {
        fuel,
        max_memory_bytes,
        max_table_elements,
        max_instances,
        max_memories,
        max_tables,
        max_stdio_bytes,
        max_output_bytes,
        max_output_entries,
        wall_clock_backstop,
        transport,
    } = l;
    let TransportLimits {
        max_tokens,
        max_text_bytes,
        max_scopes_per_token,
        max_total_scopes,
        max_diagnostics,
    } = transport;
    vec![
        ("limits.fuel", fuel.to_string()),
        ("limits.max-memory-bytes", max_memory_bytes.to_string()),
        ("limits.max-table-elements", max_table_elements.to_string()),
        ("limits.max-instances", max_instances.to_string()),
        ("limits.max-memories", max_memories.to_string()),
        ("limits.max-tables", max_tables.to_string()),
        ("limits.max-stdio-bytes", max_stdio_bytes.to_string()),
        ("limits.max-output-bytes", max_output_bytes.to_string()),
        ("limits.max-output-entries", max_output_entries.to_string()),
        (
            "limits.wall-clock-backstop-ns",
            wall_clock_backstop.as_nanos().to_string(),
        ),
        ("limits.transport.max-tokens", max_tokens.to_string()),
        (
            "limits.transport.max-text-bytes",
            max_text_bytes.to_string(),
        ),
        (
            "limits.transport.max-scopes-per-token",
            max_scopes_per_token.to_string(),
        ),
        (
            "limits.transport.max-total-scopes",
            max_total_scopes.to_string(),
        ),
        (
            "limits.transport.max-diagnostics",
            max_diagnostics.to_string(),
        ),
    ]
}

#[cfg(vesper_port)]
fn limit_options(l: &ResourceLimits) -> Vec<(String, String)> {
    let ResourceLimits {
        fuel,
        max_memory_bytes,
        max_table_elements,
        max_instances,
        max_memories,
        max_tables,
        max_stdio_bytes,
        max_output_bytes,
        max_output_entries,
        wall_clock_backstop,
        transport,
    } = l;
    let TransportLimits {
        max_tokens,
        max_text_bytes,
        max_scopes_per_token,
        max_total_scopes,
        max_diagnostics,
    } = transport;
    vec![
        (port_limit_key(LIMIT_OPT_FUEL), port_format_u64(*fuel)),
        (
            port_limit_key(LIMIT_OPT_MAX_MEMORY_BYTES),
            port_format_u64(*max_memory_bytes as u64),
        ),
        (
            port_limit_key(LIMIT_OPT_MAX_TABLE_ELEMENTS),
            port_format_u64(*max_table_elements as u64),
        ),
        (
            port_limit_key(LIMIT_OPT_MAX_INSTANCES),
            port_format_u64(*max_instances as u64),
        ),
        (
            port_limit_key(LIMIT_OPT_MAX_MEMORIES),
            port_format_u64(*max_memories as u64),
        ),
        (
            port_limit_key(LIMIT_OPT_MAX_TABLES),
            port_format_u64(*max_tables as u64),
        ),
        (
            port_limit_key(LIMIT_OPT_MAX_STDIO_BYTES),
            port_format_u64(*max_stdio_bytes as u64),
        ),
        (
            port_limit_key(LIMIT_OPT_MAX_OUTPUT_BYTES),
            port_format_u64(*max_output_bytes),
        ),
        (
            port_limit_key(LIMIT_OPT_MAX_OUTPUT_ENTRIES),
            port_format_u64(*max_output_entries as u64),
        ),
        (
            port_limit_key(LIMIT_OPT_WALL_CLOCK_BACKSTOP_NS),
            port_format_u128(wall_clock_backstop.as_nanos()),
        ),
        (
            port_limit_key(LIMIT_OPT_TRANSPORT_MAX_TOKENS),
            port_format_u64(*max_tokens as u64),
        ),
        (
            port_limit_key(LIMIT_OPT_TRANSPORT_MAX_TEXT_BYTES),
            port_format_u64(*max_text_bytes as u64),
        ),
        (
            port_limit_key(LIMIT_OPT_TRANSPORT_MAX_SCOPES_PER_TOKEN),
            port_format_u64(*max_scopes_per_token as u64),
        ),
        (
            port_limit_key(LIMIT_OPT_TRANSPORT_MAX_TOTAL_SCOPES),
            port_format_u64(*max_total_scopes as u64),
        ),
        (
            port_limit_key(LIMIT_OPT_TRANSPORT_MAX_DIAGNOSTICS),
            port_format_u64(*max_diagnostics as u64),
        ),
    ]
}

#[cfg(all(test, vesper_port))]
mod port_differential {
    use super::*;

    #[test]
    fn key_option_formatting_matches_rust_reference() {
        let u64_cases = [0u64, 1, 9, 10, 42, 1_000_000_000, u32::MAX as u64, u64::MAX];
        for v in u64_cases {
            assert_eq!(port_format_u64(v), v.to_string(), "u64 mismatch for {v}");
        }

        let u128_cases = [
            0u128,
            1,
            u64::MAX as u128,
            (u64::MAX as u128) + 1,
            123_456_789_012_345_678_901_234_567_890u128,
            u128::MAX,
        ];
        for v in u128_cases {
            assert_eq!(port_format_u128(v), v.to_string(), "u128 mismatch for {v}");
        }

        let det_keys = [
            "determinism.wall-clock-ns",
            "determinism.monotonic-ns",
            "determinism.random-seed",
        ];
        for (i, expected) in det_keys.iter().enumerate() {
            assert_eq!(&port_determinism_key(i as u8), expected);
        }
        let mut buf = [0u8; MAX_KEY_BYTES];
        assert_eq!(
            crate::ported::binding::forge_determinism_option_key(det_keys.len() as u8, &mut buf),
            0
        );

        let limit_keys = [
            "limits.fuel",
            "limits.max-memory-bytes",
            "limits.max-table-elements",
            "limits.max-instances",
            "limits.max-memories",
            "limits.max-tables",
            "limits.max-stdio-bytes",
            "limits.max-output-bytes",
            "limits.max-output-entries",
            "limits.wall-clock-backstop-ns",
            "limits.transport.max-tokens",
            "limits.transport.max-text-bytes",
            "limits.transport.max-scopes-per-token",
            "limits.transport.max-total-scopes",
            "limits.transport.max-diagnostics",
        ];
        for (i, expected) in limit_keys.iter().enumerate() {
            assert_eq!(&port_limit_key(i as u8), expected);
        }
        assert_eq!(
            crate::ported::binding::forge_limit_option_key(limit_keys.len() as u8, &mut buf),
            0
        );
    }

    #[test]
    fn key_inputs_match_rust_reference() {
        assert_eq!(port_runner_name(), RUNNER_NAME);
        assert_eq!(port_network_denied_value(), "denied");

        let base_keys = ["vfr.key-schema", "vfr.step", "vfr.network"];
        for (i, expected) in base_keys.iter().enumerate() {
            assert_eq!(&port_base_option_key(i as u8), expected);
        }
        let mut buf = [0u8; MAX_KEY_BYTES];
        assert_eq!(
            crate::ported::binding::forge_base_option_key(base_keys.len() as u8, &mut buf),
            0
        );

        let inputs = [COMPONENT_INPUT, INVOCATION_INPUT];
        for (i, expected) in inputs.iter().enumerate() {
            assert_eq!(&port_input_name(i as u8), expected);
        }
        assert_eq!(
            crate::ported::binding::forge_input_name(inputs.len() as u8, &mut buf),
            0
        );

        for guest in ["/", "/in", "/workspace/src/lib.ves", "/a/b/c"] {
            assert_eq!(
                port_format_mount_input(guest),
                format!("{MOUNT_INPUT_PREFIX}{guest}")
            );
        }
        let mut small = [0u8; 3];
        assert_eq!(
            crate::ported::binding::forge_format_mount_input("/in", &mut small),
            0
        );
    }

    #[test]
    fn json_escape_matches_serde_json() {
        let cases = [
            "",
            "hello",
            "quote\"and\\slash",
            "line1\nline2\r\ntab\there",
            "bs\x08ff\x0cnul\x00unit\x1f",
            "utf8: café 🚀",
        ];
        for src in cases {
            let serde_quoted = serde_json::to_string(src).expect("serde_json string infallible");
            let expected = &serde_quoted[1..serde_quoted.len() - 1];
            assert_eq!(
                port_json_escape_string(src),
                expected,
                "json escape mismatch for {src:?}"
            );
        }
        let mut tiny = [0u8; 1];
        assert_eq!(
            crate::ported::binding::forge_json_escape_bytes("a\nb", &mut tiny),
            0
        );
    }
}
