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
    use vesper_nexus::interpreter::{
        BAD_VERSION, BOUNDS, CONFIG, INVALID_JOURNAL, OK, PREEMPTED, PluginEvent, PluginHost,
        PluginRequest, wasm_admit, wasm_cancel, wasm_destroy, wasm_host, wasm_instantiate,
        wasm_play_journal, wasm_progress, wasm_record_journal,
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
