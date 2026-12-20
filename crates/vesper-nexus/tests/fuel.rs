//! Fuel quanta: guests are preempted after each quantum, resumed on their
//! next turn, and the schedule and accounting are identical across runs.

use vesper_nexus::fuel::{QuantumScheduler, RoundRobin, SliceEvent};
use vesper_nexus::guests::{BLOB_PLUGIN, scenario};
use vesper_nexus::{NexusConfig, NexusEngine, PluginError, ScheduledCall, TenantUsage};

const QUANTUM: u64 = 2_000;

#[cfg(not(target_arch = "wasm32"))]
mod hosted {
    use super::*;
    use vesper_nexus::interpreter::{
        BATCH_ACTIVE, CONFIG, EPOCH_DEADLINE, FINISHED, MAX_PLAN_OFFERS, OK, PLAN_FINISHED,
        PLAN_NONE, PLAN_PREEMPTED, POISONED, PREEMPTED, PluginEvent, PluginHost, PluginRequest,
        REPLAY_MISMATCH, wasm_admit, wasm_call, wasm_cancel, wasm_destroy, wasm_dispatch,
        wasm_drain, wasm_epoch, wasm_epoch_host, wasm_host, wasm_instantiate, wasm_progress,
        wasm_replay, wasm_run_plan, wasm_state,
    };

    const EMPTY: PluginEvent = PluginEvent {
        job: 0,
        tenant: 0,
        slice: 0,
        status: FINISHED,
        consumed: 0,
        value: 0,
    };
    const BUDGET: u64 = 10_000_000;
    const SLOTS: u64 = 4;
    const IDLE: u64 = u64::MAX;
    const NO_DEADLINE: u64 = u64::MAX;
    const TENANTS: [u64; 2] = [1, 2];
    const SPINS: [u64; 2] = [3_000, 30_000];

    fn prepared() -> (PluginHost, [PluginRequest; 2]) {
        let bytes = wat::parse_str(BLOB_PLUGIN).unwrap();
        let mut host = wasm_host(&bytes, SLOTS).unwrap();
        let requests = std::array::from_fn(|i| PluginRequest {
            id: wasm_instantiate(&mut host, TENANTS[i], BUDGET).unwrap(),
            scenario: u64::from(scenario::SPIN),
            arg: SPINS[i],
            quantum: QUANTUM,
            deadline: NO_DEADLINE,
        });
        (host, requests)
    }

    #[test]
    fn store_deadlines_survive_repeated_batches_and_affect_idle_siblings() {
        let bytes = wat::parse_str(BLOB_PLUGIN).unwrap();
        for deadline in [0, 1, 2, 3, 5] {
            let mut engine = NexusEngine::new(NexusConfig {
                epoch_deadline_slices: Some(deadline),
                ..NexusConfig::default()
            })
            .unwrap();
            let module = engine.compile(&bytes).unwrap();
            let mut host = wasm_epoch_host(&bytes, SLOTS, deadline).unwrap();
            let mut instance = engine
                .instantiate_with_fuel(&module, TENANTS[0], BUDGET)
                .unwrap();
            let mut idle = engine
                .instantiate_with_fuel(&module, TENANTS[1], BUDGET)
                .unwrap();
            let id = wasm_instantiate(&mut host, TENANTS[0], BUDGET).unwrap();
            let sibling = wasm_instantiate(&mut host, TENANTS[1], BUDGET).unwrap();
            let request = PluginRequest {
                id,
                scenario: u64::from(scenario::HAPPY),
                arg: 0,
                quantum: QUANTUM,
                deadline: NO_DEADLINE,
            };
            for previous in 0..=deadline {
                let call = ScheduledCall {
                    instance,
                    scenario: scenario::HAPPY,
                    arg: 0,
                    quantum: QUANTUM,
                };
                let run = engine
                    .run_scheduled(vec![call], &mut RoundRobin::with_capacity(1))
                    .unwrap();
                let outcome = run.outcomes.into_iter().next().unwrap();
                instance = outcome.instance;
                assert_eq!(wasm_admit(&mut host, &[request]), Ok(1));
                assert_eq!(wasm_progress(&host).epoch, 0);
                assert_eq!(wasm_epoch(&host), previous);
                let event = wasm_dispatch(&mut host, 0).unwrap();
                assert_eq!(wasm_epoch(&host), previous + 1);
                assert_eq!(event.consumed, outcome.usage.fuel_consumed);
                assert_eq!(event.slice, u64::from(outcome.usage.slices));
                if previous == deadline {
                    assert_eq!(outcome.result, Err(PluginError::EpochDeadline));
                    assert_eq!(event.status, EPOCH_DEADLINE);
                } else {
                    assert_eq!(outcome.result, Ok(event.value as i64));
                    assert_eq!(event.status, OK);
                }
            }
            assert_eq!(
                engine.call_run(&mut idle, scenario::HAPPY, 0),
                Err(PluginError::EpochDeadline)
            );
            let refused = wasm_call(&mut host, sibling, scenario::HAPPY, 0);
            assert_eq!(refused.status, EPOCH_DEADLINE);
            assert_eq!(refused.consumed, idle.fuel_consumed());
            assert_eq!(
                wasm_call(&mut host, sibling, scenario::HAPPY, 0).status,
                POISONED
            );
            assert_eq!(
                wasm_call(&mut host, id, scenario::HAPPY, 0).status,
                POISONED
            );
            engine.destroy_instance(instance);
            engine.destroy_instance(idle);
            wasm_drain(&mut host);
            assert_eq!(wasm_epoch(&host), deadline + 1);

            // New stores get a fresh interval, even when the host has
            // already outlived its first set of instances.
            let instance = engine
                .instantiate_with_fuel(&module, TENANTS[0], BUDGET)
                .unwrap();
            let id = wasm_instantiate(&mut host, TENANTS[0], BUDGET).unwrap();
            let call = ScheduledCall {
                instance,
                scenario: scenario::SPIN,
                arg: SPINS[1],
                quantum: QUANTUM,
            };
            let run = engine
                .run_scheduled(vec![call], &mut RoundRobin::with_capacity(1))
                .unwrap();
            let out = run.outcomes.into_iter().next().unwrap();
            let spin = PluginRequest {
                id,
                scenario: u64::from(scenario::SPIN),
                arg: SPINS[1],
                ..request
            };
            assert_eq!(wasm_admit(&mut host, &[spin]), Ok(1));
            for _ in 0..deadline {
                assert_eq!(wasm_dispatch(&mut host, 0).unwrap().status, PREEMPTED);
            }
            let event = wasm_dispatch(&mut host, 0).unwrap();
            assert_eq!(out.result, Err(PluginError::EpochDeadline));
            assert_eq!(event.status, EPOCH_DEADLINE);
            assert_eq!(event.slice, u64::from(out.usage.slices));
            assert_eq!(event.consumed, out.usage.fuel_consumed);
            engine.destroy_instance(out.instance);
            wasm_destroy(&mut host, id).unwrap();
        }
    }

    #[test]
    fn fuel_is_checked_before_an_expired_epoch_at_function_entry() {
        use vesper_nexus::interpreter::OUT_OF_FUEL;
        let bytes = wat::parse_str(BLOB_PLUGIN).unwrap();
        let mut engine = NexusEngine::new(NexusConfig {
            epoch_deadline_slices: Some(0),
            ..NexusConfig::default()
        })
        .unwrap();
        let module = engine.compile(&bytes).unwrap();
        let mut host = wasm_epoch_host(&bytes, SLOTS, 0).unwrap();
        let tenant = TENANTS[0];
        for budget in [0, 1, 2, BUDGET] {
            // The store can exhaust its budget on entry. When it still
            // has fuel, a unit interval yields before the epoch trap.
            for quantum in [0, 1, 2, QUANTUM] {
                let mut instance = engine
                    .instantiate_with_fuel(&module, tenant, budget)
                    .unwrap();
                let id = wasm_instantiate(&mut host, tenant, budget).unwrap();
                let (result, status, consumed) = if quantum == 0 {
                    let result = engine.call_run(&mut instance, scenario::HAPPY, 0);
                    let actual = wasm_call(&mut host, id, scenario::HAPPY, 0);
                    (result, actual.status, actual.consumed)
                } else {
                    let call = ScheduledCall {
                        instance,
                        scenario: scenario::HAPPY,
                        arg: 0,
                        quantum,
                    };
                    let run = engine
                        .run_scheduled(vec![call], &mut RoundRobin::with_capacity(1))
                        .unwrap();
                    let outcome = run.outcomes.into_iter().next().unwrap();
                    instance = outcome.instance;
                    let request = PluginRequest {
                        id,
                        scenario: u64::from(scenario::HAPPY),
                        arg: 0,
                        quantum,
                        deadline: NO_DEADLINE,
                    };
                    wasm_admit(&mut host, &[request]).unwrap();
                    let mut event = wasm_dispatch(&mut host, 0).unwrap();
                    if outcome.usage.slices > 1 {
                        assert_eq!(event.status, PREEMPTED);
                        event = wasm_dispatch(&mut host, 0).unwrap();
                    }
                    assert_eq!(event.slice, u64::from(outcome.usage.slices));
                    (outcome.result, event.status, event.consumed)
                };
                let expected = match result {
                    Err(PluginError::OutOfFuel) => OUT_OF_FUEL,
                    Err(PluginError::EpochDeadline) => EPOCH_DEADLINE,
                    other => panic!("{other:?}"),
                };
                assert_eq!(
                    (status, consumed),
                    (expected, instance.fuel_consumed()),
                    "budget {budget}, quantum {quantum}"
                );
                engine.destroy_instance(instance);
                wasm_destroy(&mut host, id).unwrap();
            }
        }
    }

    #[test]
    fn every_blob_operation_matches_across_short_quanta_and_epoch_limits() {
        use vesper_nexus::{
            WitTableError,
            interpreter::{BORROWED, RESOURCE},
        };
        const ARG: u64 = 4;
        let bytes = wat::parse_str(BLOB_PLUGIN).unwrap();
        let tenant = TENANTS[0];
        for deadline in [0, 1, 2, 3, 5, 9, 15] {
            let mut engine = NexusEngine::new(NexusConfig {
                epoch_deadline_slices: Some(deadline),
                ..NexusConfig::default()
            })
            .unwrap();
            let component = engine.compile(&bytes).unwrap();
            let mut host = wasm_epoch_host(&bytes, SLOTS, deadline).unwrap();
            for scenario in scenario::HAPPY..=scenario::BORROW_AFTER_DROP {
                for quantum in [1, 2, 3, 4, 7, 15, 32, 1_000] {
                    let instance = engine
                        .instantiate_with_fuel(&component, tenant, BUDGET)
                        .unwrap();
                    let call = ScheduledCall {
                        instance,
                        scenario,
                        arg: ARG,
                        quantum,
                    };
                    let run = engine
                        .run_scheduled(vec![call], &mut RoundRobin::with_capacity(1))
                        .unwrap();
                    let outcome = run.outcomes.into_iter().next().unwrap();
                    let id = wasm_instantiate(&mut host, tenant, BUDGET).unwrap();
                    let request = PluginRequest {
                        id,
                        scenario: u64::from(scenario),
                        arg: ARG,
                        quantum,
                        deadline: NO_DEADLINE,
                    };
                    wasm_admit(&mut host, &[request]).unwrap();
                    let start = wasm_epoch(&host);
                    for _ in 1..outcome.usage.slices {
                        assert_eq!(wasm_dispatch(&mut host, 0).unwrap().status, PREEMPTED);
                    }
                    let event = wasm_dispatch(&mut host, 0).unwrap();
                    let status = match outcome.result {
                        Ok(value) => {
                            assert_eq!(event.value, value as u64);
                            OK
                        }
                        Err(PluginError::EpochDeadline) => EPOCH_DEADLINE,
                        Err(PluginError::Table(WitTableError::ResourceHasActiveBorrows {
                            ..
                        })) => BORROWED,
                        Err(PluginError::GuestTrap(_)) => RESOURCE,
                        other => panic!("scenario {scenario}: {other:?}"),
                    };
                    assert_eq!(
                        (event.status, event.consumed),
                        (status, outcome.usage.fuel_consumed),
                        "scenario {scenario}, deadline {deadline}, quantum {quantum}"
                    );
                    assert_eq!(wasm_epoch(&host) - start, u64::from(outcome.usage.slices));
                    let expected = engine.destroy_instance(outcome.instance);
                    let destroyed = wasm_destroy(&mut host, id).unwrap();
                    assert_eq!(destroyed.resources, expected.reclaimed_resources as u64);
                    assert_eq!(destroyed.lends, expected.reclaimed_lends as u64);
                }
            }
        }
    }

    #[test]
    fn zero_deadline_blocks_guest_startup_without_reserving_the_tenant() {
        const RUN: &str = r#"(func (export "run") (param $s i32)"#;
        let guest = BLOB_PLUGIN.replace(RUN, &format!("(func $start nop) (start $start) {RUN}"));
        let bytes = wat::parse_str(&guest).unwrap();
        let mut engine = NexusEngine::new(NexusConfig {
            epoch_deadline_slices: Some(0),
            ..NexusConfig::default()
        })
        .unwrap();
        let module = engine.compile(&bytes).unwrap();
        let mut host = wasm_epoch_host(&bytes, SLOTS, 0).unwrap();
        for _ in 0..2 {
            assert!(matches!(
                engine.instantiate_with_fuel(&module, TENANTS[0], BUDGET),
                Err(PluginError::Instantiate(_))
            ));
            assert_eq!(
                wasm_instantiate(&mut host, TENANTS[0], BUDGET),
                Err(EPOCH_DEADLINE)
            );
        }
        assert_eq!(wasm_epoch(&host), 0);
    }

    struct Observed<S> {
        scheduler: S,
        choices: Vec<u64>,
        notifications: Vec<u8>,
    }

    impl<S: QuantumScheduler> QuantumScheduler for Observed<S> {
        type Token = (usize, S::Token);

        fn admit(&mut self, job: usize, tenant: u64) {
            assert_eq!(tenant, TENANTS[job]);
            self.scheduler.admit(job, tenant);
        }

        fn next_job(&mut self) -> Option<(Self::Token, usize)> {
            let index = self.choices.len();
            let choice = self.scheduler.next_job();
            self.choices
                .push(choice.as_ref().map_or(IDLE, |(_, job)| *job as u64));
            self.notifications.push(PLAN_NONE);
            choice.map(|(token, job)| ((index, token), job))
        }

        fn preempted(&mut self, (index, token): Self::Token) {
            self.notifications[index] = PLAN_PREEMPTED;
            self.scheduler.preempted(token);
        }

        fn finished(&mut self, (index, token): Self::Token) {
            self.notifications[index] = PLAN_FINISHED;
            self.scheduler.finished(token);
        }
    }

    fn check_plan<S>(recorded: &Observed<S>, events: &[PluginEvent], expected_violations: u32) {
        let (mut host, requests) = prepared();
        let mut trace = vec![EMPTY; events.len()];
        let mut outcomes = [EMPTY; TENANTS.len()];
        let mut notifications = vec![u8::MAX; recorded.choices.len()];
        let state = wasm_run_plan(
            &mut host,
            &requests,
            &recorded.choices,
            &mut trace,
            &mut outcomes,
            &mut notifications,
        )
        .unwrap();
        assert_eq!(state, wasm_progress(&host));
        assert_eq!(state.violations, u64::from(expected_violations));
        assert_eq!(state.remaining, 0);
        assert_eq!(state.epoch, events.len() as u64);
        assert_eq!(trace, events);
        assert_eq!(notifications, recorded.notifications);
        for (i, outcome) in outcomes.into_iter().enumerate() {
            assert_eq!(
                events.iter().rfind(|event| event.job == i as u64),
                Some(&outcome)
            );
            let live = wasm_destroy(&mut host, requests[i].id).unwrap();
            assert_eq!(
                (outcome.consumed, outcome.tenant),
                (live.consumed, live.tenant)
            );
        }
    }

    fn compare<S: QuantumScheduler>(make: impl Fn() -> S) {
        let mut engine = NexusEngine::new(NexusConfig::default()).unwrap();
        let component = engine.compile(BLOB_PLUGIN.as_bytes()).unwrap();
        let calls = TENANTS
            .into_iter()
            .zip(SPINS)
            .map(|(tenant, arg)| ScheduledCall {
                instance: engine
                    .instantiate_with_fuel(&component, tenant, BUDGET)
                    .unwrap(),
                scenario: scenario::SPIN,
                arg,
                quantum: QUANTUM,
            })
            .collect();
        let mut observed = Observed {
            scheduler: make(),
            choices: Vec::new(),
            notifications: Vec::new(),
        };
        let expected = engine.run_scheduled(calls, &mut observed).unwrap();

        let (mut host, requests) = prepared();
        assert_eq!(wasm_admit(&mut host, &requests), Ok(requests.len() as u64));
        let mut scheduler = make();
        for (i, tenant) in TENANTS.into_iter().enumerate() {
            scheduler.admit(i, tenant);
        }
        let mut choices = Vec::new();
        let mut events = Vec::new();
        for original in expected.trace {
            let pick = scheduler.next_job();
            let choice = pick.as_ref().map_or(IDLE, |(_, index)| *index as u64);
            let prev = wasm_progress(&host);
            let event = wasm_dispatch(&mut host, choice).unwrap();
            let progress = wasm_progress(&host);
            assert_eq!(progress.epoch, prev.epoch + 1);
            if let Some((token, _)) = pick {
                if progress.violations == prev.violations && event.status == PREEMPTED {
                    scheduler.preempted(token);
                } else {
                    scheduler.finished(token);
                }
            }
            let slice = event.slice.try_into().unwrap();
            let tenant = event.tenant;
            let actual = match event.status {
                PREEMPTED => SliceEvent::Preempted { tenant, slice },
                OK => SliceEvent::Completed { tenant, slice },
                _ => SliceEvent::Trapped { tenant, slice },
            };
            assert_eq!(actual, original);
            assert_eq!(event.tenant, TENANTS[event.job as usize]);
            if event.status == OK {
                assert_eq!(event.value, SPINS[event.job as usize]);
            }
            choices.push(choice);
            events.push(event);
        }
        let progress = wasm_progress(&host);
        assert_eq!(progress.remaining, 0);
        // The engine polls once more to confirm the scheduler is idle.
        assert_eq!(observed.choices.len(), choices.len() + 1);
        assert_eq!(choices, observed.choices[..choices.len()]);
        let extra = observed.choices.last() != Some(&IDLE);
        assert_eq!(
            progress.violations + u64::from(extra),
            u64::from(expected.scheduler_violations)
        );
        check_plan(&observed, &events, expected.scheduler_violations);
        assert_eq!(wasm_dispatch(&mut host, IDLE), Err(FINISHED));
        let (mut replay, next) = prepared();
        wasm_admit(&mut replay, &next).unwrap();
        assert_eq!(
            wasm_replay(&mut replay, &choices, &events),
            Ok(progress.epoch)
        );
        assert_eq!(wasm_progress(&replay), progress);
        for (outcome, request) in expected.outcomes.into_iter().zip(requests) {
            assert_eq!(outcome.result, Ok(request.arg as i64));
            let state = wasm_state(&host, request.id).unwrap();
            assert_eq!(state.consumed, outcome.usage.fuel_consumed);
            assert_eq!(wasm_destroy(&mut replay, request.id).unwrap(), state);
            assert_eq!(wasm_destroy(&mut host, request.id).unwrap(), state);
            engine.destroy_instance(outcome.instance);
        }
    }

    #[test]
    fn custom_and_invalid_schedulers_match_wasmtime_and_replay() {
        compare(|| Priority { queue: Vec::new() });
        compare(|| RoundRobin::with_capacity(TENANTS.len()));
        compare(|| Broken { calls: 0 });
    }

    // Offer a random live, stale or unknown job, or report an idle queue.
    struct Noisy {
        seed: u64,
    }

    impl QuantumScheduler for Noisy {
        type Token = ();

        fn admit(&mut self, _: usize, _: u64) {}

        fn next_job(&mut self) -> Option<(Self::Token, usize)> {
            const MULTIPLIER: u64 = 1_103_515_245;
            const INCREMENT: u64 = 12_345;
            const SHIFT: u32 = 24;
            const UNKNOWN: usize = TENANTS.len();
            const IDLE_CHOICE: usize = UNKNOWN + 1;
            const CHOICES: usize = IDLE_CHOICE + 1;
            self.seed = self.seed.wrapping_mul(MULTIPLIER).wrapping_add(INCREMENT);
            let job = (self.seed >> SHIFT) as usize % CHOICES;
            (job != IDLE_CHOICE).then_some(((), job))
        }

        fn preempted(&mut self, (): ()) {}
        fn finished(&mut self, (): ()) {}
    }

    #[test]
    fn scheduler_callbacks_match_through_the_final_poll() {
        for seed in 0..32 {
            compare(|| Noisy { seed });
        }
    }

    #[test]
    fn recorded_choices_check_shapes_before_admission_and_allow_a_partial_trace() {
        let (mut host, requests) = prepared();
        let mut outcomes = [EMPTY; TENANTS.len()];
        let mut trace = [EMPTY];
        let mut notes = [u8::MAX; 2];
        let plan = [1, 0];
        let before = wasm_progress(&host);
        assert_eq!(
            wasm_run_plan(
                &mut host,
                &requests,
                &plan,
                &mut trace,
                &mut outcomes,
                &mut notes[..1]
            ),
            Err(CONFIG)
        );
        assert_eq!(
            wasm_run_plan(
                &mut host,
                &requests,
                &plan,
                &mut trace,
                &mut outcomes[..1],
                &mut notes
            ),
            Err(CONFIG)
        );
        assert_eq!(
            wasm_run_plan(
                &mut host,
                &[requests[0]; 2],
                &plan,
                &mut trace,
                &mut outcomes,
                &mut notes
            ),
            Err(CONFIG)
        );
        let oversized = vec![IDLE; MAX_PLAN_OFFERS + 1];
        let mut unused = vec![u8::MAX; oversized.len()];
        assert_eq!(
            wasm_run_plan(
                &mut host,
                &requests,
                &oversized,
                &mut trace,
                &mut outcomes,
                &mut unused
            ),
            Err(CONFIG)
        );
        assert_eq!(wasm_progress(&host), before);
        assert_eq!(notes, [u8::MAX; 2]);
        assert_eq!(trace, [EMPTY]);

        let empty = wasm_run_plan(&mut host, &[], &plan, &mut trace, &mut [], &mut notes).unwrap();
        assert_eq!((empty.epoch, empty.violations), (0, 1));
        assert_eq!(notes, [PLAN_FINISHED, PLAN_NONE]);
        assert_eq!(trace, [EMPTY]);
        let partial = wasm_run_plan(
            &mut host,
            &requests,
            &plan,
            &mut trace,
            &mut outcomes,
            &mut notes,
        )
        .unwrap();
        assert_eq!(
            (partial.remaining, partial.epoch, partial.violations),
            (2, 1, 0)
        );
        assert_eq!((trace[0].job, trace[0].status), (1, PREEMPTED));
        assert_eq!(notes, [PLAN_PREEMPTED, PLAN_NONE]);
        assert_eq!(outcomes, [EMPTY; TENANTS.len()]);
        assert_eq!(wasm_dispatch(&mut host, 0).unwrap().status, PREEMPTED);
        assert_eq!(wasm_cancel(&mut host), 2);
        for request in requests {
            assert!(wasm_destroy(&mut host, request.id).unwrap().poisoned.get());
        }
    }

    #[test]
    fn an_empty_plan_falls_back_until_every_guest_traps() {
        let (mut host, mut requests) = prepared();
        requests[0].deadline = 2;
        requests[1].deadline = 0;
        let mut outcomes = [EMPTY; TENANTS.len()];
        let mut trace = [EMPTY; 3];
        let result = wasm_run_plan(
            &mut host,
            &requests,
            &[],
            &mut trace,
            &mut outcomes,
            &mut [],
        )
        .unwrap();
        assert_eq!(
            (result.epoch, result.remaining, result.violations),
            (3, 0, 3)
        );
        assert_eq!(trace.map(|event| event.job), [0, 1, 0]);
        assert_eq!(
            trace.map(|event| event.status),
            [PREEMPTED, EPOCH_DEADLINE, EPOCH_DEADLINE]
        );
        assert_eq!(outcomes, [trace[2], trace[1]]);
        for request in requests {
            assert!(wasm_destroy(&mut host, request.id).unwrap().poisoned.get());
        }
    }

    #[test]
    fn admission_and_cancellation_preserve_live_instances() {
        let (mut host, [a, b]) = prepared();
        let raw = wasm_call(&mut host, a.id, scenario::LEAK_RAW, 61).value;
        let before = wasm_state(&host, a.id).unwrap();
        assert_eq!(wasm_admit(&mut host, &[a, a]), Err(CONFIG));
        assert_eq!(
            wasm_admit(&mut host, &[a, PluginRequest { quantum: 0, ..b }]),
            Err(CONFIG)
        );
        assert_eq!(
            wasm_admit(&mut host, &[a, PluginRequest { id: u64::MAX, ..b }]),
            Err(FINISHED)
        );
        assert_eq!(wasm_state(&host, a.id).unwrap(), before);
        assert_eq!(wasm_progress(&host).remaining, 0);
        wasm_admit(&mut host, &[a, b]).unwrap();
        assert_eq!(wasm_destroy(&mut host, b.id), Err(BATCH_ACTIVE));
        assert_eq!(wasm_instantiate(&mut host, 3, BUDGET), Err(BATCH_ACTIVE));
        assert_eq!(wasm_admit(&mut host, &[]), Err(BATCH_ACTIVE));
        assert_eq!(
            wasm_call(&mut host, a.id, scenario::HAPPY, 0).status,
            BATCH_ACTIVE
        );
        assert_eq!(wasm_dispatch(&mut host, 1).unwrap().status, PREEMPTED);
        assert_eq!(wasm_cancel(&mut host), 2);
        assert_eq!(wasm_cancel(&mut host), 0);
        assert_eq!(wasm_admit(&mut host, &[b]), Err(POISONED));
        assert_eq!(wasm_state(&host, a.id).unwrap(), before);
        let read = PluginRequest {
            scenario: u64::from(scenario::PEEK_RAW),
            arg: raw,
            ..a
        };
        wasm_admit(&mut host, &[read]).unwrap();
        let result = wasm_dispatch(&mut host, 0).unwrap();
        assert_eq!((result.status, result.value), (OK, 61));
        assert!(result.consumed > before.consumed);
        assert_eq!(wasm_destroy(&mut host, a.id).unwrap().resources, 1);
        assert!(wasm_destroy(&mut host, b.id).unwrap().poisoned.get());
    }

    #[test]
    fn replay_rejects_wrong_choices_truncation_and_event_divergence() {
        let fresh = || {
            let (mut host, requests) = prepared();
            let calls = requests.map(|request| PluginRequest {
                deadline: 1,
                ..request
            });
            wasm_admit(&mut host, &calls).unwrap();
            host
        };
        let mut host = fresh();
        let choices = [0, 1, 0];
        let events = choices.map(|choice| wasm_dispatch(&mut host, choice).unwrap());
        assert_eq!(
            events.map(|e| e.status),
            [PREEMPTED, EPOCH_DEADLINE, EPOCH_DEADLINE]
        );
        assert_eq!(wasm_replay(&mut fresh(), &choices, &events), Ok(3));
        assert_eq!(
            wasm_replay(&mut fresh(), &[1, 0, 1], &events),
            Err(REPLAY_MISMATCH)
        );
        assert_eq!(
            wasm_replay(&mut fresh(), &choices[..1], &events[..1]),
            Err(REPLAY_MISMATCH)
        );
        assert_eq!(
            wasm_replay(&mut fresh(), &choices, &events[..1]),
            Err(REPLAY_MISMATCH)
        );
        let mut bad = events;
        bad[0].consumed += 1;
        assert_eq!(
            wasm_replay(&mut fresh(), &choices, &bad),
            Err(REPLAY_MISMATCH)
        );
    }
}

struct Run {
    results: Vec<Result<i64, PluginError>>,
    usage: Vec<TenantUsage>,
    trace: Vec<SliceEvent>,
}

fn run_once(config: NexusConfig, jobs: &[(u64, u32, u64, u64)]) -> Run {
    let mut e = NexusEngine::new(config).unwrap();
    let c = e.compile(BLOB_PLUGIN.as_bytes()).unwrap();
    let calls = jobs
        .iter()
        .map(|&(tenant, scenario, arg, budget)| ScheduledCall {
            instance: e.instantiate_with_fuel(&c, tenant, budget).unwrap(),
            scenario,
            arg,
            quantum: QUANTUM,
        })
        .collect();
    let mut rr = RoundRobin::with_capacity(jobs.len());
    let run = e.run_scheduled(calls, &mut rr).unwrap();
    assert_eq!(run.scheduler_violations, 0);
    let (outcomes, trace) = (run.outcomes, run.trace);
    let mut results = Vec::new();
    let mut usage = Vec::new();
    for o in outcomes {
        results.push(o.result);
        usage.push(o.usage);
        e.destroy_instance(o.instance);
    }
    assert_eq!(e.leaked_instances(), 0);
    Run {
        results,
        usage,
        trace,
    }
}

#[test]
fn guests_are_preempted_per_quantum_and_resumed() {
    let jobs = [
        (1, scenario::SPIN, 20_000, 10_000_000),
        (2, scenario::SPIN, 5_000, 10_000_000),
    ];
    let run = run_once(NexusConfig::default(), &jobs);
    assert_eq!(run.results, vec![Ok(20_000), Ok(5_000)]);
    let (a, b) = (run.usage[0], run.usage[1]);
    assert!(a.slices > b.slices && b.slices > 1, "{a:?} {b:?}");
    // Fuel is checked at loop headers and calls, so a slice can overrun its
    // quantum by at most one straight-line block; the slice count is the
    // quantum count.
    for u in [a, b] {
        assert!(
            u.fuel_consumed > (u64::from(u.slices) - 1) * QUANTUM,
            "{u:?}"
        );
        assert!(
            u.fuel_consumed <= u64::from(u.slices) * QUANTUM + 64,
            "{u:?}"
        );
    }
    // Round robin interleaves the tenants while both are runnable.
    assert_eq!(
        &run.trace[..4],
        &[
            SliceEvent::Preempted {
                tenant: 1,
                slice: 1
            },
            SliceEvent::Preempted {
                tenant: 2,
                slice: 1
            },
            SliceEvent::Preempted {
                tenant: 1,
                slice: 2
            },
            SliceEvent::Preempted {
                tenant: 2,
                slice: 2
            },
        ]
    );
    assert!(run.trace.contains(&SliceEvent::Completed {
        tenant: 2,
        slice: b.slices
    }));
    assert_eq!(
        run.trace.last(),
        Some(&SliceEvent::Completed {
            tenant: 1,
            slice: a.slices
        })
    );
}

#[test]
fn scheduling_and_accounting_are_deterministic() {
    let jobs = [
        (1, scenario::SPIN, 12_345, 10_000_000),
        (2, scenario::SPIN, 777, 10_000_000),
        (3, scenario::SPIN, 50_000, 30_000),
        (4, scenario::HAPPY, 0, 10_000_000),
    ];
    let first = run_once(NexusConfig::default(), &jobs);
    for _ in 0..3 {
        let again = run_once(NexusConfig::default(), &jobs);
        assert_eq!(again.trace, first.trace);
        assert_eq!(again.usage, first.usage);
        assert_eq!(again.results, first.results);
    }
    // Tenant 3's budget is smaller than its work: it traps out of fuel after
    // budget / quantum slices while the others finish.
    assert_eq!(first.results[2], Err(PluginError::OutOfFuel));
    assert_eq!(first.usage[2].fuel_consumed, 30_000);
    assert_eq!(first.results[3], Ok(7007));
    assert!(first.trace.contains(&SliceEvent::Trapped {
        tenant: 3,
        slice: first.usage[2].slices
    }));
}

#[test]
fn epoch_deadline_aborts_a_runaway_guest_without_starving_siblings() {
    let config = NexusConfig {
        epoch_deadline_slices: Some(40),
        ..NexusConfig::default()
    };
    let jobs = [
        (1, scenario::FOREVER, 0, u64::MAX / 2),
        (2, scenario::SPIN, 4_000, 10_000_000),
    ];
    let run = run_once(config, &jobs);
    assert_eq!(run.results[0], Err(PluginError::EpochDeadline));
    assert_eq!(run.results[1], Ok(4_000));
    assert_eq!(
        run_once(config, &jobs).trace,
        run.trace,
        "epoch ticks are virtual"
    );
    #[cfg(not(target_arch = "wasm32"))]
    {
        use vesper_nexus::interpreter::{
            EPOCH_DEADLINE, OK, PREEMPTED, PluginCall, PluginEvent, wasm_schedule,
        };
        let bytes = wat::parse_str(BLOB_PLUGIN).unwrap();
        let calls = jobs.map(|(tenant, scenario, arg, budget)| PluginCall {
            tenant,
            scenario: u64::from(scenario),
            arg,
            budget,
            quantum: QUANTUM,
            deadline: config.epoch_deadline_slices.unwrap(),
        });
        let empty = PluginEvent {
            job: 0,
            tenant: 0,
            slice: 0,
            status: 0,
            consumed: 0,
            value: 0,
        };
        let mut events = vec![empty; run.trace.len()];
        let result = wasm_schedule(&bytes, &calls, 0, false, 0, &mut events);
        assert_eq!(result.status, OK);
        assert_eq!(result.count as usize, run.trace.len());
        for (event, expected) in events.iter().zip(&run.trace) {
            let (tenant, slice, status) = match *expected {
                SliceEvent::Preempted { tenant, slice } => (tenant, slice, PREEMPTED),
                SliceEvent::Completed { tenant, slice } => (tenant, slice, OK),
                SliceEvent::Trapped { tenant, slice } => (tenant, slice, EPOCH_DEADLINE),
            };
            assert_eq!(
                (event.tenant, event.slice, event.status),
                (tenant, u64::from(slice), status)
            );
            if status != PREEMPTED {
                assert_eq!(event.consumed, run.usage[event.job as usize].fuel_consumed);
            }
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn suspended_job_resumes_with_the_same_guest_handle_and_host_resource() {
    use vesper_nexus::interpreter::{
        BlobSlot, CONFIG, FINISHED, OK, PREEMPTED, wasm_job, wasm_poll,
    };
    const TENANT: u64 = 31;
    const BUDGET: u64 = 100_000;
    const TAG: u64 = 77;
    let guest = BLOB_PLUGIN
        .replace(
            "(block $done",
            "(local.set $h (call $ctor (i32.const 77))) (block $done",
        )
        .replace(
            "(return (local.get $i))",
            "(return (i64.extend_i32_u (call $consume (local.get $h))))",
        );
    let bytes = wat::parse_str(guest).unwrap();
    let args = [u64::from(scenario::SPIN), 5000];
    assert_eq!(
        wasm_job(&bytes, &args, BUDGET, TENANT, 0).unwrap_err(),
        CONFIG
    );
    let mut job = wasm_job(&bytes, &args, BUDGET, TENANT, QUANTUM).unwrap();
    let mut slots = [BlobSlot::vacant()];
    let mut prior = 0;
    loop {
        let run = wasm_poll(&mut job, &mut slots, &mut []);
        assert!(run.consumed > prior && run.consumed <= BUDGET);
        if run.status != PREEMPTED {
            assert_eq!(run.status, OK);
            assert_eq!(run.value, TAG);
            assert!(!slots[0].live.get());
            assert!(prior >= QUANTUM);
            assert_eq!(wasm_poll(&mut job, &mut slots, &mut []).status, FINISHED);
            break;
        }
        prior = run.consumed;
        assert!(slots[0].live.get());
        assert_eq!((slots[0].tenant, slots[0].value), (TENANT, TAG));
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
#[ignore = "ABBA prepared plugin execution, run explicitly with --ignored --nocapture"]
fn abba_plugin_execution() {
    use std::hint::black_box;
    use std::time::{Duration, Instant};
    use vesper_nexus::interpreter::{OK, wasm_job, wasm_poll};

    const ROUNDS: usize = 7;
    const SAMPLES: usize = 16;
    const SPINS: u64 = 4096;
    const BUDGET: u64 = 1_000_000;
    const TENANT: u64 = 1;
    let bytes = wat::parse_str(BLOB_PLUGIN).unwrap();
    let mut engine = NexusEngine::new(NexusConfig::default()).unwrap();
    let component = engine.compile(&bytes).unwrap();
    let mut reference = || {
        let mut elapsed = Duration::ZERO;
        for _ in 0..SAMPLES {
            let mut instance = engine
                .instantiate_with_fuel(&component, TENANT, BUDGET)
                .unwrap();
            let start = Instant::now();
            let result = engine.call_run(&mut instance, scenario::SPIN, black_box(SPINS));
            elapsed += start.elapsed();
            assert_eq!(result.unwrap(), SPINS as i64);
            engine.destroy_instance(instance);
        }
        elapsed
    };
    let port = || {
        let mut elapsed = Duration::ZERO;
        for _ in 0..SAMPLES {
            let args = [u64::from(scenario::SPIN), black_box(SPINS)];
            let mut job = wasm_job(&bytes, &args, BUDGET, TENANT, BUDGET).unwrap();
            let start = Instant::now();
            let result = wasm_poll(&mut job, &mut [], &mut []);
            elapsed += start.elapsed();
            assert_eq!(result.status, OK);
            assert_eq!(result.value, SPINS);
        }
        elapsed
    };
    black_box(reference());
    black_box(port());
    let mut ratios = Vec::with_capacity(ROUNDS);
    for _ in 0..ROUNDS {
        let first = port();
        let wasmtime = reference() + reference();
        let vesper = first + port();
        ratios.push(vesper.as_secs_f64() / wasmtime.as_secs_f64());
    }
    ratios.sort_by(f64::total_cmp);
    println!(
        "abba_plugin_execution median={:.3}x range=[{:.3}, {:.3}]",
        ratios[ROUNDS / 2],
        ratios[0],
        ratios[ROUNDS - 1]
    );
}

/// A SimPulse-shaped scheduler: run-queue tokens are opaque and a job may be
/// pinned to the front (here: strict priority for tenant 2).
struct Priority {
    queue: Vec<(u64, usize)>,
}
impl QuantumScheduler for Priority {
    type Token = (u64, usize);
    fn admit(&mut self, job: usize, tenant: u64) {
        self.queue.push((tenant, job));
    }
    fn next_job(&mut self) -> Option<((u64, usize), usize)> {
        let at = self
            .queue
            .iter()
            .position(|(t, _)| *t == 2)
            .or((!self.queue.is_empty()).then_some(0))?;
        let tok = self.queue.remove(at);
        Some((tok, tok.1))
    }
    fn preempted(&mut self, token: (u64, usize)) {
        self.queue.push(token);
    }
    fn finished(&mut self, _token: (u64, usize)) {}
}

#[test]
fn custom_scheduler_drives_the_order() {
    let mut e = NexusEngine::new(NexusConfig::default()).unwrap();
    let c = e.compile(BLOB_PLUGIN.as_bytes()).unwrap();
    let calls = [(1, 6_000), (2, 6_000)]
        .into_iter()
        .map(|(t, n)| ScheduledCall {
            instance: e.instantiate_with_fuel(&c, t, 10_000_000).unwrap(),
            scenario: scenario::SPIN,
            arg: n,
            quantum: QUANTUM,
        })
        .collect();
    let mut p = Priority { queue: Vec::new() };
    let run = e.run_scheduled(calls, &mut p).unwrap();
    assert_eq!(run.scheduler_violations, 0);
    let (outcomes, trace) = (run.outcomes, run.trace);
    let first_one = trace
        .iter()
        .position(|ev| {
            matches!(
                ev,
                SliceEvent::Preempted { tenant: 1, .. } | SliceEvent::Completed { tenant: 1, .. }
            )
        })
        .unwrap();
    assert!(trace[..first_one].iter().all(|ev| matches!(
        ev,
        SliceEvent::Preempted { tenant: 2, .. } | SliceEvent::Completed { tenant: 2, .. }
    )));
    assert!(matches!(
        trace[first_one - 1],
        SliceEvent::Completed { tenant: 2, .. }
    ));
    for o in outcomes {
        assert_eq!(o.result, Ok(6_000));
        e.destroy_instance(o.instance);
    }
}

#[test]
fn invalid_calls_hand_every_instance_back() {
    let mut e = NexusEngine::new(NexusConfig::default()).unwrap();
    let c = e.compile(BLOB_PLUGIN.as_bytes()).unwrap();
    let mut a = e.instantiate_with_fuel(&c, 1, 10_000_000).unwrap();
    // Leave a resource in tenant 1 so a lost instance would strand it.
    e.call_run(&mut a, scenario::LEAK_RAW, 5).unwrap();
    let b = e.instantiate_with_fuel(&c, 2, 10_000_000).unwrap();
    let calls = vec![
        ScheduledCall {
            instance: a,
            scenario: scenario::SPIN,
            arg: 10,
            quantum: QUANTUM,
        },
        ScheduledCall {
            instance: b,
            scenario: scenario::SPIN,
            arg: 10,
            quantum: 0,
        },
    ];
    let err = e
        .run_scheduled(calls, &mut RoundRobin::with_capacity(2))
        .unwrap_err();
    assert_eq!(err.error, PluginError::Config("zero quantum".into()));
    assert_eq!(err.instances.len(), 2);
    let reclaimed: usize = err
        .instances
        .into_iter()
        .map(|i| e.destroy_instance(i).reclaimed_resources)
        .sum();
    assert_eq!(reclaimed, 1);
    assert_eq!(e.leaked_instances(), 0);
}

/// Names job 0 forever, even after it finished, then goes idle early.
struct Broken {
    calls: u32,
}
impl QuantumScheduler for Broken {
    type Token = ();
    fn admit(&mut self, _job: usize, _tenant: u64) {}
    fn next_job(&mut self) -> Option<((), usize)> {
        self.calls += 1;
        (self.calls < 50).then_some(((), 0))
    }
    fn preempted(&mut self, _token: ()) {}
    fn finished(&mut self, _token: ()) {}
}

#[test]
fn misbehaving_scheduler_cannot_strand_instances() {
    let mut e = NexusEngine::new(NexusConfig::default()).unwrap();
    let c = e.compile(BLOB_PLUGIN.as_bytes()).unwrap();
    let calls = [(1, 3_000), (2, 30_000)]
        .into_iter()
        .map(|(t, n)| ScheduledCall {
            instance: e.instantiate_with_fuel(&c, t, 10_000_000).unwrap(),
            scenario: scenario::SPIN,
            arg: n,
            quantum: QUANTUM,
        })
        .collect();
    let run = e.run_scheduled(calls, &mut Broken { calls: 0 }).unwrap();
    assert!(run.scheduler_violations > 0);
    for (o, want) in run.outcomes.into_iter().zip([3_000, 30_000]) {
        assert_eq!(o.result, Ok(want));
        e.destroy_instance(o.instance);
    }
    assert_eq!(e.leaked_instances(), 0);
}
