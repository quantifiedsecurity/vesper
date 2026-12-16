//! Fuel preemption driven by SimPulse's run queue: every quantum is a
//! SimPulse dispatch, schedules are seed-determined and fair per round, and a
//! recorded journal replays the same interleaving.

use vesper_nexus::fuel::{RoundRobin, SliceEvent};
use vesper_nexus::guests::{BLOB_PLUGIN, scenario};
use vesper_nexus::{
    NexusConfig, NexusEngine, PluginError, ScheduledCall, SimPulseScheduler, TenantId, TenantUsage,
};
use vesper_simpulse::{Journal, TraceEvent};

const QUANTUM: u64 = 2_000;
const BUDGET: u64 = 50_000_000;

#[cfg(not(target_arch = "wasm32"))]
mod native_journal {
    use super::*;
    use vesper_nexus::SimPulseFault;
    use vesper_nexus::interpreter::{
        BAD_VERSION, BOUNDS, CONFIG, INVALID_JOURNAL, JOURNAL_CANCEL_REQUESTED,
        JOURNAL_CLOCK_ADVANCE, JOURNAL_DISPATCH, JOURNAL_FINISH, JOURNAL_IO_CANCELLED,
        JOURNAL_IO_COMPLETED, JOURNAL_IO_ERROR, JOURNAL_IO_SUCCESS, JOURNAL_MISMATCH,
        JOURNAL_SLEEP, JOURNAL_SPAWN, JOURNAL_SUBMIT_IO, JOURNAL_TASK_RUNNING,
        JOURNAL_TIMER_ELAPSED, JOURNAL_YIELD, JournalStep, OK, PREEMPTED, PluginEvent, PluginHost,
        PluginRequest, wasm_admit, wasm_cancel, wasm_destroy, wasm_host, wasm_inspect_replay,
        wasm_instantiate, wasm_play_journal, wasm_progress, wasm_record_journal,
    };
    use vesper_simpulse::{Error, IoResult, Simulator};

    const SLOTS: u64 = 4;
    const EMPTY: PluginEvent = PluginEvent {
        job: 0,
        tenant: 0,
        slice: 0,
        status: 0,
        consumed: 0,
        value: 0,
    };

    fn prepare(jobs: &[Job]) -> (PluginHost, Vec<PluginRequest>) {
        let bytes = wat::parse_str(BLOB_PLUGIN).unwrap();
        let mut host = wasm_host(&bytes, SLOTS).unwrap();
        let requests = jobs
            .iter()
            .map(|&(tenant, scenario, arg, budget)| PluginRequest {
                id: wasm_instantiate(&mut host, tenant, budget).unwrap(),
                scenario: u64::from(scenario),
                arg,
                quantum: QUANTUM,
                deadline: u64::MAX,
            })
            .collect::<Vec<_>>();
        wasm_admit(&mut host, &requests).unwrap();
        (host, requests)
    }

    fn compare_trace(actual: &[PluginEvent], expected: &Run) {
        assert_eq!(actual.len(), expected.trace.len());
        for (event, original) in actual.iter().zip(&expected.trace) {
            let tenant = event.tenant;
            let slice = event.slice.try_into().unwrap();
            let observed = match event.status {
                PREEMPTED => SliceEvent::Preempted { tenant, slice },
                OK => {
                    assert_eq!(expected.results[event.job as usize], Ok(event.value as i64));
                    SliceEvent::Completed { tenant, slice }
                }
                _ => SliceEvent::Trapped { tenant, slice },
            };
            assert_eq!(observed, *original);
        }
    }

    fn blank_step() -> JournalStep {
        JournalStep {
            kind: 0,
            code: 0,
            job: 0,
            tenant: 0,
            task: 0,
            round: 0,
            index: 0,
            expected: Default::default(),
            expected_kind: 0,
            expected_task: 0,
            expected_at_ns: 0,
            expected_round: 0,
            expected_completion: 0,
            expected_result_kind: 0,
            expected_result_value: 0,
        }
    }

    fn fields(event: &TraceEvent) -> (u64, u64, u64, u64) {
        match event {
            TraceEvent::Spawn { task, at_ns } => (JOURNAL_SPAWN, task.get(), *at_ns, 0),
            TraceEvent::Dispatch { task, at_ns, round } => {
                (JOURNAL_DISPATCH, task.get(), *at_ns, *round)
            }
            TraceEvent::Yield { task, at_ns } => (JOURNAL_YIELD, task.get(), *at_ns, 0),
            TraceEvent::Finish { task, at_ns } => (JOURNAL_FINISH, task.get(), *at_ns, 0),
            TraceEvent::Sleep {
                task, deadline_ns, ..
            } => (JOURNAL_SLEEP, task.get(), *deadline_ns, 0),
            TraceEvent::ClockAdvance { from_ns, to_ns } => {
                (JOURNAL_CLOCK_ADVANCE, 0, *from_ns, *to_ns)
            }
            TraceEvent::SubmitIo {
                task, scheduled, ..
            } => (
                JOURNAL_SUBMIT_IO,
                task.get(),
                scheduled.map_or(0, |(time, _)| time),
                u64::from(scheduled.is_some()),
            ),
            TraceEvent::TimerElapsed { task, at_ns, .. } => {
                (JOURNAL_TIMER_ELAPSED, task.get(), *at_ns, 0)
            }
            TraceEvent::IoCompleted { task, at_ns, .. } => {
                (JOURNAL_IO_COMPLETED, task.get(), *at_ns, 0)
            }
            TraceEvent::CancelRequested { task, at_ns } => {
                (JOURNAL_CANCEL_REQUESTED, task.get(), *at_ns, 0)
            }
        }
    }

    fn completion_fields(event: &TraceEvent) -> (u64, u64, u64) {
        let (completion, result) = match event {
            TraceEvent::SubmitIo {
                completion,
                scheduled,
                ..
            } => (completion, scheduled.map(|(_, result)| result)),
            TraceEvent::IoCompleted {
                completion, result, ..
            } => (completion, Some(*result)),
            TraceEvent::Sleep { completion, .. } | TraceEvent::TimerElapsed { completion, .. } => {
                (completion, None)
            }
            _ => return (0, 0, 0),
        };
        let id = completion.get();
        match result {
            None => (id, 0, 0),
            Some(IoResult::Success { bytes }) => (id, JOURNAL_IO_SUCCESS, bytes),
            Some(IoResult::Error { code }) => (id, JOURNAL_IO_ERROR, i64::from(code) as u64),
            Some(IoResult::Cancelled) => (id, JOURNAL_IO_CANCELLED, 0),
        }
    }

    fn compare_fault(step: &JournalStep, fault: &SimPulseFault) {
        let error = match fault {
            SimPulseFault::Spawn { job, error } => {
                assert_eq!((step.kind, step.job), (JOURNAL_SPAWN, *job as u64));
                error
            }
            SimPulseFault::Dispatch(error) => {
                assert_eq!(step.kind, JOURNAL_DISPATCH);
                error
            }
            SimPulseFault::Yield { task, error } => {
                assert_eq!((step.kind, step.task), (JOURNAL_YIELD, task.get()));
                error
            }
            SimPulseFault::Finish { task, error } => {
                assert_eq!((step.kind, step.task), (JOURNAL_FINISH, task.get()));
                error
            }
        };
        match error {
            Error::ReplayMismatch {
                index,
                expected,
                actual,
            } => {
                assert_eq!((step.code, step.index), (JOURNAL_MISMATCH, *index as u64));
                assert_eq!((step.kind, step.task, 0, step.round), fields(actual));
                assert_eq!(step.expected.get(), expected.is_some());
                if let Some(expected) = expected {
                    assert_eq!(
                        (
                            step.expected_kind,
                            step.expected_task,
                            step.expected_at_ns,
                            step.expected_round
                        ),
                        fields(expected)
                    );
                    assert_eq!(
                        (
                            step.expected_completion,
                            step.expected_result_kind,
                            step.expected_result_value
                        ),
                        completion_fields(expected)
                    );
                }
            }
            Error::TaskStillRunning(task) => {
                assert_eq!((step.code, step.task), (JOURNAL_TASK_RUNNING, task.get()));
            }
            other => panic!("{other:?}"),
        }
    }

    fn inspect(jobs: &[Job], journal: &Journal) -> Vec<JournalStep> {
        let mut reference = SimPulseScheduler::replay(journal.clone()).unwrap();
        let expected = run_with(jobs, &mut reference);
        let (mut host, requests) = prepare(jobs);
        let mut trace = vec![EMPTY; expected.trace.len()];
        // A slice has one dispatch and one settlement at most. The final
        // poll can also fail if the last settlement was rejected.
        const MAX_TRANSITIONS_PER_SLICE: usize = 2;
        let mut steps =
            vec![blank_step(); jobs.len() + trace.len() * MAX_TRANSITIONS_PER_SLICE + 1];
        let json = journal.to_json().unwrap();
        let result =
            wasm_inspect_replay(&mut host, json.as_bytes(), &mut trace, &mut steps).unwrap();
        assert_eq!(result.count as usize, trace.len());
        compare_trace(&trace, &expected);
        assert_eq!(result.complete.get(), reference.is_complete());
        assert_eq!(result.faults as usize, reference.faults().len());
        assert_eq!(
            wasm_progress(&host).violations,
            u64::from(expected.violations)
        );
        let remaining = match reference.finish_replay() {
            Ok(()) => 0,
            Err(Error::ReplayUnconsumed { remaining }) => remaining,
            other => panic!("{other:?}"),
        };
        assert_eq!(result.unconsumed as usize, remaining);
        assert!(result.steps as usize <= steps.len());
        steps.truncate(result.steps as usize);
        let mut faults = reference.faults().iter();
        let mut dispatches = reference.dispatches().iter();
        let mut cursor = 0;
        for step in &steps {
            if step.kind == JOURNAL_SPAWN {
                let task = reference.task_of(step.job as usize).map(|id| id.get());
                assert_eq!(task, (step.code == OK).then_some(step.task));
                assert_eq!(step.tenant, jobs[step.job as usize].0);
            }
            if step.code != OK {
                compare_fault(step, faults.next().unwrap());
                continue;
            }
            assert_eq!(step.index as usize, cursor);
            assert_eq!(
                (step.kind, step.task, 0, step.round),
                fields(&journal.events[cursor])
            );
            cursor += 1;
            if step.kind == JOURNAL_DISPATCH {
                let (task, tenant) = dispatches.next().unwrap();
                assert_eq!((step.task, step.tenant), (task.get(), *tenant));
            }
        }
        assert!(faults.next().is_none() && dispatches.next().is_none());
        assert_eq!(cursor + remaining, journal.events.len());
        for (r, usage) in requests.into_iter().zip(expected.usage) {
            let state = wasm_destroy(&mut host, r.id).unwrap();
            assert_eq!(state.consumed, usage.fuel_consumed);
        }
        steps
    }

    #[test]
    fn inspection_reports_the_exact_rejected_transitions() {
        let short = [(71, scenario::HAPPY, 0, BUDGET)];
        let long = [(71, scenario::SPIN, 700, BUDGET)];
        let mut recorder = SimPulseScheduler::new(5);
        run_with(&long, &mut recorder);
        let journal = recorder.journal();
        inspect(&long, journal);
        let rejected = inspect(&short, journal);
        assert!(
            rejected
                .iter()
                .any(|s| s.kind == JOURNAL_FINISH && s.code == JOURNAL_MISMATCH)
        );
        assert!(rejected.iter().any(|s| s.code == JOURNAL_TASK_RUNNING));
        let mut brief = SimPulseScheduler::new(5);
        run_with(&short, &mut brief);
        let rejected = inspect(&long, brief.journal());
        assert!(
            rejected
                .iter()
                .any(|s| s.kind == JOURNAL_YIELD && s.code == JOURNAL_MISMATCH)
        );
        for prefix in [0, 1] {
            let mut truncated = journal.clone();
            truncated.events.truncate(prefix);
            let rejected = inspect(&long, &truncated);
            assert_eq!(rejected[prefix].code, JOURNAL_MISMATCH);
            assert!(!rejected[prefix].expected.get());
        }
        let mut changed = journal.clone();
        let TraceEvent::Dispatch { round, at_ns, .. } = &mut changed.events[1] else {
            panic!()
        };
        *round += 1;
        *at_ns += 1;
        inspect(&long, &changed);
    }

    #[test]
    fn simulator_events_report_exact_replay_mismatches_and_unconsumed_tails() {
        let mut sim = Simulator::new(5);
        let id = sim.spawn(()).unwrap();
        let token = sim.next_task().unwrap().unwrap();
        sim.sleep(token, 77).unwrap();
        for result in [
            IoResult::Success { bytes: u64::MAX },
            IoResult::Error { code: i32::MIN },
            IoResult::Error { code: i32::MAX },
            IoResult::Cancelled,
        ] {
            let token = sim.next_task().unwrap().unwrap();
            sim.schedule_io(token, 42, result).unwrap();
        }
        let token = sim.next_task().unwrap().unwrap();
        let pending = sim.park_io(token).unwrap();
        sim.request_cancel(id).unwrap();
        sim.complete_io(pending, IoResult::Error { code: -5 })
            .unwrap();
        let token = sim.next_task().unwrap().unwrap();
        sim.finish(token).unwrap();

        let jobs = [(71, scenario::HAPPY, 0, BUDGET)];
        // Nexus can reproduce the initial spawn and dispatch, then it
        // finishes instead of sleeping. The replay cursor must not advance.
        inspect(&jobs, sim.journal());
        let mut recorder = SimPulseScheduler::new(5);
        run_with(&jobs, &mut recorder);
        let mut tail = recorder.journal().clone();
        tail.events.extend(sim.journal().events.iter().cloned());
        assert!(inspect(&jobs, &tail).iter().all(|s| s.code == OK));
        for event in &sim.journal().events {
            if matches!(
                event,
                TraceEvent::Spawn { .. } | TraceEvent::Dispatch { .. } | TraceEvent::Finish { .. }
            ) {
                continue;
            }
            let mut changed = recorder.journal().clone();
            *changed.events.last_mut().unwrap() = event.clone();
            let steps = inspect(&jobs, &changed);
            assert!(
                steps
                    .iter()
                    .any(|step| step.code == JOURNAL_MISMATCH && step.kind == JOURNAL_FINISH)
            );
        }
    }

    #[test]
    fn noncanonical_optional_fields_follow_the_simulator() {
        let jobs = [(71, scenario::HAPPY, 0, BUDGET)];
        for event in [
            r#"{"SubmitIo":{"task":1,"completion":1}}"#,
            r#"{"IoCompleted":{"task":1,"completion":1,"at_ns":1,"result":{"Cancelled":null}}}"#,
        ] {
            let json = format!(r#"{{"version":1,"seed":0,"events":[{event}]}}"#);
            let journal = Journal::from_json(&json).unwrap();
            let expected = inspect(&jobs, &journal);
            let (mut host, requests) = prepare(&jobs);
            let mut steps = vec![blank_step(); expected.len()];
            let report =
                wasm_inspect_replay(&mut host, json.as_bytes(), &mut [EMPTY], &mut steps).unwrap();
            assert_eq!(report.steps as usize, steps.len());
            assert_eq!(steps, expected);
            for r in requests {
                wasm_destroy(&mut host, r.id).unwrap();
            }
        }
    }

    #[test]
    fn invalid_completion_events_preserve_the_ready_queue() {
        let (mut host, _) = prepare(&SPINS);
        let initial = wasm_progress(&host);
        for event in [
            r#"{"Sleep":{"task":1,"completion":1,"at_ns":1}}"#,
            r#"{"TimerElapsed":{"task":1,"at_ns":1}}"#,
            r#"{"ClockAdvance":{"from_ns":1,"to_ns":2,"task":1}}"#,
            r#"{"SubmitIo":{"task":1,"completion":1,"scheduled":[0]}}"#,
            r#"{"SubmitIo":{"task":1,"completion":1,"scheduled":[0,{"Error":{"code":-2147483649}}]}}"#,
            r#"{"SubmitIo":{"task":1,"completion":1,"scheduled":[0,{"Success":{"bytes":-1}}]}}"#,
            r#"{"SubmitIo":{"task":1,"completion":1,"unknown":null}}"#,
            r#"{"IoCompleted":{"task":1,"completion":1,"at_ns":1,"result":{"Error":{"code":2147483648}}}}"#,
            r#"{"IoCompleted":{"task":1,"completion":1,"at_ns":1,"result":{"Error":{"code":-0}}}}"#,
            r#"{"IoCompleted":{"task":1,"completion":1,"at_ns":1,"result":{"Error":{"code":-1.0}}}}"#,
            r#"{"IoCompleted":{"task":1,"completion":1,"at_ns":1,"result":{"Error":{"code":-2e1}}}}"#,
            r#"{"IoCompleted":{"task":1,"completion":1,"at_ns":1,"result":"Unknown"}}"#,
            r#"{"CancelRequested":{"task":1,"at_ns":1,"at_ns":2}}"#,
        ] {
            let json = format!(r#"{{"version":1,"seed":0,"events":[{event}]}}"#);
            assert!(Journal::from_json(&json).is_err(), "{json}");
            assert_eq!(
                wasm_play_journal(&mut host, json.as_bytes(), &mut []),
                Err(INVALID_JOURNAL),
                "{json}"
            );
            assert_eq!(wasm_progress(&host), initial);
        }
    }

    #[test]
    fn short_inspection_buffers_keep_the_prefix_and_leave_dispatch_unchanged() {
        let mut recorder = SimPulseScheduler::new(42);
        let expected = run_with(&JOBS, &mut recorder);
        let steps = inspect(&JOBS, recorder.journal());
        let source = recorder.journal().to_json().unwrap();
        for limit in [0, 1, steps.len() - 1] {
            let (mut host, requests) = prepare(&JOBS);
            let mut trace = vec![EMPTY; expected.trace.len()];
            let mut prefix = vec![blank_step(); limit];
            let result =
                wasm_inspect_replay(&mut host, source.as_bytes(), &mut trace, &mut prefix).unwrap();
            assert_eq!(result.steps as usize, steps.len());
            assert_eq!(prefix, steps[..limit]);
            compare_trace(&trace, &expected);
            for r in requests {
                wasm_destroy(&mut host, r.id).unwrap();
            }
        }
    }

    #[test]
    fn recorded_json_is_byte_identical_and_replays_in_both_directions() {
        for seed in [0, 7, 111, u64::MAX] {
            let mut reference = SimPulseScheduler::new(seed);
            let expected = run_with(&JOBS, &mut reference);
            let json = reference.journal().to_json().unwrap();
            let (mut host, requests) = prepare(&JOBS);
            let mut recorded = vec![EMPTY; expected.trace.len()];
            let bytes = wasm_record_journal(&mut host, seed, &mut recorded).unwrap();
            let text = std::str::from_utf8(&bytes).unwrap();
            assert_eq!(text, json);
            compare_trace(&recorded, &expected);
            let journal = Journal::from_json(text).unwrap();
            let mut rust = SimPulseScheduler::replay(journal).unwrap();
            assert_eq!(run_with(&JOBS, &mut rust).trace, expected.trace);
            rust.finish_replay().unwrap();
            let (mut other, _) = prepare(&JOBS);
            let mut trace = vec![EMPTY; expected.trace.len()];
            let result = wasm_play_journal(&mut other, json.as_bytes(), &mut trace).unwrap();
            assert_eq!((result.faults, result.unconsumed), (0, 0));
            assert_eq!(result.count as usize, expected.trace.len());
            assert_eq!(trace, recorded);
            for (r, usage) in requests.into_iter().zip(expected.usage) {
                let state = wasm_destroy(&mut host, r.id).unwrap();
                assert_eq!(state, wasm_destroy(&mut other, r.id).unwrap());
                assert_eq!(state.consumed, usage.fuel_consumed);
            }
        }
    }

    #[test]
    fn changed_work_recovers_like_the_simpulse_replayer() {
        let mut recorder = SimPulseScheduler::new(3);
        run_with(&SPINS, &mut recorder);
        let jobs = [
            (1, scenario::SPIN, 2000, BUDGET),
            (2, scenario::SPIN, 9000, BUDGET),
            SPINS[2],
        ];
        let json = recorder.journal().to_json().unwrap();
        let mut reference = SimPulseScheduler::replay(recorder.journal().clone()).unwrap();
        let expected = run_with(&jobs, &mut reference);
        let (mut host, requests) = prepare(&jobs);
        let mut trace = vec![EMPTY; expected.trace.len()];
        let result = wasm_play_journal(&mut host, json.as_bytes(), &mut trace).unwrap();
        assert!(result.faults > 0 && result.unconsumed > 0);
        assert_eq!(result.faults as usize, reference.faults().len());
        let progress = wasm_progress(&host);
        assert_eq!(progress.remaining, 0);
        assert_eq!(progress.violations, u64::from(expected.violations));
        compare_trace(&trace, &expected);
        for (r, usage) in requests.into_iter().zip(expected.usage) {
            let state = wasm_destroy(&mut host, r.id).unwrap();
            assert_eq!(state.consumed, usage.fuel_consumed);
        }
    }

    #[test]
    fn empty_and_cancelled_batches_keep_distinct_journal_states() {
        let (mut host, _) = prepare(&[]);
        let empty = SimPulseScheduler::new(7).journal().to_json().unwrap();
        assert_eq!(
            wasm_record_journal(&mut host, 7, &mut []).unwrap(),
            empty.as_bytes()
        );
        let body = br#"{ "events": [], "seed": 7, "version": 1 }"#;
        assert_eq!(
            wasm_play_journal(&mut host, body, &mut []).unwrap().count,
            0
        );
        let (mut host, _) = prepare(&SPINS);
        assert_eq!(wasm_cancel(&mut host) as usize, SPINS.len());
        assert_eq!(wasm_record_journal(&mut host, 7, &mut []), Err(CONFIG));
    }

    #[test]
    fn malformed_journals_do_not_advance_the_batch() {
        let (mut host, _) = prepare(&SPINS);
        let initial = wasm_progress(&host);
        for text in [
            "{}",
            r#"{"version":1,"version":1,"events":[]}"#,
            r#"{"version":1,"seed":-1,"events":[]}"#,
            r#"{"version":4294967296,"seed":0,"events":[]}"#,
            r#"{"version":1,"seed":18446744073709551616,"events":[]}"#,
            r#"{"version":1,"seed":0,"events":[{"Spawn":{"at_ns":0}}]}"#,
            r#"{"version":1,"seed":0,"events":[{"Dispatch":{"at_ns":0,"task":1}}]}"#,
            r#"{"version":1,"seed":0,"events":[{"Yield":{"at_ns":0,"task":1,"x":2}}]}"#,
            r#"{"version":1,"seed":0,"events":[{"Unknown":{"at_ns":0,"task":1}}]}"#,
        ] {
            assert!(Journal::from_json(text).is_err());
            assert_eq!(
                wasm_play_journal(&mut host, text.as_bytes(), &mut []),
                Err(INVALID_JOURNAL)
            );
        }
        let text = br#"{"version":2,"seed":0,"events":[]}"#;
        assert_eq!(
            wasm_play_journal(&mut host, text, &mut []),
            Err(BAD_VERSION)
        );
        assert_eq!(wasm_progress(&host), initial);
        assert_eq!(wasm_record_journal(&mut host, 1, &mut [EMPTY]), Err(BOUNDS));
        assert_eq!(wasm_progress(&host).remaining, 0);
    }
}

/// (tenant, scenario, arg, budget)
type Job = (TenantId, u32, u64, u64);

const SPINS: [Job; 3] = [
    (1, scenario::SPIN, 12_000, BUDGET),
    (2, scenario::SPIN, 3_000, BUDGET),
    (3, scenario::SPIN, 7_000, BUDGET),
];

#[cfg(not(target_arch = "wasm32"))]
const JOBS: [Job; 5] = [
    SPINS[0],
    SPINS[1],
    SPINS[2],
    (4, scenario::HAPPY, 0, BUDGET),
    (5, scenario::SPIN, 50000, 30000),
];

struct Run {
    results: Vec<Result<i64, PluginError>>,
    usage: Vec<TenantUsage>,
    trace: Vec<SliceEvent>,
    violations: u32,
}

fn calls(e: &mut NexusEngine, jobs: &[Job]) -> Vec<ScheduledCall> {
    let c = e.compile(BLOB_PLUGIN.as_bytes()).unwrap();
    jobs.iter()
        .map(|&(tenant, scenario, arg, budget)| ScheduledCall {
            instance: e.instantiate_with_fuel(&c, tenant, budget).unwrap(),
            scenario,
            arg,
            quantum: QUANTUM,
        })
        .collect()
}

fn run_with<S: vesper_nexus::QuantumScheduler>(jobs: &[Job], scheduler: &mut S) -> Run {
    let mut e = NexusEngine::new(NexusConfig::default()).unwrap();
    let calls = calls(&mut e, jobs);
    let run = e.run_scheduled(calls, scheduler).unwrap();
    let violations = run.scheduler_violations;
    let trace = run.trace;
    let mut results = Vec::new();
    let mut usage = Vec::new();
    for o in run.outcomes {
        results.push(o.result);
        usage.push(o.usage);
        e.destroy_instance(o.instance);
    }
    assert_eq!(e.leaked_instances(), 0);
    Run {
        results,
        usage,
        trace,
        violations,
    }
}

fn tenant_of(e: &SliceEvent) -> TenantId {
    match *e {
        SliceEvent::Preempted { tenant, .. }
        | SliceEvent::Completed { tenant, .. }
        | SliceEvent::Trapped { tenant, .. } => tenant,
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn native_round_robin_and_simpulse_match_every_slice() {
    use vesper_nexus::interpreter::{
        BOUNDS, CONFIG, OK, OUT_OF_FUEL, PREEMPTED, PluginCall, PluginEvent, wasm_schedule,
    };
    const SLOTS: u64 = 4;
    const EMPTY: PluginEvent = PluginEvent {
        job: 0,
        tenant: 0,
        slice: 0,
        status: 0,
        consumed: 0,
        value: 0,
    };
    let bytes = wat::parse_str(BLOB_PLUGIN).unwrap();
    let mut calls = JOBS.map(|(tenant, scenario, arg, budget)| PluginCall {
        tenant,
        scenario: u64::from(scenario),
        arg,
        budget,
        quantum: QUANTUM,
        deadline: u64::MAX,
    });
    for (seeded, seed) in [(false, 0), (true, 0), (true, 7), (true, 111)] {
        let expected = if seeded {
            run_with(&JOBS, &mut SimPulseScheduler::new(seed))
        } else {
            run_with(&JOBS, &mut RoundRobin::with_capacity(JOBS.len()))
        };
        let mut trace = vec![EMPTY; expected.trace.len()];
        let run = wasm_schedule(&bytes, &calls, SLOTS, seeded, seed, &mut trace);
        assert_eq!(run.status, OK);
        assert_eq!(run.count as usize, expected.trace.len());
        let mut previous = [0; JOBS.len()];
        for (actual, event) in trace.iter().zip(expected.trace) {
            let id = actual.job as usize;
            assert_eq!(actual.tenant, JOBS[id].0);
            assert_eq!(actual.tenant, tenant_of(&event));
            assert!(actual.consumed > previous[id]);
            previous[id] = actual.consumed;
            let (slice, status) = match event {
                SliceEvent::Preempted { slice, .. } => (slice, PREEMPTED),
                SliceEvent::Completed { slice, .. } => {
                    assert_eq!(actual.value, *expected.results[id].as_ref().unwrap() as u64);
                    (slice, OK)
                }
                SliceEvent::Trapped { slice, .. } => {
                    assert_eq!(expected.results[id], Err(PluginError::OutOfFuel));
                    (slice, OUT_OF_FUEL)
                }
            };
            assert_eq!(actual.slice, u64::from(slice));
            assert_eq!(actual.status, status);
        }
        for (fuel, usage) in previous.into_iter().zip(expected.usage) {
            assert_eq!(fuel, usage.fuel_consumed);
        }
    }
    let mut trace = [EMPTY; 1];
    assert_eq!(
        wasm_schedule(&bytes, &calls, SLOTS, true, 7, &mut trace).status,
        BOUNDS
    );
    assert_eq!(trace[0].slice, 1);
    trace[0] = EMPTY;
    calls[1].tenant = calls[0].tenant;
    assert_eq!(
        wasm_schedule(&bytes, &calls, SLOTS, false, 0, &mut trace).status,
        CONFIG
    );
    calls[1].tenant = JOBS[1].0;
    calls[1].quantum = 0;
    assert_eq!(
        wasm_schedule(&bytes, &calls, SLOTS, true, 7, &mut trace).status,
        CONFIG
    );
    assert_eq!(trace[0].slice, 0);
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn replay_drives_live_interpreter_jobs_slice_for_slice() {
    use vesper_nexus::QuantumScheduler;
    use vesper_nexus::interpreter::{
        BlobSlot, FINISHED, OK, OUT_OF_FUEL, PREEMPTED, PluginEvent, PluginRequest, wasm_admit,
        wasm_destroy, wasm_host, wasm_instantiate, wasm_job, wasm_poll, wasm_progress, wasm_replay,
    };
    let bytes = wat::parse_str(BLOB_PLUGIN).unwrap();
    for seed in [0, 7, 111] {
        let mut recorded = SimPulseScheduler::new(seed);
        let run = run_with(&JOBS, &mut recorded);
        let journal = Journal::from_json(&recorded.journal().to_json().unwrap()).unwrap();
        let mut scheduler = SimPulseScheduler::replay(journal).unwrap();
        let mut choices = Vec::new();
        let mut events = Vec::new();
        let mut jobs: Vec<_> = JOBS
            .iter()
            .enumerate()
            .map(|(index, &(tenant, scenario, arg, budget))| {
                scheduler.admit(index, tenant);
                let job =
                    wasm_job(&bytes, &[u64::from(scenario), arg], budget, tenant, QUANTUM).unwrap();
                (job, [BlobSlot::vacant(); 4], [BlobSlot::vacant(); 4])
            })
            .collect();
        let mut slices = [0u32; JOBS.len()];
        for event in &run.trace {
            let (token, index) = scheduler.next_job().unwrap();
            let (job, blobs, tickets) = &mut jobs[index];
            let actual = wasm_poll(job, blobs, tickets);
            slices[index] += 1;
            choices.push(index as u64);
            events.push(PluginEvent {
                job: index as u64,
                tenant: tenant_of(event),
                slice: u64::from(slices[index]),
                status: actual.status,
                value: actual.value,
                consumed: actual.consumed,
            });
            assert_eq!(tenant_of(event), JOBS[index].0);
            match event {
                SliceEvent::Preempted { slice, .. } => {
                    assert_eq!(actual.status, PREEMPTED, "{event:?} {actual:?}");
                    assert_eq!(*slice, slices[index]);
                    scheduler.preempted(token);
                }
                SliceEvent::Completed { .. } | SliceEvent::Trapped { .. } => {
                    match &run.results[index] {
                        Ok(value) => {
                            assert_eq!(actual.status, OK);
                            assert_eq!(actual.value, *value as u64);
                        }
                        Err(PluginError::OutOfFuel) => assert_eq!(actual.status, OUT_OF_FUEL),
                        Err(other) => panic!("{other:?}"),
                    }
                    assert_eq!(actual.consumed, run.usage[index].fuel_consumed);
                    assert_eq!(slices[index], run.usage[index].slices);
                    assert_eq!(wasm_poll(job, blobs, tickets).status, FINISHED);
                    scheduler.finished(token);
                }
            }
        }
        assert!(scheduler.next_job().is_none());
        assert!(scheduler.faults().is_empty());
        scheduler.finish_replay().unwrap();

        // Replay the same scheduler decisions on one shared, reusable
        // host. Every intermediate fuel sample must match isolated jobs.
        let mut host = wasm_host(&bytes, 4).unwrap();
        let requests = JOBS.map(|(tenant, scenario, arg, budget)| PluginRequest {
            id: wasm_instantiate(&mut host, tenant, budget).unwrap(),
            scenario: u64::from(scenario),
            arg,
            quantum: QUANTUM,
            deadline: u64::MAX,
        });
        wasm_admit(&mut host, &requests).unwrap();
        assert_eq!(
            wasm_replay(&mut host, &choices, &events),
            Ok(events.len() as u64)
        );
        let progress = wasm_progress(&host);
        assert_eq!((progress.remaining, progress.violations), (0, 0));
        for (request, usage) in requests.into_iter().zip(run.usage) {
            let state = wasm_destroy(&mut host, request.id).unwrap();
            assert_eq!(state.consumed, usage.fuel_consumed);
            assert_eq!(state.tenant, usage.tenant);
        }
    }
}

#[test]
fn every_quantum_is_a_simpulse_dispatch() {
    let mut sched = SimPulseScheduler::new(7);
    let run = run_with(&SPINS, &mut sched);
    assert_eq!(run.violations, 0);
    assert!(sched.faults().is_empty(), "{:?}", sched.faults());
    assert!(sched.is_complete());
    assert_eq!(run.results, vec![Ok(12_000), Ok(3_000), Ok(7_000)]);
    // One SimPulse dispatch per slice, naming the tenant that ran it.
    assert_eq!(sched.dispatches().len(), run.trace.len());
    for ((_, tenant), event) in sched.dispatches().iter().zip(&run.trace) {
        assert_eq!(*tenant, tenant_of(event));
    }
    // The journal records the same thing: a Dispatch per slice, a Yield per
    // preemption and a Finish per job.
    let events = &sched.journal().events;
    let count = |f: fn(&TraceEvent) -> bool| events.iter().filter(|e| f(e)).count();
    assert_eq!(count(|e| matches!(e, TraceEvent::Spawn { .. })), 3);
    assert_eq!(
        count(|e| matches!(e, TraceEvent::Dispatch { .. })),
        run.trace.len()
    );
    assert_eq!(
        count(|e| matches!(e, TraceEvent::Yield { .. })),
        run.trace
            .iter()
            .filter(|e| matches!(e, SliceEvent::Preempted { .. }))
            .count()
    );
    assert_eq!(count(|e| matches!(e, TraceEvent::Finish { .. })), 3);
}

#[test]
fn rounds_are_fair_while_tenants_are_runnable() {
    for seed in 0..8 {
        let mut sched = SimPulseScheduler::new(seed);
        let run = run_with(&SPINS, &mut sched);
        // While all three tenants are runnable, no tenant is ever more than
        // one quantum ahead of another (SimPulse runs each ready task once
        // per round, in a seeded order).
        let mut slices = [0i64; 4];
        let mut finished = false;
        for e in &run.trace {
            if finished {
                break;
            }
            slices[tenant_of(e) as usize] += 1;
            let (lo, hi) = (slices[1..].iter().min(), slices[1..].iter().max());
            assert!(
                hi.unwrap() - lo.unwrap() <= 1,
                "seed {seed}: {:?}",
                run.trace
            );
            finished = matches!(e, SliceEvent::Completed { .. });
        }
    }
}

#[test]
fn the_seed_decides_the_interleaving_but_not_the_results() {
    let reference = run_with(&SPINS, &mut RoundRobin::with_capacity(3));
    let mut orders = std::collections::BTreeSet::new();
    for seed in 0..16 {
        let a = run_with(&SPINS, &mut SimPulseScheduler::new(seed));
        let b = run_with(&SPINS, &mut SimPulseScheduler::new(seed));
        // Same seed: identical schedule.
        assert_eq!(a.trace, b.trace, "seed {seed}");
        // Any seed: the same results, slices and fuel per job as round robin;
        // preemption is transparent to the guests.
        assert_eq!(a.results, reference.results);
        assert_eq!(a.usage, reference.usage);
        orders.insert(a.trace.iter().map(tenant_of).collect::<Vec<_>>());
    }
    assert!(
        orders.len() > 1,
        "every seed produced the same interleaving"
    );
}

#[test]
fn a_recorded_journal_replays_the_same_schedule() {
    let mut recorder = SimPulseScheduler::new(0xC0FFEE);
    let recorded = run_with(&SPINS, &mut recorder);
    let journal: Journal = Journal::from_json(&recorder.journal().to_json().unwrap()).unwrap();

    let mut replayer = SimPulseScheduler::replay(journal).unwrap();
    let replayed = run_with(&SPINS, &mut replayer);
    assert!(replayer.faults().is_empty(), "{:?}", replayer.faults());
    assert_eq!(replayer.finish_replay(), Ok(()));
    assert_eq!(replayed.trace, recorded.trace);
    assert_eq!(replayed.usage, recorded.usage);
    assert_eq!(replayed.results, recorded.results);
}

#[test]
fn a_diverging_replay_is_reported_and_every_job_still_finishes() {
    let mut recorder = SimPulseScheduler::new(3);
    run_with(&SPINS, &mut recorder);
    let journal = recorder.journal().clone();

    // Same tenants, different work: the slice counts no longer match the
    // journal, so SimPulse rejects a transition.
    let jobs = [
        (1, scenario::SPIN, 2_000, BUDGET),
        (2, scenario::SPIN, 9_000, BUDGET),
        (3, scenario::SPIN, 7_000, BUDGET),
    ];
    let mut replayer = SimPulseScheduler::replay(journal).unwrap();
    let run = run_with(&jobs, &mut replayer);
    assert!(!replayer.faults().is_empty());
    assert!(run.violations > 0);
    // The engine drained the remaining jobs; nobody was stranded.
    assert_eq!(run.results, vec![Ok(2_000), Ok(9_000), Ok(7_000)]);
}

#[test]
fn traps_leave_the_run_queue() {
    let jobs = [
        (1, scenario::FOREVER, 0, 20_000),
        (2, scenario::SPIN, 4_000, BUDGET),
        (3, scenario::DOUBLE_DROP, 0, BUDGET),
    ];
    let mut sched = SimPulseScheduler::new(11);
    let run = run_with(&jobs, &mut sched);
    assert_eq!(run.violations, 0);
    assert!(sched.faults().is_empty(), "{:?}", sched.faults());
    assert!(sched.is_complete());
    assert_eq!(run.results[0], Err(PluginError::OutOfFuel));
    assert_eq!(run.results[1], Ok(4_000));
    assert!(matches!(run.results[2], Err(PluginError::GuestTrap(_))));
    // The out-of-fuel tenant ran about budget / quantum slices.
    assert!(run.usage[0].slices >= 10 && run.usage[0].slices <= 11);
    let trapped = run
        .trace
        .iter()
        .filter(|e| matches!(e, SliceEvent::Trapped { .. }))
        .count();
    assert_eq!(trapped, 2);
}
