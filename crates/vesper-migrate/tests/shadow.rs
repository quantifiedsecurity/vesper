//! Differential shadowing of the worked example (design §29.3): the legacy
//! Rust parser from the fixture crate (executed, not just analysed) against a
//! migrated replacement written over a checked `vesper_ffi` big-endian wire
//! view, the shape of `view_wire_prefix[KafkaBatchWireHeader]` in the design.
//! Planted bugs must be caught and reported with their input.

#[allow(dead_code)]
#[path = "fixtures/legacy_codec/src/parse.rs"]
mod parse;
#[allow(dead_code)]
#[path = "fixtures/legacy_codec/src/stats.rs"]
mod stats;

use parse::{HEADER_LEN, ParseError};
use stats::DecoderStats;
use vesper_ffi::isolation::{IsolationDomain, RegionId, Unavailable, UnavailableReason};
use vesper_ffi::{Declaration, Endian, Field, Integer, Registry, WireLayout, WireType, split_wire};
use vesper_migrate::shadow::{self, Isolation, Outcome, ShadowConfig, ShadowReport, SplitMix64};

/// Isolated runs fork; serialize the tests so no other test thread is
/// printing a panic (holding std's panic locks) at the instant of a fork.
static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());
fn serial() -> std::sync::MutexGuard<'static, ()> {
    SERIAL.lock().unwrap_or_else(|e| e.into_inner())
}

type Observed = (Result<i64, ParseError>, (u32, i32));
type WireObservation = (Result<i64, u32>, (u32, i32));

fn encode_observation((result, stats): Observed) -> WireObservation {
    (result.map_err(|error| error as u32), stats)
}

fn layout() -> WireLayout {
    let be = |bits, signed| {
        WireType::Integer(if signed {
            Integer::signed(bits, Endian::Big)
        } else {
            Integer::unsigned(bits, Endian::Big)
        })
    };
    Registry::new([Declaration::new(
        "BatchWireHeader",
        vec![
            Field::new("base_offset", be(64, true)),
            Field::new("batch_length", be(32, true)),
            Field::new("leader_epoch", be(32, true)),
            Field::new(
                "magic",
                WireType::Integer(Integer::unsigned(8, Endian::Big)),
            ),
            Field::new("crc", be(32, false)),
            Field::new("records_count", be(32, true)),
        ],
    )])
    .unwrap()
    .compile("BatchWireHeader")
    .unwrap()
}

fn legacy(raw: &[u8]) -> Observed {
    let mut st = DecoderStats::default();
    let r = parse::parse_batch_header(raw, &mut st);
    (r, (st.last_crc, st.record_count))
}

/// The migrated replacement: `inout state.{last_crc, record_count}` only.
fn migrated(l: &WireLayout, raw: &[u8], bug: Option<&str>) -> Observed {
    let mut last_crc = 0u32;
    let mut record_count = 0i32;
    let result = (|| {
        let min = if bug == Some("off-by-one") {
            HEADER_LEN + 1
        } else {
            HEADER_LEN
        };
        if raw.len() < min {
            return Err(ParseError::Short);
        }
        let (hdr, _) = split_wire(l, raw).map_err(|_| ParseError::Short)?;
        let magic_ok = match bug {
            Some("magic") => hdr.read_u64(&["magic"]).unwrap() >= 2,
            _ => hdr.read_u64(&["magic"]).unwrap() == 2,
        };
        if !magic_ok {
            return Err(ParseError::BadMagic);
        }
        last_crc = u32::try_from(hdr.read_u64(&["crc"]).unwrap()).unwrap();
        let count = hdr.read_i64(&["records_count"]).unwrap();
        record_count = if bug == Some("endian") {
            i32::from_le_bytes((count as i32).to_be_bytes())
        } else {
            count as i32
        };
        Ok(hdr.read_i64(&["base_offset"]).unwrap())
    })();
    (result, (last_crc, record_count))
}

fn boundary() -> Vec<Vec<u8>> {
    let mut valid = vec![0u8; HEADER_LEN];
    valid[16] = 2;
    vec![
        vec![],
        vec![0; HEADER_LEN - 1],
        vec![0; HEADER_LEN],
        valid.clone(),
        [valid, vec![0xff; 7]].concat(),
    ]
}

fn generator(rng: &mut SplitMix64) -> Vec<u8> {
    let mut prefix = vec![0u8; HEADER_LEN];
    prefix[16] = 2;
    rng.bytes(HEADER_LEN + 8, &prefix)
}

fn run(bug: Option<&'static str>, with_boundary: bool) -> ShadowReport<Vec<u8>, Observed> {
    let l = layout();
    let b = if with_boundary { boundary() } else { vec![] };
    shadow::run(
        ShadowConfig {
            seed: 0xC0DEC,
            cases: 20_000,
        },
        b,
        generator,
        |raw: &Vec<u8>| legacy(raw),
        |raw: &Vec<u8>| migrated(&l, raw, bug),
    )
}

#[test]
fn migrated_parser_agrees_with_legacy_on_generated_inputs() {
    let _serial = serial();
    assert_eq!(
        layout().size(),
        HEADER_LEN,
        "wire layout matches the legacy header length"
    );
    let report = run(None, true);
    assert!(report.agreed(), "{report}");
    assert_eq!(report.cases_run, 20_005);
    assert!(matches!(report.isolation, Isolation::Unavailable { .. }));
    let text = report.to_string();
    assert!(
        text.contains("not an equivalence proof") && text.contains("isolation unavailable"),
        "{text}"
    );
}

#[test]
fn planted_divergences_are_caught_with_their_input() {
    let _serial = serial();
    for bug in ["off-by-one", "magic", "endian"] {
        let report = run(Some(bug), false);
        let d = report
            .divergence
            .as_ref()
            .unwrap_or_else(|| panic!("planted `{bug}` bug not caught"));
        assert_ne!(d.legacy, d.replacement);
        // The reported input reproduces the divergence.
        let l = layout();
        assert_ne!(
            legacy(&d.input),
            migrated(&l, &d.input, Some(bug)),
            "{bug}: {report}"
        );
        // Shrinking keeps it diverging and makes it no larger.
        let small = shadow::shrink_bytes(&d.input, |x| legacy(x) != migrated(&l, x, Some(bug)));
        assert!(small.len() <= d.input.len());
        assert_ne!(legacy(&small), migrated(&l, &small, Some(bug)));
        if bug == "off-by-one" {
            assert_eq!(
                small.len(),
                HEADER_LEN,
                "minimal witness is exactly one header"
            );
        }
    }
    // Boundary cases find the off-by-one immediately.
    let report = run(Some("off-by-one"), true);
    assert_eq!(report.divergence.unwrap().case, 2);
}

#[test]
fn panics_are_outcomes_not_harness_failures() {
    let _serial = serial();
    let report = shadow::run(
        ShadowConfig {
            seed: 1,
            cases: 100,
        },
        [3u8],
        |r| (r.next_u64() % 8) as u8,
        |x: &u8| u32::from(*x) * 2,
        |x: &u8| {
            if *x == 3 {
                panic!("replacement bug at {x}")
            } else {
                u32::from(*x) * 2
            }
        },
    );
    let d = report.divergence.unwrap();
    assert_eq!(d.input, 3);
    assert_eq!(d.legacy, Outcome::Returned(6));
    assert!(matches!(&d.replacement, Outcome::Panicked(m) if m.contains("replacement bug")));
}

#[test]
fn runs_are_reproducible_from_the_seed() {
    let _serial = serial();
    let a = run(Some("endian"), false);
    let b = run(Some("endian"), false);
    assert_eq!(a.divergence, b.divergence);
    let mut r1 = SplitMix64::new(7);
    let mut r2 = SplitMix64::new(7);
    assert_eq!(
        (0..64).map(|_| r1.next_u64()).collect::<Vec<_>>(),
        (0..64).map(|_| r2.next_u64()).collect::<Vec<_>>()
    );
}

/// The isolated harness: the migrated side stores its outputs in a
/// Vesper-owned buffer inside the isolation domain; the legacy side runs with
/// that buffer write-protected.
fn isolated(
    domain: Result<&IsolationDomain, &Unavailable>,
    out: Option<RegionId>,
    bug: Option<&'static str>,
    stray_write: bool,
) -> ShadowReport<Vec<u8>, WireObservation> {
    let l = layout();
    let parent = std::process::id();
    shadow::run_isolated(
        ShadowConfig {
            seed: 0xC0DEC,
            cases: 4_000,
        },
        boundary(),
        generator,
        |raw: &Vec<u8>| {
            assert_ne!(std::process::id(), parent, "legacy ran in parent");
            if stray_write && raw.len() == HEADER_LEN + 3 {
                // A legacy bug writing past its own buffer into Vesper memory.
                if let (Ok(d), Some(r)) = (domain, out) {
                    d.write(r, 0, &[0xEE]).unwrap();
                }
            }
            encode_observation(legacy(raw))
        },
        |raw: &Vec<u8>| {
            let o = migrated(&l, raw, bug);
            if let (Ok(d), Some(r)) = (domain, out) {
                let (_, (crc, count)) = o;
                d.write(r, 0, &crc.to_le_bytes()).unwrap();
                d.write(r, 4, &count.to_le_bytes()).unwrap();
            }
            encode_observation(o)
        },
        domain,
        std::time::Duration::from_secs(120),
    )
}

fn domain() -> Option<(IsolationDomain, RegionId)> {
    match IsolationDomain::new() {
        Ok(mut d) => {
            let r = d.add_region(64).unwrap();
            note(&format!("shadow isolation exercised: {:?}", d.mechanism()));
            Some((d, r))
        }
        Err(u) => {
            note(&format!("shadow isolation unavailable on this host: {u}"));
            None
        }
    }
}

#[test]
fn isolated_shadow_agrees_and_reports_the_hardware_mechanism() {
    let _serial = serial();
    let Some((d, r)) = domain() else { return };
    let report = isolated(Ok(&d), Some(r), None, false);
    assert!(report.agreed(), "{report}");
    assert_eq!(report.cases_run, 4_005);
    assert_eq!(
        report.isolation,
        Isolation::Hardware {
            mechanism: d.mechanism()
        }
    );
    assert!(report.to_string().contains("write-protected"), "{report}");
}

#[test]
fn a_legacy_write_into_vesper_memory_is_a_typed_shadow_failure() {
    let _serial = serial();
    let Some((d, r)) = domain() else { return };
    let report = isolated(Ok(&d), Some(r), None, true);
    assert!(!report.agreed());
    assert!(report.divergence.is_none());
    let v = report
        .isolation_failure
        .as_ref()
        .expect("violation reported");
    assert!(v.is_protection_violation(), "{report}");
    let input = v.input.as_ref().unwrap();
    assert_eq!(
        input.len(),
        HEADER_LEN + 3,
        "the regenerated input is the trigger"
    );
    assert_eq!(report.cases_run, v.case.unwrap() + 1);
    // The fault happened in the child; this process keeps its rights.
    d.write(r, 0, &[1]).unwrap();
}

#[test]
fn isolated_divergences_are_recovered_with_their_outcomes() {
    let _serial = serial();
    let Some((d, r)) = domain() else { return };
    let report = isolated(Ok(&d), Some(r), Some("endian"), false);
    let div = report.divergence.as_ref().expect("planted bug caught");
    assert_ne!(div.legacy, div.replacement);
    assert!(report.isolation_failure.is_none());
    // Same first divergence as the in-process harness over the same stream.
    let plain = shadow::run(
        ShadowConfig {
            seed: 0xC0DEC,
            cases: 4_000,
        },
        boundary(),
        generator,
        |raw: &Vec<u8>| legacy(raw),
        |raw: &Vec<u8>| migrated(&layout(), raw, Some("endian")),
    );
    assert_eq!(plain.divergence.unwrap().case, div.case);
}

#[test]
fn without_pku_or_poe_the_isolated_harness_says_so() {
    let _serial = serial();
    let u = Unavailable {
        reason: UnavailableReason::CpuLacksFeature,
        detail: "test host".into(),
    };
    let report = isolated(Err(&u), None, None, false);
    assert!(!report.agreed() && report.cases_run == 0, "{report}");
    assert!(matches!(
        report.isolation_error,
        Some(vesper_ffi::isolation::CallError::Setup(_))
    ));
    assert!(
        matches!(report.isolation, Isolation::Unavailable { reason } if reason.contains("lacks PKU/POE"))
    );
    assert!(report.to_string().contains("isolation unavailable"));
    let mut calls = 0;
    let report = shadow::run_isolated(
        ShadowConfig { seed: 0, cases: 0 },
        vec![0],
        |_| 0,
        |_| {
            calls += 1;
            0
        },
        |_| 0,
        Err(&u),
        CALL_TIMEOUT,
    );
    assert_eq!(calls, 0);
    assert!(!report.agreed());
}

/// Written straight to the stderr handle, which the test harness does not
/// capture, so CI logs record whether hardware isolation was exercised.
fn note(line: &str) {
    use std::io::Write;
    let _ = writeln!(std::io::stderr(), "{line}");
}

const CALL_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);

#[test]
fn live_shadow_returns_the_childs_bytes_or_refuses_before_running_either_side() {
    use vesper_ffi::isolation::{CallError, DomainError};
    let _serial = serial();
    let config = ShadowConfig { seed: 0, cases: 0 };
    let input = vec![1, 2, 3];
    let hardware = vesper_ffi::isolation::probe().is_ok();
    let report = shadow::run_live(
        config,
        [input.clone()],
        generator,
        input.len(),
        CALL_TIMEOUT,
        |buf| {
            buf.reverse();
            u64::MAX
        },
        |_| {
            assert!(hardware, "replacement ran after hardware probe failed");
            u64::MAX
        },
    );
    if !hardware {
        assert!(matches!(
            report,
            Err(CallError::Setup(DomainError::Unavailable(_)))
        ));
        return;
    }
    let report = report.unwrap();
    assert_eq!(report.cases_run, 1);
    let mismatch = report.divergence.unwrap();
    assert_eq!(mismatch.input, input);
    assert_eq!(
        mismatch.legacy,
        Outcome::Returned(shadow::BufferOutcome {
            result: u64::MAX,
            bytes: vec![3, 2, 1]
        })
    );
    assert_eq!(
        mismatch.replacement,
        Outcome::Returned(shadow::BufferOutcome {
            result: u64::MAX,
            bytes: input
        })
    );
}

#[test]
fn live_shadow_exercises_the_legacy_codec_on_boundary_and_generated_inputs() {
    let _serial = serial();
    if vesper_ffi::isolation::probe().is_err() {
        return;
    }
    let layout = layout();
    let encode = |(result, (crc, count)): Observed, buf: &mut [u8]| {
        if let Ok(offset) = result {
            let (left, right) = buf.split_at_mut(size_of_val(&crc));
            left.copy_from_slice(&crc.to_le_bytes());
            right[..size_of_val(&count)].copy_from_slice(&count.to_le_bytes());
            offset as u64
        } else {
            u64::MAX
        }
    };
    const EXTRA: usize = 8;
    let config = ShadowConfig { seed: 42, cases: 8 };
    let expected = boundary().len() as u64 + config.cases;
    let report = shadow::run_live(
        config,
        boundary(),
        generator,
        HEADER_LEN + EXTRA,
        CALL_TIMEOUT,
        |buf| encode(legacy(buf), buf),
        |buf| encode(migrated(&layout, buf, None), buf),
    )
    .unwrap();
    assert!(report.agreed(), "{report:?}");
    assert_eq!(report.cases_run, expected);
}

#[test]
fn protected_call_rejects_oversized_replies_and_contains_a_real_write_fault() {
    let _serial = serial();
    let Some((d, r)) = domain() else {
        return;
    };
    check_write_fault(d, r);
}

fn check_write_fault(d: IsolationDomain, r: RegionId) {
    use vesper_ffi::isolation::{CallError, ChildExit, protected_call};
    assert_eq!(
        protected_call(&d, CALL_TIMEOUT, 1, || vec![1, 2]),
        Err(CallError::InvalidReply)
    );
    let result = protected_call(&d, CALL_TIMEOUT, 0, || {
        d.write(r, 0, &[1]).unwrap();
        vec![]
    });
    assert!(
        matches!(
            result,
            Err(CallError::Exit(ChildExit::Fault {
                protection_key: true,
                ..
            }))
        ),
        "{result:?}"
    );
    d.write(r, 0, &[1]).unwrap();
}

#[test]
fn live_return_only_divergence_crash_and_timeout_are_never_retried() {
    let _serial = serial();
    if vesper_ffi::isolation::probe().is_err() {
        return;
    }
    run_child_checks();
}

fn run_child_checks() {
    use vesper_ffi::isolation::ChildExit;
    let parent = std::process::id();
    const SHORT_TIMEOUT: std::time::Duration = std::time::Duration::from_millis(100);
    let run = |timeout, legacy: fn() -> u64| {
        let mut calls = 0;
        let report = shadow::run_live(
            ShadowConfig { seed: 42, cases: 0 },
            [vec![], vec![1]],
            generator,
            1,
            timeout,
            |_| {
                assert_ne!(std::process::id(), parent, "legacy ran outside the child");
                legacy()
            },
            |_| {
                calls += 1;
                0
            },
        )
        .unwrap();
        assert_eq!((calls, report.cases_run), (1, 1));
        assert!(!report.agreed());
        report
    };
    let mismatch = run(CALL_TIMEOUT, || 1).divergence.unwrap();
    assert_eq!(
        mismatch.legacy,
        Outcome::Returned(shadow::BufferOutcome {
            result: 1,
            bytes: vec![]
        })
    );
    let crash = run(CALL_TIMEOUT, || std::process::abort())
        .isolation_failure
        .unwrap();
    assert!(matches!(crash.exit, ChildExit::Signaled(_)), "{crash:?}");
    let timeout = run(SHORT_TIMEOUT, || {
        loop {
            std::hint::spin_loop()
        }
    })
    .isolation_failure
    .unwrap();
    assert_eq!(timeout.exit, ChildExit::TimedOut);
}

/// Explicit hardware gate. Never report a missing protection key as a pass.
#[test]
#[ignore = "requires Linux PKU or POE and a single-threaded test runner"]
fn hardware_required_live_overhead() {
    use std::{hint::black_box, time::Instant};
    let _serial = serial();
    let mechanism = vesper_ffi::isolation::probe().expect("usable protection keys required");
    let (domain, region) = domain().expect("keyed memory required");
    check_write_fault(domain, region);
    run_child_checks();
    const CASES: u64 = 128;
    const SIZE: usize = 256;
    fn transform(bytes: &mut [u8]) -> u64 {
        bytes.reverse();
        bytes.iter().map(|&v| u64::from(v)).sum()
    }
    let inputs = || {
        (0..CASES).map(|i| {
            (0..SIZE)
                .map(|n| (n as u8).wrapping_add(i as u8))
                .collect::<Vec<_>>()
        })
    };
    let changed = shadow::run_live(
        ShadowConfig { seed: 0, cases: 0 },
        inputs().take(1),
        generator,
        SIZE,
        CALL_TIMEOUT,
        transform,
        |buf| buf.iter().map(|&v| u64::from(v)).sum(),
    )
    .unwrap();
    assert!(
        changed.divergence.is_some(),
        "byte-only divergence went undetected"
    );
    let start = Instant::now();
    for mut input in inputs() {
        let mut arg = input.clone();
        assert_eq!(
            black_box(transform(&mut input)),
            black_box(transform(&mut arg))
        );
        assert_eq!(input, arg);
    }
    let baseline = start.elapsed();
    let start = Instant::now();
    let report = shadow::run_live(
        ShadowConfig { seed: 0, cases: 0 },
        inputs(),
        generator,
        SIZE,
        CALL_TIMEOUT,
        transform,
        transform,
    )
    .unwrap();
    let protected = start.elapsed();
    assert!(report.agreed() && report.cases_run == CASES);
    println!(
        "{mechanism:?} {CASES} cases of {SIZE} bytes, paired calls {} ns/case, live {} ns/case, {:.2}x",
        baseline.as_nanos() / u128::from(CASES),
        protected.as_nanos() / u128::from(CASES),
        protected.as_secs_f64() / baseline.as_secs_f64()
    );
}
