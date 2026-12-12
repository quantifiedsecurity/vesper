//! Migration-only oracle for #7074. Remove at the Rust retirement tag.
//! Compare the invocation sequence, layout metadata and measured call
//! counts with the frozen runner. Wall times depend on the host, so each
//! run checks its own pairs against its measured windows.
mod std_io_support;

use std_io_support::{MODES, Temp, agree};
use vesper_bench::{Arm, BenchCase, Invocation, PairedSample, RunConfig, run_abba};

#[derive(Default)]
struct Kernel(Vec<Invocation>);

impl BenchCase for Kernel {
    type Input = ();
    type Output = ();
    type Error = ();

    fn setup(&mut self, invocation: Invocation) -> Result<(), ()> {
        self.0.push(invocation);
        Ok(())
    }

    fn run(&mut self, (): ()) -> Result<(), ()> {
        // Ensure even a one-operation window spans a tick on coarse clocks.
        let start = std::time::Instant::now();
        while start.elapsed().is_zero() {
            std::hint::spin_loop();
        }
        Ok(())
    }
}

#[test]
fn abba_windows_match_the_rust_runner() {
    let dir = Temp::new("bench-runner-port");
    let bench = std::fs::canonicalize("crates/vesper-bench/vesper").unwrap();
    let runner = std::fs::canonicalize("packages/vesper-tool-bench").unwrap();
    std::fs::create_dir_all(dir.path().join("src")).unwrap();
    std::fs::write(
        dir.path().join("Loom.toml"),
        format!(
            r#"[package]
name = "@test/runner"
edition = "2026"
version = "0.1.0"
[dependencies]
"@vesper/bench" = {{ version = "^0.1", path = {bench:?} }}
"@vesper/tool-bench" = {{ version = "^0.1", path = {runner:?} }}
"#
        ),
    )
    .unwrap();
    let mut source = String::from(DRIVER);
    let cases = [(1, 0, 1, 0), (2, 1, 3, 42), (6, 2, 8, u64::MAX)];
    for (index, (epochs, warmup_epochs, operations_per_window, layout_seed)) in
        cases.into_iter().enumerate()
    {
        let mut a = Kernel::default();
        let mut b = Kernel::default();
        let report = run_abba(
            RunConfig {
                epochs,
                warmup_epochs,
                operations_per_window,
                layout_seed,
                ..RunConfig::default()
            },
            &mut a,
            &mut b,
        )
        .unwrap();
        let mut calls = a.0;
        calls.extend(b.0);
        calls.sort_by_key(|i| (i.epoch, i.window, i.operation));
        assert_eq!(calls.len(), report.total_body_calls());
        let offsets: Vec<_> = calls
            .iter()
            .filter(|i| i.window == 0 && i.operation == 0)
            .map(|i| i.layout_offset_bytes)
            .collect();
        let arms: Vec<_> = calls
            .iter()
            .filter(|i| i.operation == 0)
            .map(|i| u64::from(i.arm == Arm::Candidate))
            .collect();
        let warmups = calls
            .iter()
            .filter(|i| i.warmup && i.operation == 0)
            .count();
        let pairs = report.pairs().len();
        for epoch in report.epochs() {
            let [first, second, third, last] = epoch.windows.map(|w| w.elapsed_nanos);
            assert_eq!(epoch.pair.baseline_total(), first + last);
            assert_eq!(epoch.pair.candidate_total(), second + third);
        }
        let operations = report.pairs()[0].operations_per_arm();
        let total = calls.len();
        let windows = arms.len();
        source.push_str(&format!(r#"
pub fn probe{index}() -> u64 {{
    let offsets: [u32; {offset_count}] = {offsets:?};
    let arms: [u64; {windows}] = {arms:?};
    let config = Config {{
        epochs: {epochs}, warmup_epochs: {warmup_epochs}, operations_per_window: {operations_per_window},
        layout_seed: {layout_seed}, max_total_calls: {total}, max_elapsed_nanos: 1000000
    }};
    match measured(config) {{
        Option::Some(report) => {{
            if report.calls != {total} || report.windows.len() != {windows} || report.pairs.len() != {pairs} {{
                return 0;
            }}
            for i in 0..report.windows.len() {{
                let done = match report.windows.try_get(i) {{
                    Option::Some(v) => v,
                    Option::None => return 0,
                }};
                let at = done.invocation;
                let arm: u64 = match at.arm {{ Arm::Baseline => 0, Arm::Candidate => 1, }};
                let expected = handle Fail[RuntimeError] in {{
                    arm == arms[i] && at.layout_offset_bytes == offsets[at.epoch]
                }} with {{
                    return v => v,
                    raise(_, k) => false,
                }};
                if at.epoch != i / 4 || at.window != i % 4 || at.warmup != (i < {warmups})
                    || done.successful != {operations_per_window} || !expected {{
                    return 0;
                }}
            }}
            for i in 0..report.pairs.len() {{
                let pair = match report.pairs.try_get(i) {{
                    Option::Some(v) => v,
                    Option::None => return 0,
                }};
                if pair.operations != {operations} || pair.baseline != {operations} || pair.candidate != {double_operations} {{
                    return 0;
                }}
            }}
            1
        }},
        Option::None => 0,
    }}
}}
"#,offset_count=offsets.len(), double_operations=operations*2));
    }
    add_step_probes(&mut source);
    std::fs::write(dir.path().join("src/lib.ves"), source).unwrap();
    let checked = std_io_support::check(dir.path());
    assert_eq!(agree(&checked, "deterministic", &MODES), 1);
    for i in 0..cases.len() {
        assert_eq!(agree(&checked, &format!("probe{i}"), &MODES), 1);
    }
}

/// The threshold is compared to the exact ceiling, including for a
/// negative change and a ratio too large for a signed machine word.
fn add_step_probes(source: &mut String) {
    let cases: [(u64, u64, Option<i64>); _] = [
        (5, 5, None),
        (5, 5, Some(0)),
        (3, 4, Some(3333)),
        (3, 4, Some(3334)),
        (3, 2, Some(-3333)),
        (3, 2, Some(-3334)),
        (1, u64::MAX, Some(i64::MAX)),
        (u64::MAX, 1, Some(i64::MIN)),
    ];
    source.push_str("\nfn deterministic() -> u64 {\n");
    for (base, cand, limit) in cases {
        let bounds = PairedSample::new(base, cand, 1)
            .unwrap()
            .regression_bp_bounds();
        let decision = match limit {
            None => "StepsMeasured",
            Some(t) if bounds.ceil <= i128::from(t) => "StepsPassed",
            Some(_) => "StepsRegression",
        };
        let threshold = limit.map_or_else(
            || "Option::None".to_owned(),
            |t| format!("Option::Some({t}i64)"),
        );
        let split = |n: i128| ((n >> u64::BITS) as u64, n as u64);
        let (fh, fl) = split(bounds.floor);
        let (ch, cl) = split(bounds.ceil);
        source.push_str(&format!(
            "    if !step_case({base}u64, {cand}u64, {threshold}, StepGate::{decision}, w({fh}u64, {fl}u64), w({ch}u64, {cl}u64)) {{ return 0; }}\n"
        ));
    }
    source.push_str("    1\n}\n");
}

const DRIVER: &str = r#"
use @vesper/bench::{PortError, W};
use @vesper/bench::wide::{w, w_eq};
use @vesper/tool-bench::deterministic::{Reading, StepHost, StepGate, run_steps};
use @vesper/tool-bench::{Arm, Config, Report, WindowHost, run_abba};

fn scalar(arm: Arm) -> ChunkSeq[u8] {
    let mut text = ChunkSeq::new[u8]();
    match arm {
        Arm::Baseline => text.extend(in "17".as_bytes()),
        Arm::Candidate => text.extend(in "19".as_bytes()),
    }
    text
}

fn step_case(base: u64, cand: u64, limit: Option[i64], expected: StepGate, floor: W, ceil: W) -> bool {
    handle StepHost state order = 0 in {
        handle Fail[PortError] in {
            match run_steps(1, limit) {
                Result::Ok(report) => report.gate == expected && report.repetitions == 2
                    && report.baseline.steps == base && report.candidate.steps == cand
                    && w_eq(report.bounds.floor, floor) && w_eq(report.bounds.ceil, ceil),
                Result::Err(_) => false,
            }
        } with {
            return value => value,
            raise(_, k) => false,
        }
    } with {
        return (value, order) => value && order == 4,
        evaluator_steps(arm, repetitions, order, k) => {
            let steps = match arm { Arm::Baseline => base, Arm::Candidate => cand, };
            let wanted: u64 = match arm { Arm::Baseline => 0, Arm::Candidate => 2, };
            let next = if order == wanted && repetitions == 2 { wrapping_add(order, 1) } else { 99 };
            k(Result::Ok(Reading { steps, value: scalar(arm) }), next)
        },
        native_result(arm, order, k) => {
            let wanted: u64 = match arm { Arm::Baseline => 1, Arm::Candidate => 3, };
            let next = if order == wanted { wrapping_add(order, 1) } else { 99 };
            k(Result::Ok(scalar(arm)), next)
        },
    }
}

fn measured(config: Config) -> Option[Report] {
    handle WindowHost state tick = 0 in {
        handle Fail[PortError] in {
            match run_abba(config) {
                Result::Ok(report) => Option::Some(report),
                Result::Err(_) => Option::None,
            }
        } with {
            return value => value,
            raise(_, k) => Option::None,
        }
    } with {
        return (value, tick) => value,
        now(tick, k) => k(Option::Some(tick), tick),
        invoke(arm, tick, k) => {
            let step = match arm { Arm::Baseline => 1, Arm::Candidate => 2, };
            k(Option::None, wrapping_add(tick, step))
        },
        before_window(inv, count, tick, k) => k(Option::None, tick),
        after_window(done, tick, k) => k(Option::None, tick),
    }
}
"#;
