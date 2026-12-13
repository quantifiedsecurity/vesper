//! `vesper test --sim`: source fibers under DPOR, compared with exhaustive
//! enumeration, replayed from the printed schedule, and `vesper fuzz --mpk`
//! shadow calls (#7371, #7419). This is `tests/sim_fibers.rs` against the
//! compiler under test (#7542) instead of the Rust compiler built in the root
//! package, with the hardware probe read from the answer rather than linked.
mod support;

const FILE: &str = "tests/fixtures/sim_fibers/cancel.ves";
const SEED: &str = "42";
/// What `vesper fuzz --mpk` says when the host has no protection keys.
const NO_HARDWARE: &str = "hardware isolation unavailable";

fn run(file: &str, options: &[&str]) -> (bool, String) {
    let output = support::vesper()
        .args(["test", "--sim", file, "--seed", SEED])
        .args(options)
        .output()
        .unwrap();
    text(&output)
}

fn text(output: &std::process::Output) -> (bool, String) {
    (
        output.status.success(),
        format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        ),
    )
}

#[test]
fn lost_updates_and_disjoint_read_modify_write_match_exhaustive() {
    let file = "tests/fixtures/sim_fibers/update.ves";
    let (ok, text) = run(file, &["--compare", "--workers", "4"]);
    assert!(
        ok && text.contains("test_disjoint_updates: DPOR 1 schedule, 1 outcome")
            && text.contains("test_lost_update: DPOR 4 schedules, 2 outcomes")
            && text.matches("exhaustive 35 schedules").count() == 2,
        "{text}"
    );
}

#[test]
fn nested_cancellation_and_publication_match_enumeration() {
    let file = "tests/fixtures/sim_fibers/nested.ves";
    let (ok, text) = run(file, &["--compare", "--workers", "3"]);
    assert!(
        !ok && text.contains("DPOR 6 schedules, 2 outcomes")
            && text.contains("exhaustive 26 schedules"),
        "{text}"
    );
    let schedule = text.rsplit_once("--replay ").unwrap().1.trim();
    let (ok, replay) = run(file, &["--replay", schedule]);
    assert!(!ok && replay.contains("task 2: returned false"), "{replay}");
}

#[test]
fn workers_resume_after_timer_and_io_and_replay_the_deliveries() {
    let file = "tests/fixtures/sim_fibers/park.ves";
    for n in ["1", "3", "8"] {
        let (ok, text) = run(file, &["--compare", "--workers", n]);
        assert!(
            ok && text.contains("DPOR 2 schedules, 1 outcome")
                && text.contains("exhaustive 18 schedules"),
            "{text}"
        );
        let schedule = text
            .lines()
            .find_map(|line| line.split_once("--replay "))
            .unwrap()
            .1;
        assert!(schedule.contains("tick:") && schedule.contains("io:"));
        let (ok, replay) = run(file, &["--replay", schedule]);
        assert!(ok && replay.contains("replayed"), "{replay}");
    }
    for schedule in ["tick:0:0", "io:0:0:0", "tick:1", "io:1:0:256"] {
        assert!(!run(file, &["--replay", schedule]).0);
    }
}

#[test]
fn cancellation_race_reduces_and_replays() {
    let options = ["--workers", "3", "--compare"];
    let (ok, text) = run(FILE, &options);
    assert!(!ok);
    assert_eq!(text, run(FILE, &options).1);
    for line in [
        "DPOR 4 schedules, 2 outcomes",
        "exhaustive 10 schedules",
        "3 tasks stolen",
        "task 1: returned false",
    ] {
        assert!(text.contains(line), "{text}");
    }
    let schedule = text.rsplit_once("--replay ").unwrap().1.trim();
    let (ok, replay) = run(FILE, &["--replay", schedule]);
    assert!(!ok);
    assert!(
        replay.contains("replayed 7 steps") && replay.contains("task 1: returned false"),
        "{replay}"
    );
}

#[test]
fn bad_schedules_and_limits_are_errors() {
    for (args, msg) in [
        (["--replay", "1"], "not enabled"),
        (["--replay", "0"], "unfinished"),
        (["--replay", "0,!"], "bad replay"),
        (["--workers", "0"], "invalid worker"),
        (["--max-depth", "2"], "exceeded"),
        (["--max-executions", "1"], "exceeded"),
    ] {
        let (ok, text) = run(FILE, &args);
        assert!(!ok && text.contains(msg), "{args:?} {text}");
    }
}

#[test]
fn shared_accesses_and_successful_replay() {
    let file = "tests/fixtures/sim_fibers/shared.ves";
    let (ok, text) = run(file, &["--compare"]);
    assert!(
        !ok && text.contains("2 outcomes") && text.contains("returned false"),
        "{text}"
    );
    let (ok, text) = run(file, &["--replay", "0,0,1,1,0"]);
    assert!(ok, "{text}");
}

#[test]
fn live_native_shadow_is_strict_about_hardware_and_divergence() {
    const SHADOW: &str = "tests/fixtures/sim_fibers/shadow.ves";
    let check = |options: &[&str]| {
        let out = support::vesper()
            .args([
                "fuzz",
                SHADOW,
                "--target",
                "replacement",
                "--execs",
                "2",
                "--mpk",
            ])
            .args(options)
            .output()
            .unwrap();
        text(&out)
    };
    let (ok, text) = check(&[]);
    assert!(
        !ok && text.contains("--mpk requires --differential"),
        "{text}"
    );
    let (ok, text) = check(&["--differential", "replacement"]);
    assert!(
        !ok && text.contains("--mpk requires distinct replacement and legacy functions"),
        "{text}"
    );
    let (ok, text) = check(&["--differential", "legacy"]);
    if text.contains(NO_HARDWARE) {
        assert!(!ok, "{text}");
        assert!(!text.contains("both sides ran"), "{text}");
    } else {
        assert!(
            ok && text.contains("target coverage buffer write-protected"),
            "{text}"
        );
        let (ok, text) = check(&["--differential", "divergent"]);
        assert!(!ok && text.contains("divergence"), "{text}");
    }
}

#[test]
fn disjoint_children_collapse_to_one_schedule_and_the_worker_trace_replays() {
    let file = "tests/fixtures/sim_fibers/independent.ves";
    let (ok, text) = run(file, &["--compare", "--workers", "4"]);
    assert!(
        ok && text.contains("DPOR 1 schedule") && text.contains("exhaustive 10 schedules"),
        "{text}"
    );
    let schedule = text
        .lines()
        .next()
        .unwrap()
        .split_once("--replay ")
        .unwrap()
        .1;
    let (ok, text) = run(file, &["--replay", schedule]);
    assert!(ok && text.contains("replayed 7 steps"), "{text}");
    let (ok, text) = run(file, &["--entry", "missing"]);
    assert!(
        !ok && text.contains("unknown fiber 'not_a_function'"),
        "{text}"
    );
}
