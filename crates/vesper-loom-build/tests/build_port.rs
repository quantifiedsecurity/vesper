//! Differential and ABBA flip-gate tests for `@vesper/loom-build`
//! (Rust-exit SH6 lane 16, L7 slice 1): the Rust reference below is the
//! request validation as it was before the port.
#[rustfmt::skip]
#[path = "../port/binding.rs"]
#[allow(dead_code)]
mod binding;

use std::hint::black_box;
use std::time::Instant;

use vesper_loom_build::{BuildRequest, RequestError};

const ABBA_WARMUP_EPOCHS: usize = 2;
const ABBA_EPOCHS: usize = 30;
const ABBA_OPS: usize = 2048;
const MAX_LABEL_BYTES: usize = 4096;
/// A WebAssembly component preamble: magic, component version 0x0d, layer 1.
const COMPONENT_PREAMBLE: [u8; 8] = [0, b'a', b's', b'm', 0x0d, 0, 0x01, 0];

mod reference {
    use super::MAX_LABEL_BYTES;

    pub fn label_ok(value: &str, allow_empty: bool) -> bool {
        !((!allow_empty && value.is_empty())
            || value.len() > MAX_LABEL_BYTES
            || value.chars().any(char::is_control))
    }

    pub fn zero_limit(limits: [u64; 6]) -> u64 {
        limits
            .iter()
            .position(|v| *v == 0)
            .map_or(0, |i| i as u64 + 1)
    }

    pub fn guest_components(path: &str) -> Option<Vec<&str>> {
        let rest = path.strip_prefix('/')?;
        let parts: Vec<&str> = rest.split('/').collect();
        if parts == [""]
            || parts
                .iter()
                .any(|p| p.is_empty() || *p == "." || *p == ".." || p.contains(['\\', '\0']))
        {
            return None;
        }
        Some(parts)
    }

    fn is_prefix(a: &[&str], b: &[&str]) -> bool {
        a.len() <= b.len() && a.iter().zip(b).all(|(x, y)| x == y)
    }

    pub fn overlap(a: &str, b: &str) -> bool {
        let (pa, pb) = (guest_components(a).unwrap(), guest_components(b).unwrap());
        is_prefix(&pa, &pb) || is_prefix(&pb, &pa)
    }
}

fn label_corpus() -> Vec<String> {
    let mut v: Vec<String> = [
        "",
        "entry",
        "a b",
        "tab\there",
        "nul\0x",
        "del\u{7f}",
        "c1\u{80}",
        "c1\u{9f}x",
        "\u{a0}nbsp",
        "ünïcode",
        "日本語",
        "line\nbreak",
        "\u{85}",
        "ok\u{ff}",
        "emoji 🙂",
    ]
    .iter()
    .map(|s| (*s).to_owned())
    .collect();
    v.push("a".repeat(MAX_LABEL_BYTES));
    v.push("a".repeat(MAX_LABEL_BYTES + 1));
    v.push("é".repeat(MAX_LABEL_BYTES / 2));
    v.push("é".repeat(MAX_LABEL_BYTES / 2 + 1));
    v
}

fn path_corpus() -> Vec<&'static str> {
    vec![
        "/",
        "",
        "in",
        "/in",
        "/in/",
        "//in",
        "/in//proto",
        "/in/proto",
        "/in/proto/sub",
        "/in/protocol",
        "/in/./proto",
        "/in/../proto",
        "/in/.",
        "/in/..",
        "/.",
        "/..",
        "/...",
        "/.hidden",
        "/in\\proto",
        "/in/pro\0to",
        "/out",
        "/out/gen",
        "/outside",
        "/a",
        "/a/b/c",
        "/a/b",
        "/ab",
        "/é/x",
    ]
}

#[test]
fn build_port_matches_rust_reference() {
    for allow in [false, true] {
        for s in label_corpus() {
            assert_eq!(
                binding::build_label_ok(&s, allow),
                reference::label_ok(&s, allow),
                "label {s:?} allow_empty={allow}"
            );
        }
    }
    let paths = path_corpus();
    for p in &paths {
        assert_eq!(
            binding::build_guest_path_ok(p),
            reference::guest_components(p).is_some(),
            "guest path {p:?}"
        );
    }
    for a in &paths {
        for b in &paths {
            if reference::guest_components(a).is_some() && reference::guest_components(b).is_some()
            {
                assert_eq!(
                    binding::build_guest_paths_overlap(a, b),
                    reference::overlap(a, b),
                    "overlap {a:?} {b:?}"
                );
            }
        }
    }
    // Every zero/non-zero pattern of the six limits.
    for mask in 0u32..64 {
        let limits: [u64; 6] =
            std::array::from_fn(|i| u64::from(mask >> i & 1 == 0) * (i as u64 + 7));
        assert_eq!(
            binding::build_zero_limit(
                limits[0], limits[1], limits[2], limits[3], limits[4], limits[5]
            ),
            reference::zero_limit(limits),
            "limits {limits:?}"
        );
    }
    // Header / component preamble differential checks.
    assert_eq!(
        binding::build_request_header_check(true, true, true, true, &COMPONENT_PREAMBLE),
        0
    );
    assert_eq!(
        binding::build_request_header_check(false, true, true, true, &COMPONENT_PREAMBLE),
        1
    );
    assert_eq!(
        binding::build_request_header_check(true, false, true, true, &COMPONENT_PREAMBLE),
        2
    );
    assert_eq!(
        binding::build_request_header_check(true, true, false, true, &COMPONENT_PREAMBLE),
        3
    );
    assert_eq!(
        binding::build_request_header_check(true, true, true, false, &COMPONENT_PREAMBLE),
        4
    );
    assert_eq!(
        binding::build_request_header_check(true, true, true, true, b"\0asm\x01\0\0\0"),
        5
    );
    // ExecutionIdentity completeness mask differential checks.
    for mask in 0u64..64 {
        let field = |bit: u64| if (mask >> bit) & 1 != 0 { "" } else { "abcd" };
        assert_eq!(
            binding::build_identity_missing_mask(
                field(0),
                field(1),
                field(2),
                field(3),
                field(4),
                field(5),
            ),
            mask
        );
    }
    assert_eq!(
        binding::build_identity_missing_mask("unknown", "a", "b", "unknown", "c", "d"),
        0b001001
    );
}

#[test]
fn validate_reports_port_verdicts() {
    let base = || BuildRequest::build_script(COMPONENT_PREAMBLE.to_vec(), "entry");
    assert!(base().validate().is_ok());
    assert!(matches!(
        base().with_target("bad\ntarget").validate(),
        Err(RequestError::Malformed {
            field: "target",
            ..
        })
    ));
    let mut zero_fuel = base();
    zero_fuel.limits.fuel = 0;
    assert!(matches!(
        zero_fuel.validate(),
        Err(RequestError::ZeroLimit("fuel"))
    ));
    let mut zero_backstop = base();
    zero_backstop.limits.wall_clock_backstop = std::time::Duration::ZERO;
    assert!(matches!(
        zero_backstop.validate(),
        Err(RequestError::ZeroLimit("wall_clock_backstop"))
    ));
    assert!(matches!(
        base().with_input("/in/../x", ".").validate(),
        Err(RequestError::InvalidGuestPath(_))
    ));
    assert!(matches!(
        base().with_input("/out/x", ".").validate(),
        Err(RequestError::MountOverlapsOutput(_))
    ));
    let dir = std::env::temp_dir();
    let a = dir.join("vlb-port-a");
    let b = dir.join("vlb-port-b");
    std::fs::create_dir_all(&a).unwrap();
    std::fs::create_dir_all(&b).unwrap();
    assert!(matches!(
        base()
            .with_input("/in/a", &a)
            .with_input("/in/a/b", &b)
            .validate(),
        Err(RequestError::OverlappingMounts { .. })
    ));
    assert!(
        base()
            .with_input("/in/a", &a)
            .with_input("/in/b", &b)
            .validate()
            .is_ok()
    );
}

fn abba(name: &str, rust: impl Fn(), vesper: impl Fn()) {
    for _ in 0..ABBA_WARMUP_EPOCHS {
        rust();
        vesper();
        vesper();
        rust();
    }
    let mut pairs = Vec::with_capacity(ABBA_EPOCHS);
    for _ in 0..ABBA_EPOCHS {
        let t0 = Instant::now();
        rust();
        let a1 = t0.elapsed().as_nanos().max(1);
        let t1 = Instant::now();
        vesper();
        let b1 = t1.elapsed().as_nanos().max(1);
        let t2 = Instant::now();
        vesper();
        let b2 = t2.elapsed().as_nanos().max(1);
        let t3 = Instant::now();
        rust();
        let a2 = t3.elapsed().as_nanos().max(1);
        pairs.push(format!("{}:{}", a1 + a2, b1 + b2));
    }
    println!("flip-gate pairs {name} {}", pairs.join(" "));
}

#[test]
#[ignore = "ABBA flip-gate benchmark; run through aspect ci flip-gate"]
fn abba_build() {
    let label = "build-script entry point name".repeat(8);
    abba(
        "label",
        || {
            for _ in 0..ABBA_OPS {
                assert!(black_box(reference::label_ok(black_box(&label), false)));
            }
        },
        || {
            for _ in 0..ABBA_OPS {
                assert!(black_box(binding::build_label_ok(black_box(&label), false)));
            }
        },
    );
    abba(
        "mount_overlap",
        || {
            for _ in 0..ABBA_OPS {
                assert!(!black_box(reference::overlap(
                    black_box("/in/vendor/protos/shared"),
                    black_box("/in/vendor/protocols/shared"),
                )));
            }
        },
        || {
            for _ in 0..ABBA_OPS {
                assert!(!black_box(binding::build_guest_paths_overlap(
                    black_box("/in/vendor/protos/shared"),
                    black_box("/in/vendor/protocols/shared"),
                )));
            }
        },
    );
    abba(
        "guest_path",
        || {
            for _ in 0..ABBA_OPS {
                assert!(black_box(
                    reference::guest_components(black_box("/in/vendor/protos/shared/schema"))
                        .is_some()
                ));
            }
        },
        || {
            for _ in 0..ABBA_OPS {
                assert!(black_box(binding::build_guest_path_ok(black_box(
                    "/in/vendor/protos/shared/schema"
                ))));
            }
        },
    );
}
