//! Owned cancellation, shutdown and drain of native fibers.
//!
//! Runs on every direct-fiber target (Linux x86_64/AArch64, macOS AArch64,
//! Windows x86_64); kernel round trips use whichever `vesper_pulse` driver
//! the host starts (`select::open`).
#![cfg(vesper_direct_fibers)]
use std::collections::VecDeque;
use std::fs::File;
use std::io;
use std::rc::Rc;
use vesper_fiber_abi::abi::exit;
use vesper_fiber_abi::evidence::{EvidenceRegistry, EvidenceVector};
use vesper_fiber_abi::pulse::{CancelPoint, Incomplete, NativeRuntime, NativeTask, TaskOwner};
use vesper_native_encoder_tests::{fiber::Prototype, prototype};
use vesper_pulse::io_driver::Request;
use vesper_pulse::scheduler::{Driver, Event, Finished, PollError, Resume, Step};
use vesper_pulse::select::{self, AnyDriver};

fn setup() -> (Prototype, Rc<EvidenceVector>, *const u64) {
    let proto = Prototype::load();
    let mut registry = EvidenceRegistry::new();
    let (evidence, clock) = prototype::pulse_read_evidence(&mut registry).unwrap();
    (proto, evidence, clock)
}

fn dev_null() -> File {
    vesper_fiber_abi::pulse::null_file().unwrap()
}

// ---- scheduler adapter --------------------------------------------------

/// Fixture driver distinguishing a cancellation *acknowledgement* from the
/// original request's completion: `cancel_all` acknowledges at once but the
/// original request stays owned here for `delay` more polls.
#[derive(Default)]
struct DelayedDriver {
    pending: VecDeque<(usize, Request<NativeTask>, bool)>,
    delay: usize,
    acks: usize,
    cancel_calls: usize,
    fail_cancel: usize,
    released: usize,
    payload: Vec<u8>,
    fail_submit: usize,
    fail_poll: usize,
    /// Misbehaviours used by fault tests.
    restart_on_submit: bool,
    drop_on_submit: bool,
}

impl Driver<NativeTask> for DelayedDriver {
    fn submit(
        &mut self,
        request: Request<NativeTask>,
    ) -> Result<(), (io::Error, Request<NativeTask>)> {
        if self.fail_submit > 0 {
            self.fail_submit -= 1;
            return Err((io::Error::from_raw_os_error(11), request));
        }
        if self.drop_on_submit {
            drop(request);
            return Ok(());
        }
        if self.restart_on_submit {
            // A buggy driver resuming the continuation itself with the wrong
            // event. The adapter must keep the owner, not drop it.
            let step = request.continuation.resume(Event::Start);
            assert!(matches!(step, Step::Failed(ref m) if m.contains("owner retained")));
            return Ok(());
        }
        self.pending.push_back((self.delay, request, false));
        Ok(())
    }
    fn poll(&mut self, _: bool) -> Result<Vec<Finished<NativeTask>>, PollError<NativeTask>> {
        if self.fail_poll > 0 {
            self.fail_poll -= 1;
            return Err(PollError {
                error: io::Error::other("poll failed"),
                completed: vec![],
            });
        }
        let mut done = vec![];
        let mut keep = VecDeque::new();
        while let Some((delay, mut request, cancelled)) = self.pending.pop_front() {
            if delay > 0 {
                keep.push_back((delay - 1, request, cancelled));
                continue;
            }
            let result = if cancelled {
                Err(vesper_pulse::driver::cancelled_error())
            } else {
                let n = self.payload.len().min(request.buffer.len());
                request.buffer[..n].copy_from_slice(&self.payload[..n]);
                Ok(n)
            };
            self.released += 1;
            done.push(Finished { request, result });
        }
        self.pending = keep;
        Ok(done)
    }
    fn pending(&self) -> usize {
        self.pending.len()
    }
    fn cancel_all(&mut self) -> io::Result<()> {
        self.cancel_calls += 1;
        if self.fail_cancel > 0 {
            self.fail_cancel -= 1;
            return Err(io::Error::other("cancel failed"));
        }
        // Acknowledge the cancellation command for every in-flight request;
        // release nothing.
        self.acks += self.pending.len();
        for (_, _, cancelled) in &mut self.pending {
            *cancelled = true;
        }
        Ok(())
    }
}

fn fixed_read(
    proto: &Prototype,
    evidence: &Rc<EvidenceVector>,
) -> (vesper_fiber_abi::Fiber, vesper_fiber_abi::FiberConfig) {
    // A probe releases its mapping. Only retry a real collision with a
    // concurrent mapping, and always run this test with a fixed stack.
    const PROBE_ATTEMPTS: usize = 16;
    (0..PROBE_ATTEMPTS)
        .find_map(|_| {
            let config = vesper_fiber_abi::FiberConfig {
                data_bytes: prototype::DATA_BYTES,
                ..Default::default()
            }
            .at_free_fixed_base()
            .unwrap();
            match proto.spawn_pulse_read_with(1, evidence.clone(), config) {
                Ok(fiber) => Some((fiber, config)),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => None,
                Err(e) => panic!("fixed stack: {e}"),
            }
        })
        .expect("could not reserve a fixed stack")
}

fn assert_stack_reserved(config: vesper_fiber_abi::FiberConfig) {
    let collision = vesper_fiber_abi::stack::FiberStack::with_fixed_base(
        config.fixed_stack_base.unwrap(),
        config.stack_size,
    );
    assert!(matches!(collision, Err(e) if e.kind() == io::ErrorKind::AlreadyExists));
}

#[test]
fn cancellation_before_start_after_yield_and_during_io_is_distinct() {
    let (proto, evidence, clock) = setup();
    let code = proto.code_liveness();
    let mut rt = NativeRuntime::new(DelayedDriver {
        delay: 3,
        payload: vec![1; 8],
        ..Default::default()
    });
    let (fiber, config) = fixed_read(&proto, &evidence);
    let io_fiber = rt.spawn(fiber, Some(dev_null()));
    let yield_fiber = rt.spawn(
        proto.spawn_pulse_read(2, evidence.clone()).unwrap(),
        Some(dev_null()),
    );
    // Start both (each parks on yield), then the first submits its read.
    for _ in 0..3 {
        rt.tick(false).unwrap();
    }
    assert_eq!(rt.driver().pending(), 1);
    let unstarted = rt.spawn(
        proto.spawn_pulse_read(3, evidence.clone()).unwrap(),
        Some(dev_null()),
    );
    rt.cancel().unwrap();
    assert_eq!(rt.driver().acks, 1);
    drop(proto);

    // A small budget resolves the queued tasks but not the in-flight read.
    let incomplete = rt.drain(2, false).unwrap_err();
    let Incomplete::BudgetExhausted { pending } = &incomplete.reason else {
        panic!("{:?}", incomplete.reason)
    };
    assert_eq!(pending, &vec![io_fiber]);
    let mut rt = incomplete.runtime;
    // The acknowledgement released nothing: the driver still owns the
    // request, so the file, buffer, continuation and code are all alive.
    assert_eq!(rt.driver().pending(), 1);
    assert_eq!(rt.driver().released, 0);
    assert!(code.upgrade().is_some());
    assert_eq!(rt.live(), vec![io_fiber]);
    // SYS-01: even after the cancel acknowledgement and dropping the prototype,
    // the stack must remain reserved until the read's own completion.
    assert_stack_reserved(config);
    // Cancelling again is idempotent per task.
    rt.cancel().unwrap();

    let drained = rt.drain(16, false).unwrap();
    assert_eq!(
        drained.driver.released, 1,
        "the real completion returned the owners"
    );
    assert!(drained.failures.is_empty(), "{:?}", drained.failures);
    let record = |id| drained.records.iter().find(|r| r.fiber_id == id).unwrap();
    let r = record(unstarted);
    assert_eq!(
        (r.status, r.parks, r.cancelled),
        (exit::CANCELLED, 0, Some(CancelPoint::BeforeStart))
    );
    let r = record(yield_fiber);
    assert_eq!(r.cancelled, Some(CancelPoint::AfterYield));
    assert_eq!((r.status, r.result, r.parks), (exit::CANCELLED, 1, 1));
    let r = record(io_fiber);
    assert_eq!(r.cancelled, Some(CancelPoint::DuringIo));
    // Cancelled at the read: counter = 1 + 10, no bytes delivered.
    assert_eq!((r.status, r.result, r.parks), (exit::CANCELLED, 11, 2));
    assert_eq!(drained.records.len(), 3);
    assert_eq!(drained.completed.len(), 3);
    // Only the two started fibers ever called the inline Clock handler.
    assert_eq!(unsafe { *clock }, 2);
    drop(drained);
    assert!(
        code.upgrade().is_none(),
        "code freed after the last owner exited"
    );
}

#[test]
fn cancellation_reaps_even_an_empty_batch_only_after_actual_exit() {
    use std::cell::Cell;
    use std::task::Poll;
    use vesper_fiber_abi::escrow::PulseWorkerShard;

    thread_local! {
        static REAPED: Cell<usize> = const { Cell::new(0) };
    }
    let (proto, evidence, _) = setup();
    for at in [CancelPoint::BeforeStart, CancelPoint::AfterYield] {
        REAPED.set(0);
        let shard = PulseWorkerShard::admit(1, 1, 1).unwrap();
        let mut rt = NativeRuntime::with_escrow(DelayedDriver::default(), shard);
        let fiber = proto.spawn_cancel_repark(evidence.clone()).unwrap();
        let (id, token) = rt
            .spawn_with_escrow_batch(
                &mut Some((fiber, None)),
                0,
                |_, first| {
                    assert_eq!(first, 0);
                    REAPED.set(REAPED.get() + 1);
                    Poll::Ready(())
                },
                |_, _| {},
            )
            .unwrap();
        assert!(!token.complete(0));
        if at == CancelPoint::AfterYield {
            rt.tick(false).unwrap();
            rt = rt.shutdown(1, false).unwrap_err().runtime;
            assert_eq!(rt.live(), [id]);
            assert!(rt.records().is_empty());
            assert_eq!(rt.pending_reapers(), 0);
            assert_eq!(REAPED.get(), 0);
        }
        rt.cancel().unwrap();
        let drained = rt.shutdown(1, false).unwrap();
        assert_eq!(drained.records.len(), 1);
        let record = &drained.records[0];
        assert_eq!(record.fiber_id, id);
        assert_eq!(record.status, exit::CANCELLED);
        assert_eq!(record.cancelled, Some(at));
        if at == CancelPoint::AfterYield {
            assert_eq!(record.result, 1 + prototype::CLEANUP_DONE);
        } else {
            assert_eq!(record.parks, 0);
        }
        assert_eq!(REAPED.get(), 1);
        assert_eq!(drained.driver.cancel_calls, 1);
    }
}

#[test]
fn drain_budget_returns_reparked_owners_that_later_complete() {
    let (proto, evidence, _) = setup();
    let code = proto.code_liveness();
    let mut rt = NativeRuntime::new(DelayedDriver::default());
    let ids = [
        rt.spawn(proto.spawn_cancel_repark(evidence.clone()).unwrap(), None),
        rt.spawn(proto.spawn_cancel_repark(evidence.clone()).unwrap(), None),
    ];
    rt.tick(false).unwrap();
    rt.tick(false).unwrap();
    drop(proto);
    // Two ticks deliver both cancellations; both re-park in cleanup.
    let incomplete = rt.shutdown(2, false).unwrap_err();
    let Incomplete::BudgetExhausted { pending } = &incomplete.reason else {
        panic!("{:?}", incomplete.reason)
    };
    assert_eq!(pending, &ids.to_vec());
    let mut rt = incomplete.runtime;
    assert!(rt.records().is_empty(), "nothing reported complete early");
    assert!(code.upgrade().is_some());
    // A repeated shutdown request does not cancel the cleanup parks, and
    // sends no second driver cancel that could hit cleanup I/O.
    rt.cancel().unwrap();
    assert_eq!(rt.driver().cancel_calls, 1);
    let drained = rt.drain(8, false).unwrap();
    assert_eq!(drained.records.len(), 2);
    for r in &drained.records {
        assert_eq!(r.status, exit::CANCELLED);
        assert_eq!(r.result, 1 + prototype::CLEANUP_DONE);
        assert_eq!(r.cancelled, Some(CancelPoint::AfterYield));
    }
    for c in &drained.completed {
        assert_eq!(c.word(1), prototype::CANCEL_NOTE);
    }
    drop(drained);
    assert!(code.upgrade().is_none());
}

#[test]
fn a_failed_driver_cancel_is_retried_then_never_repeated() {
    let (proto, evidence, _) = setup();
    let mut rt = NativeRuntime::new(DelayedDriver {
        delay: 2,
        fail_cancel: 1,
        ..Default::default()
    });
    let id = rt.spawn(
        proto.spawn_pulse_read(1, evidence.clone()).unwrap(),
        Some(dev_null()),
    );
    for _ in 0..2 {
        rt.tick(false).unwrap();
    }
    assert_eq!(rt.driver().pending(), 1);
    let incomplete = rt.shutdown(16, false).unwrap_err();
    assert!(matches!(incomplete.reason, Incomplete::Driver(_)));
    let mut rt = incomplete.runtime;
    assert_eq!(rt.live(), vec![id]);
    rt.cancel().unwrap();
    rt.cancel().unwrap();
    assert_eq!(
        rt.driver().cancel_calls,
        2,
        "one failure, one success, no repeat"
    );
    assert_eq!(rt.driver().acks, 1);
    let drained = rt.drain(16, false).unwrap();
    assert_eq!(drained.records[0].cancelled, Some(CancelPoint::DuringIo));
}

#[test]
fn retry_after_failed_cancel_cannot_target_a_new_cleanup_read() {
    use vesper_fiber_abi::abi::{
        EFFECT_ASYNC, FiberContext, OP_READ, OP_YIELD, ParkRequest, ResumeKind,
    };
    use vesper_fiber_abi::evidence::Installation;
    use vesper_fiber_abi::fiber::vesper_fiber_park;

    unsafe extern "C" fn cleanup_read(ctx: *mut FiberContext, _: u64) -> u64 {
        // SAFETY: The running entry owns the installed async slot. The read
        // targets the first byte of the frame, with no borrow across a park.
        unsafe {
            let evidence = (*(*(*ctx).evidence).slots).identity;
            (*ctx).park = ParkRequest {
                evidence,
                op: OP_YIELD,
                ..Default::default()
            };
            let signal = vesper_fiber_park(ctx);
            if signal.is_null() || (*signal).kind != ResumeKind::Cancelled as u32 {
                return exit::ABI_VIOLATION;
            }
            (*ctx).park = ParkRequest {
                evidence,
                op: OP_READ,
                arg0: 1,
                ..Default::default()
            };
            let signal = vesper_fiber_park(ctx);
            if signal.is_null() || (*signal).kind != ResumeKind::Value as u32 {
                return exit::FAILED;
            }
            (*ctx).result = (*signal).value;
            exit::CANCELLED
        }
    }

    let mut registry = EvidenceRegistry::new();
    let evidence = Rc::new(
        EvidenceVector::install(&mut registry, &[Installation::parking(EFFECT_ASYNC)]).unwrap(),
    );
    for fail_cancel in [1, 2] {
        // SAFETY: The entry is static, uses one parking slot, and needs one byte.
        let fiber = unsafe {
            vesper_fiber_abi::Fiber::new(
                cleanup_read,
                0,
                evidence.clone(),
                Rc::new(()),
                vesper_fiber_abi::FiberConfig {
                    data_bytes: 1,
                    ..Default::default()
                },
            )
        }
        .unwrap();
        let mut rt = NativeRuntime::new(DelayedDriver {
            fail_cancel,
            payload: vec![42],
            ..Default::default()
        });
        let id = rt.spawn(fiber, Some(dev_null()));
        rt.tick(false).unwrap();
        rt.cancel().unwrap_err();
        for _ in 1..fail_cancel {
            rt.tick(false).unwrap_err();
            assert_eq!(rt.live(), [id]);
            assert_eq!(rt.driver().pending(), 0);
        }
        rt.tick(false).unwrap();
        assert_eq!(rt.driver().pending(), 1);
        rt.cancel().unwrap();
        let drained = rt.drain(4, false).unwrap();
        assert_eq!(drained.driver.cancel_calls, fail_cancel + 1);
        assert_eq!(drained.driver.acks, 0);
        assert_eq!(drained.driver.released, 1);
        assert_eq!(drained.records[0].cancelled, Some(CancelPoint::AfterYield));
        assert_eq!(drained.records[0].status, exit::CANCELLED);
        assert_eq!(drained.records[0].result, 1);
    }
}

#[test]
fn clean_shutdown_of_an_idle_runtime_and_spawn_after_cancel() {
    let (proto, evidence, clock) = setup();
    let mut rt = NativeRuntime::new(DelayedDriver::default());
    rt.cancel().unwrap();
    let late = rt.spawn(
        proto.spawn_pulse_read(1, evidence.clone()).unwrap(),
        Some(dev_null()),
    );
    let drained = rt.drain(4, false).unwrap();
    assert_eq!(drained.records.len(), 1);
    assert_eq!(drained.completed.len(), 1);
    assert_eq!(drained.completed[0].status, exit::CANCELLED);
    assert!(drained.failures.is_empty());
    assert_eq!(drained.records[0].fiber_id, late);
    assert_eq!(drained.records[0].cancelled, Some(CancelPoint::BeforeStart));
    assert_eq!(unsafe { *clock }, 0);
}

#[test]
fn typed_and_untyped_failures_each_record_one_exit_before_routing() {
    let (proto, evidence, _) = setup();
    for typed in [false, true] {
        let mut rt = NativeRuntime::new(DelayedDriver {
            fail_submit: 1,
            ..Default::default()
        });
        let fiber = proto.spawn_pulse_read(1, evidence.clone()).unwrap();
        let id = if typed {
            rt.spawn_fallible(fiber, Some(dev_null()))
        } else {
            rt.spawn(fiber, Some(dev_null()))
        };
        let drained = rt.drain(16, false).unwrap();
        assert_eq!(drained.records.len(), 1);
        let record = &drained.records[0];
        assert_eq!(record.fiber_id, id);
        assert_eq!(record.status, exit::FAILED);
        assert_eq!(record.cancelled, None);
        assert_eq!(drained.failures.len(), usize::from(!typed));
        assert_eq!(drained.completed.len(), usize::from(typed));
        if typed {
            assert_eq!(drained.completed[0].status, record.status);
            assert_eq!(drained.completed[0].result, record.result);
        }
    }
}

#[test]
fn submission_and_completion_errors_keep_every_owner() {
    let (proto, evidence, _) = setup();
    // Submission error: the request comes back and the fiber takes its
    // error edge (EAGAIN = 11). Nothing is lost or reported complete.
    let mut rt = NativeRuntime::new(DelayedDriver {
        fail_submit: 1,
        ..Default::default()
    });
    let id = rt.spawn(
        proto.spawn_pulse_read(1, evidence.clone()).unwrap(),
        Some(dev_null()),
    );
    let drained = rt.drain(16, false).unwrap();
    assert_eq!(drained.records[0].fiber_id, id);
    assert_eq!(drained.records[0].status, exit::FAILED);
    assert_eq!(drained.records[0].result, 11);
    assert!(drained.failures[0].contains("failed with code 11"));

    // Completion (poll) error: the runtime comes back with its owners.
    let mut rt = NativeRuntime::new(DelayedDriver {
        payload: vec![2; 8],
        ..Default::default()
    });
    let id = rt.spawn(
        proto.spawn_pulse_read(1, evidence.clone()).unwrap(),
        Some(dev_null()),
    );
    for _ in 0..2 {
        rt.tick(false).unwrap();
    }
    assert_eq!(rt.driver().pending(), 1);
    rt.driver().fail_poll = 1;
    let incomplete = rt.drain(16, false).unwrap_err();
    assert!(matches!(incomplete.reason, Incomplete::Driver(_)));
    let rt = incomplete.runtime;
    assert_eq!(rt.live(), vec![id]);
    let drained = rt.drain(16, false).unwrap();
    assert_eq!(drained.records[0].status, exit::COMPLETE);
    assert_eq!(
        drained.records[0].result,
        // The first sub-case already called the shared Clock handler once.
        prototype::expected_pulse_read(1, 1002, &[2; 8])
    );

    // Completion error during shutdown: still recoverable, then cancelled.
    let mut rt = NativeRuntime::new(DelayedDriver {
        delay: 1,
        ..Default::default()
    });
    let id = rt.spawn(
        proto.spawn_pulse_read(1, evidence).unwrap(),
        Some(dev_null()),
    );
    for _ in 0..2 {
        rt.tick(false).unwrap();
    }
    rt.driver().fail_poll = 1;
    let rt = rt.shutdown(16, false).unwrap_err().runtime;
    assert_eq!(rt.live(), vec![id]);
    let drained = rt.drain(16, false).unwrap();
    assert_eq!(drained.records[0].cancelled, Some(CancelPoint::DuringIo));
}

#[test]
fn io_cannot_resume_a_yield_even_during_cancellation() {
    let (proto, evidence, _) = setup();
    for cancelled in [false, true] {
        let fiber = proto.spawn_pulse_read(1, evidence.clone()).unwrap();
        let task = NativeTask::new(fiber, Some(dev_null()));
        let Step::Yield(task) = task.resume(Event::Start) else {
            panic!("expected initial yield");
        };
        let io = Event::Io(vesper_pulse::scheduler::IoEvent {
            file: dev_null(),
            buffer: vec![1],
            result: Ok(1),
        });
        let event = if cancelled {
            Event::Cancelled(Box::new(io))
        } else {
            io
        };
        assert!(
            matches!(task.resume(event), Step::Failed(m) if m.contains("I/O delivered to a yield"))
        );
    }
}

#[test]
fn yield_cannot_complete_a_read_even_during_cancellation() {
    use std::task::Poll;
    use vesper_fiber_abi::escrow::PulseWorkerShard;

    let (proto, evidence, _) = setup();
    for event in [Event::Yield, Event::Cancelled(Box::new(Event::Yield))] {
        let shard = PulseWorkerShard::admit(1, 1, 1).unwrap();
        let mut rt = NativeRuntime::with_escrow(DelayedDriver::default(), shard);
        let (fiber, config) = fixed_read(&proto, &evidence);
        let (id, ticket) = rt
            .spawn_with_escrow(
                &mut Some((fiber, Some(dev_null()))),
                |payload, result| {
                    assert_eq!(u64::from(payload[0]), result);
                    Poll::Ready(())
                },
                |_, payload| payload[0] = 42,
            )
            .unwrap();
        rt.tick(false).unwrap();
        rt.tick(false).unwrap();
        let (_, mut request, _) = rt.driver().pending.pop_front().expect("outstanding read");
        let token = request.continuation.parked_mut().unwrap().token();
        let step = request.continuation.resume(event);
        assert!(matches!(step, Step::Failed(ref m) if m.contains("owner retained")));
        assert!(rt.records().is_empty());
        assert_stack_reserved(config);
        let mut retained = rt.take_retained();
        assert_eq!(retained.len(), 1);
        let task = &mut retained[0].task;
        assert_eq!(task.fiber_id(), id);
        assert_eq!(task.cancelled_at(), None);
        assert_eq!(task.parked_mut().unwrap().token(), token);
        let busy = rt.drain(1, false).unwrap_err();
        assert!(matches!(busy.reason, Incomplete::Stalled { .. }));
        let rt = busy.runtime;
        // Deliver the actual completion, including the driver-owned resources.
        let completion = Event::Io(vesper_pulse::scheduler::IoEvent {
            file: request.file,
            buffer: request.buffer,
            result: Ok(0),
        });
        let step = retained
            .pop()
            .unwrap()
            .task
            .resume(Event::Cancelled(Box::new(completion)));
        assert!(matches!(step, Step::Complete(_)));
        assert_eq!(rt.pending_reapers(), 1);
        let waiting = rt.drain(1, false).unwrap_err();
        assert_eq!(waiting.runtime.pending_reapers(), 1);
        assert!(ticket.complete(42));
        assert!(!ticket.complete(42));
        let drained = waiting.runtime.drain(1, false).unwrap();
        assert_eq!(drained.records.len(), 1);
        assert_eq!(drained.records[0].cancelled, Some(CancelPoint::DuringIo));
    }
}

#[test]
fn dropping_a_retained_task_in_worker_callbacks_preserves_its_barrier() {
    use std::cell::RefCell;
    use std::task::Poll;
    use vesper_fiber_abi::escrow::PulseWorkerShard;

    // ReapStep is a function pointer. Use worker-local storage to give it
    // ownership of another task on the same shard.
    thread_local! {
        static HELD: RefCell<Option<NativeTask>> = const { RefCell::new(None) };
    }
    const SLOTS: usize = 2;
    const PAYLOAD: usize = 1;
    const RESULT: u64 = 42;
    let (proto, evidence, _) = setup();
    for drop_in_prepare in [true, false] {
        let shard = PulseWorkerShard::admit(PAYLOAD, SLOTS, PAYLOAD * SLOTS).unwrap();
        let mut rt = NativeRuntime::with_escrow(
            DelayedDriver {
                restart_on_submit: true,
                ..Default::default()
            },
            shard,
        );
        let fiber = proto.spawn_pulse_read(1, evidence.clone()).unwrap();
        let (id, ticket) = rt
            .spawn_with_escrow(
                &mut Some((fiber, Some(dev_null()))),
                |payload, result| {
                    assert_eq!(result, RESULT);
                    assert_eq!(payload[0], RESULT as u8);
                    Poll::Ready(())
                },
                |_, payload| payload[0] = RESULT as u8,
            )
            .unwrap();
        rt.tick(false).unwrap();
        rt.tick(false).unwrap();
        let retained = rt.take_retained().pop().expect("faulted read");
        assert_eq!(retained.task.fiber_id(), id);
        assert!(HELD.replace(Some(retained.task)).is_none());

        let other = proto.spawn_pulse_read(2, evidence.clone()).unwrap();
        rt.spawn_with_escrow_batch(
            &mut Some((other, None)),
            0,
            |_, _| {
                drop(HELD.take());
                Poll::Ready(())
            },
            |_, _| {
                if drop_in_prepare {
                    drop(HELD.take());
                }
            },
        )
        .unwrap();
        rt.cancel().unwrap();
        // Give each lease a turn. The dropped task must still be waiting
        // for the terminal completion, even after its sibling was reaped.
        for _ in 0..SLOTS {
            rt.tick(false).unwrap();
        }
        assert!(rt.live().is_empty());
        assert_eq!(rt.pending_reapers(), 1);
        assert!(ticket.complete(RESULT));
        assert!(!ticket.complete(RESULT));
        let stopped = rt.drain(1, false).unwrap_err();
        assert_eq!(stopped.runtime.pending_reapers(), 0);
        assert!(matches!(stopped.reason, Incomplete::Lost { fiber_ids } if fiber_ids == [id]));
    }
}

#[test]
fn faulted_tasks_are_retained_and_recoverable() {
    let (proto, evidence, _) = setup();
    let async_id = evidence.identity(1).unwrap();
    let mut rt = NativeRuntime::new(DelayedDriver {
        restart_on_submit: true,
        ..Default::default()
    });
    let id = rt.spawn(
        proto.spawn_pulse_read(1, evidence).unwrap(),
        Some(dev_null()),
    );
    let incomplete = rt.drain(16, false).unwrap_err();
    let Incomplete::Retained { fiber_ids } = &incomplete.reason else {
        panic!("{:?}", incomplete.reason)
    };
    assert_eq!(fiber_ids, &vec![id]);
    let mut rt = incomplete.runtime;
    let mut retained = rt.take_retained();
    assert_eq!(retained.len(), 1);
    assert!(retained[0].reason.contains("started twice"));
    let task = retained.pop().unwrap().task;
    let (owner, _file) = task.into_owner().unwrap();
    let TaskOwner::Parked(k) = owner else {
        panic!("expected the parked owner")
    };
    // The owner is intact at its read park and can be cancelled explicitly.
    assert_eq!(k.request().op, prototype::OP_READ);
    let e = k.cancel().exited().unwrap();
    assert_eq!((e.status, e.result), (exit::CANCELLED, 11));
    let _ = async_id;
    assert!(rt.drain(4, false).is_ok());
}

#[test]
fn a_driver_that_drops_requests_is_reported_as_lost() {
    let (proto, evidence, _) = setup();
    let mut rt = NativeRuntime::new(DelayedDriver {
        drop_on_submit: true,
        ..Default::default()
    });
    let id = rt.spawn(
        proto.spawn_pulse_read(1, evidence).unwrap(),
        Some(dev_null()),
    );
    let incomplete = rt.drain(16, false).unwrap_err();
    let Incomplete::Lost { fiber_ids } = &incomplete.reason else {
        panic!("{:?}", incomplete.reason)
    };
    assert_eq!(fiber_ids, &vec![id]);
}

#[test]
fn unscoped_tasks_keep_the_v1_in_flight_cancellation_contract() {
    // NativeTask::new outside a runtime: an in-flight read cancelled by the
    // driver arrives as ECANCELED on the error edge (unchanged behaviour).
    let (proto, evidence, _) = setup();
    let mut s = vesper_pulse::scheduler::Scheduler::new(DelayedDriver::default());
    s.spawn(NativeTask::new(
        proto.spawn_pulse_read(1, evidence).unwrap(),
        Some(dev_null()),
    ));
    for _ in 0..2 {
        s.tick(false).unwrap();
    }
    s.cancel_all().unwrap();
    while !s.is_idle() {
        s.tick(false).unwrap();
    }
    assert!(s.take_failure().unwrap().contains(&format!(
        "code {}",
        vesper_fiber_abi::pulse::cancelled_code()
    )));
}

/// A pipe whose read end stays pending until written: an anonymous pipe on
/// Unix, an overlapped named pipe on Windows (IOCP completes synchronous
/// handles inline, so an anonymous pipe would block `submit`).
fn quiet_pipe() -> (File, File) {
    #[cfg(unix)]
    {
        let (reader, writer) = std::io::pipe().unwrap();
        (
            File::from(std::os::fd::OwnedFd::from(reader)),
            File::from(std::os::fd::OwnedFd::from(writer)),
        )
    }
    #[cfg(windows)]
    {
        vesper_pulse::iocp::overlapped_pipe().unwrap()
    }
}

#[test]
fn kernel_cancellation_during_io_on_every_host_driver() {
    // Other tests map prototype code and stacks concurrently. A new mapping may
    // legitimately take the just-released address before we can reuse it.
    // Keep the exact-address assertion in a process with no sibling tests.
    const PROBE: &str = "VESPER_KERNEL_CANCEL_PROBE";
    if std::env::var_os(PROBE).is_none() {
        let exe = std::env::current_exe().unwrap();
        let runner = std::env::var("VESPER_PROBE_RUNNER").unwrap_or_default();
        let mut words = runner.split_whitespace();
        let mut command = match words.next() {
            Some(program) => {
                let mut command = std::process::Command::new(program);
                command.args(words).arg(exe);
                command
            }
            None => std::process::Command::new(exe),
        };
        let test = std::thread::current();
        let status = command
            .args(["--exact", test.name().unwrap(), "--nocapture"])
            .env(PROBE, "1")
            .status()
            .unwrap();
        assert!(status.success(), "cancellation probe failed: {status}");
        return;
    }
    let mut validated = 0;
    for &kind in select::host_order() {
        let driver = match AnyDriver::<NativeTask>::start(kind, 8) {
            Ok(d) => d,
            Err(e) => {
                eprintln!(
                    "{kind} unavailable on this host ({e}); kernel cancellation NOT validated"
                );
                continue;
            }
        };
        // A pipe nobody writes to: the read stays in the kernel until
        // cancelled.
        let (reader, writer) = quiet_pipe();
        let (proto, evidence, _) = setup();
        let mut rt = NativeRuntime::new(driver);
        let (fiber, config) = fixed_read(&proto, &evidence);
        let id = rt.spawn(fiber, Some(reader));
        for _ in 0..4 {
            rt.tick(false).unwrap();
        }
        assert_eq!(
            rt.driver().pending(),
            1,
            "{kind}: the read must stay owned by the driver"
        );
        rt.cancel().unwrap();
        assert_stack_reserved(config);
        let drained = rt.drain(64, true).unwrap();
        let r = &drained.records[0];
        assert_eq!(r.fiber_id, id);
        assert_eq!(r.cancelled, Some(CancelPoint::DuringIo), "{kind}");
        assert_eq!(r.status, exit::CANCELLED, "{kind}");
        assert_eq!(drained.driver.pending(), 0);
        assert_eq!(drained.completed.len(), 1);
        drop(drained);
        let _reused = vesper_fiber_abi::stack::FiberStack::with_fixed_base(
            config.fixed_stack_base.unwrap(),
            config.stack_size,
        )
        .expect("the terminal completion releases the stack for reuse");
        drop(writer);
        eprintln!("{kind} kernel cancellation during I/O validated");
        validated += 1;
    }
    assert!(validated > 0, "no host driver started");
}
