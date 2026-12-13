//! The run-time half of the handler ABI: handler records, one-shot
//! continuations on fiber stacks, and the calls generated code makes into
//! them (`vesper_handlers_*`).
//!
//! A `handle` expression runs its body on a fresh fiber (`vesper-fiber-abi`).
//! Performing an operation parks the innermost running fiber with a request
//! naming the target handler. The code that started or resumed that fiber
//! then either runs the matching operation clause on its own stack, passing
//! the parked fiber as the continuation, or, when the request is for an
//! outer handler, performs the same operation itself (parking its own fiber)
//! and resumes the inner fiber with the answer. `resume(v)` resumes the
//! fiber and keeps routing its requests until the handled body finishes, so
//! it returns the value of the rest of the `handle` expression, as deep
//! handlers require. A continuation that a clause does not resume is
//! cancelled when the clause returns: the parked operation returns with the
//! `unwinding` flag set and every generated frame on that fiber returns at
//! once, up to the fiber's entry.
use std::any::Any;
use std::collections::BTreeMap;
pub const HANDLE: &str = stringify!(vesper_handlers_handle);
pub const PERFORM: &str = stringify!(vesper_handlers_perform);
pub const RESUME: &str = stringify!(vesper_handlers_resume);
pub const TAIL_RESUME: &str = stringify!(vesper_handlers_tail_resume);
pub const ALLOC: &str = stringify!(vesper_handlers_alloc);
pub const FAULT: &str = stringify!(vesper_handlers_fault);
pub const RUN: &str = stringify!(vesper_handlers_run);
use crate::abi::{FiberContext, ParkRequest, ResumeKind, exit};
use crate::evidence::{EvidenceRegistry, EvidenceVector};
use crate::fiber::{Fiber, FiberConfig, Outcome, Parked, Resumption, vesper_fiber_park};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// Stack size of each handled body's fiber. Non-tail resumptions nest one
/// `drive` per resumed operation on the stack that runs the handler, so
/// a deep recursion that performs at every level needs room; the mapping
/// is reserved lazily (`MAP_NORESERVE`), so unused pages cost nothing.
const STACK_SIZE: usize = 16 << 20;

pub const WORD_BYTES: i32 = size_of::<u64>() as i32;
pub const RAISE_RESUMED: i64 = 2;
pub const NO_MATCH: i64 = 3;

/// Byte offsets into a handle descriptor written by generated code.
pub mod descriptor {
    use super::WORD_BYTES;
    pub const BODY: i32 = 0;
    pub const ENV: i32 = BODY + WORD_BYTES;
    pub const RET: i32 = ENV + WORD_BYTES;
    pub const STATEFUL: i32 = RET + WORD_BYTES;
    pub const STATE: i32 = STATEFUL + WORD_BYTES;
    pub const CLAUSES: i32 = STATE + WORD_BYTES;
    /// Followed by the clause code pointers, one per operation.
    pub const CLAUSE0: i32 = CLAUSES + WORD_BYTES;
    pub const HEADER_WORDS: usize = (CLAUSE0 / WORD_BYTES) as usize;
}

/// The run-time context every generated function receives first. Generated
/// code reads only `unwinding` (offset 0); the rest is private to Rust.
#[repr(C)]
pub struct Rt {
    pub unwinding: Cell<u64>,
    state: RefCell<State>,
    error: RefCell<Option<String>>,
    evidence: Rc<EvidenceVector>,
    evidence_id: u64,
    code: Rc<dyn Any>,
}

#[derive(Default)]
struct State {
    /// Heap words allocated by generated code (closure and environment
    /// records); freed when the run ends.
    arena: Vec<Box<[u64]>>,
    /// Every handler installed in this run; kept until the run ends so that
    /// a stale capability is detected instead of dangling. Boxed: a
    /// capability is the record's address, which must not move.
    #[allow(clippy::vec_box)]
    handlers: Vec<Box<HandlerRec>>,
    /// Contexts of the fibers being run, innermost last.
    running: Vec<*mut FiberContext>,
    /// The operation the parking fiber requested.
    pending: Option<Request>,
    /// A continuation can be passed to a helper as a function value.
    /// Its token must never alias another activation, even after expiry.
    last_token: u64,
    continuations: BTreeMap<u64, Cont>,
    fibers: u64,
}

struct Request {
    target: *const HandlerRec,
    op: u32,
    args: Vec<u64>,
}

pub struct HandlerRec {
    env: u64,
    ret: u64,
    clauses: Vec<u64>,
    stateful: bool,
    state: Cell<u64>,
    active: Cell<bool>,
}

/// What the fiber trampoline runs, and where it leaves the result.
struct Start {
    rt: *const Rt,
    body: u64,
    env: u64,
    cap: u64,
    result: Cell<u64>,
}

/// A one-shot continuation handed to an operation clause.
struct Cont {
    parked: Option<Parked>,
    tail: Option<u64>,
    handler: *const HandlerRec,
    start: *const Start,
}

impl Rt {
    pub fn new(code: Rc<dyn Any>) -> Result<Box<Self>, String> {
        let mut registry = EvidenceRegistry::new();
        let evidence = EvidenceVector::install(&mut registry, &[]).map_err(|e| format!("{e:?}"))?;
        let evidence_id = registry.fresh().map_err(|e| format!("{e:?}"))?;
        Ok(Box::new(Self {
            unwinding: Cell::new(0),
            state: RefCell::default(),
            error: RefCell::default(),
            evidence: Rc::new(evidence),
            evidence_id,
            code,
        }))
    }
    /// Decode only records allocated by this run. No pointer supplied by a
    /// program is dereferenced when copying an aggregate result to the host.
    pub fn record(&self, address: u64, fields: usize) -> Result<Vec<u64>, String> {
        self.state
            .borrow()
            .arena
            .iter()
            .find(|block| block.as_ptr() as u64 == address && block.len() == fields.max(1))
            .map(|block| block[..fields].to_vec())
            .ok_or_else(|| "invalid aggregate result".to_owned())
    }

    pub fn error(&self) -> Option<String> {
        self.error.borrow().clone()
    }
    /// Fibers started during the run.
    pub fn fibers(&self) -> u64 {
        self.state.borrow().fibers
    }
    fn fault(&self, message: impl Into<String>) -> u64 {
        let mut error = self.error.borrow_mut();
        if error.is_none() {
            *error = Some(message.into());
        }
        self.unwinding.set(1);
        0
    }
    fn faulted(&self) -> bool {
        self.error.borrow().is_some()
    }
    fn push(&self, ctx: *const FiberContext) {
        self.state.borrow_mut().running.push(ctx.cast_mut());
    }
    fn pop(&self) {
        self.state.borrow_mut().running.pop();
    }
    fn resumption(&self, value: u64) -> Resumption {
        Resumption::value(self.evidence_id, value)
    }

    /// Run the fiber until it parks or exits, with its context on the
    /// running stack meanwhile.
    fn run_fiber(&self, fiber: Fiber) -> Outcome {
        self.push(fiber.context_ptr());
        let outcome = fiber.start();
        self.pop();
        outcome
    }
    fn resume_fiber(&self, parked: Parked, value: u64) -> Option<Outcome> {
        self.push(parked.fiber().context_ptr());
        let outcome = parked.resume(self.resumption(value));
        self.pop();
        match outcome {
            Ok(outcome) => Some(outcome),
            Err(rejected) => {
                self.fault(format!("resume rejected: {:?}", rejected.error));
                None
            }
        }
    }
    /// Cancel a continuation nobody resumed: its pending operation returns
    /// with `unwinding` set, and its generated frames return to the entry.
    ///
    /// The cancelled fiber's trampoline clears `unwinding` when it ends;
    /// the enclosing state is restored afterwards, so cancelling an inner
    /// fiber while an outer one unwinds keeps the outer one unwinding.
    fn cancel(&self, parked: Parked) {
        let enclosing = self.unwinding.get();
        self.push(parked.fiber().context_ptr());
        let outcome = parked.cancel();
        self.pop();
        if !self.faulted() {
            self.unwinding.set(enclosing);
        }
        if let Outcome::Parked(again) = outcome {
            // Generated code never parks while unwinding; this is the fiber
            // crate's documented abandonment fallback.
            drop(again);
            self.fault("a cancelled continuation parked again");
        }
    }

    /// Route the requests of a handled body's fiber until the body finishes
    /// (the return clause's value) or an operation clause for this handler
    /// returns (that clause's value).
    fn drive(&self, handler: *const HandlerRec, start: *const Start, mut outcome: Outcome) -> u64 {
        // SAFETY: handler records live in `State::handlers` until the run
        // ends; `start` lives in the `handle` call frame, which is below
        // every frame that can reach this loop for that handler.
        let h = unsafe { &*handler };
        loop {
            match outcome {
                Outcome::Exited(exit) => {
                    if self.faulted() || exit.status != exit::COMPLETE {
                        return self.fault_or_zero();
                    }
                    h.active.set(false);
                    let result = unsafe { (*start).result.get() };
                    return call(self, h.ret, &[h.env, result, h.state.get()]);
                }
                Outcome::Parked(parked) => {
                    let Some(request) = self.state.borrow_mut().pending.take() else {
                        self.cancel(parked);
                        return self.fault("a fiber parked without a request");
                    };
                    if std::ptr::eq(request.target, handler) {
                        let Some(&clause) = h.clauses.get(request.op as usize) else {
                            self.cancel(parked);
                            return self.fault("unknown operation");
                        };
                        let next_token = self.state.borrow().last_token.checked_add(1);
                        let Some(token) = next_token else {
                            self.cancel(parked);
                            return self.fault("continuation token exhaustion");
                        };
                        let mut active = self.state.borrow_mut();
                        active.last_token = token;
                        active.continuations.insert(
                            token,
                            Cont {
                                parked: Some(parked),
                                tail: None,
                                handler,
                                start,
                            },
                        );
                        drop(active);
                        // The request owns its arguments until the clause
                        // returns, including while a nested resumption runs.
                        let value = call(
                            self,
                            clause,
                            &[h.env, token, h.state.get(), request.args.as_ptr() as u64],
                        );
                        let k = self
                            .state
                            .borrow_mut()
                            .continuations
                            .remove(&token)
                            .expect("only the installing driver removes a continuation");
                        if let Some(parked) = k.parked {
                            if let Some(answer) = k.tail
                                && !self.faulted()
                            {
                                let Some(next) = self.resume_fiber(parked, answer) else {
                                    return 0;
                                };
                                outcome = next;
                                continue;
                            }
                            self.cancel(parked);
                        }
                        return if self.faulted() { 0 } else { value };
                    }
                    // An outer handler's operation: perform it here and hand
                    // the answer back to the inner fiber.
                    let value = self.perform_now(request.target, request.op, request.args);
                    if self.unwinding.get() != 0 {
                        self.cancel(parked);
                        return 0;
                    }
                    match self.resume_fiber(parked, value) {
                        Some(next) => outcome = next,
                        None => return 0,
                    }
                }
            }
        }
    }
    fn fault_or_zero(&self) -> u64 {
        if !self.faulted() && self.unwinding.get() == 0 {
            return self.fault("a handled body exited abnormally");
        }
        0
    }

    /// Park the running fiber with an operation for `target`; the value it
    /// is resumed with is the operation's result.
    fn perform_now(&self, target: *const HandlerRec, op: u32, args: Vec<u64>) -> u64 {
        // SAFETY: as in `drive`.
        if !unsafe { &*target }.active.get() {
            return self.fault("operation performed on a handler that is no longer installed");
        }
        let Some(&ctx) = self.state.borrow().running.last() else {
            return self.fault("unhandled effect operation");
        };
        self.state.borrow_mut().pending = Some(Request { target, op, args });
        // SAFETY: `ctx` is the context of the fiber running this code (the
        // innermost entry of `running`), so it is the running generated
        // entry's context, as `vesper_fiber_park` requires.
        let signal = unsafe {
            (*ctx).park = ParkRequest {
                evidence: self.evidence_id,
                op,
                ..ParkRequest::default()
            };
            vesper_fiber_park(ctx)
        };
        if signal.is_null() {
            return self.fault("fiber park rejected");
        }
        // SAFETY: a non-null result points at the context's resume signal.
        let signal = unsafe { *signal };
        if signal.kind == ResumeKind::Cancelled as u32 {
            self.unwinding.set(1);
            return 0;
        }
        signal.value
    }
}

/// Call generated code `f` with `rt` and `args` (all words).
fn call(rt: &Rt, f: u64, args: &[u64]) -> u64 {
    let r = rt as *const Rt as u64;
    type F2 = unsafe extern "C" fn(u64, u64, u64) -> u64;
    type F3 = unsafe extern "C" fn(u64, u64, u64, u64) -> u64;
    type F4 = unsafe extern "C" fn(u64, u64, u64, u64, u64) -> u64;
    // SAFETY: `f` is a finalized function of this run's module whose
    // signature is `(rt, words..) -> word` with exactly `args.len()` words
    // for the body, return clause or operation clause respectively.
    unsafe {
        match *args {
            [a, b] => std::mem::transmute::<u64, F2>(f)(r, a, b),
            [a, b, c] => std::mem::transmute::<u64, F3>(f)(r, a, b, c),
            [a, b, c, d] => std::mem::transmute::<u64, F4>(f)(r, a, b, c, d),
            _ => rt.fault("too many words for a generated call"),
        }
    }
}

/// Enter a linked, closed program. Scalar entries return their result directly.
/// A product entry copies the value into caller storage while the arena is live.
/// On an ABI fault no result is copied and the process terminates.
///
/// # Safety
/// `entry` and `copy` must be generated together with this runtime's calling
/// convention and remain linked until all fibers finish. When `copy` is
/// present, `out` must address writable storage for the whole native result.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vesper_handlers_run(
    entry: unsafe extern "C" fn(*const Rt) -> u64,
    copy: Option<unsafe extern "C" fn(u64, *mut u64) -> u64>,
    out: *mut u64,
) -> u64 {
    let result = Rt::new(Rc::new(())).and_then(|rt| {
        // SAFETY: the caller provided a linked handler-ABI entry point.
        let word = unsafe { entry(&*rt) };
        if let Some(error) = rt.error() {
            return Err(error);
        }
        Ok(match copy {
            // SAFETY: the result belongs to this live arena and the caller
            // supplied a matching layout-specific copier and output buffer.
            Some(copy) => unsafe { copy(word, out) },
            None => word,
        })
    });
    result.unwrap_or_else(|error| {
        eprintln!("handler runtime failed: {error}");
        std::process::abort()
    })
}

unsafe extern "C" fn trampoline(_ctx: *mut FiberContext, arg: u64) -> u64 {
    // SAFETY: `arg` is the `Start` the `handle` call frame owns; it outlives
    // the fiber (the frame waits for the body to exit or be cancelled).
    let start = unsafe { &*(arg as *const Start) };
    let rt = unsafe { &*start.rt };
    let value = call(rt, start.body, &[start.env, start.cap]);
    start.result.set(value);
    if rt.unwinding.get() != 0 {
        if rt.faulted() {
            return exit::FAILED;
        }
        // A cancellation ends at the cancelled fiber's own entry.
        rt.unwinding.set(0);
        return exit::CANCELLED;
    }
    exit::COMPLETE
}

/// `vesper_handlers_handle(rt, descriptor) -> word`: install a handler, run
/// the body on a fiber, and route its operations.
///
/// # Safety
///
/// Called only by code this module's lowering generated, with the `rt` it
/// was entered with and pointers it wrote (descriptors, argument arrays,
/// continuations and capabilities this runtime handed out).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vesper_handlers_handle(rt: *const Rt, desc: *const u64) -> u64 {
    // SAFETY: generated code passes its own `rt` and a descriptor it wrote
    // (`descriptor` layout, `CLAUSES` words of clause pointers).
    let rt = unsafe { &*rt };
    if rt.unwinding.get() != 0 {
        return 0;
    }
    let word = |offset: i32| unsafe { *desc.add((offset / WORD_BYTES) as usize) };
    let count = word(descriptor::CLAUSES) as usize;
    let clauses = (0..count)
        .map(|i| word(descriptor::CLAUSE0 + WORD_BYTES * i as i32))
        .collect();
    let record = Box::new(HandlerRec {
        env: word(descriptor::ENV),
        ret: word(descriptor::RET),
        clauses,
        stateful: word(descriptor::STATEFUL) != 0,
        state: Cell::new(word(descriptor::STATE)),
        active: Cell::new(true),
    });
    let handler: *const HandlerRec = &*record;
    {
        let mut state = rt.state.borrow_mut();
        state.handlers.push(record);
        state.fibers += 1;
    }
    let start = Start {
        rt,
        body: word(descriptor::BODY),
        env: word(descriptor::ENV),
        cap: handler as u64,
        result: Cell::new(0),
    };
    // SAFETY: the trampoline is a valid entry; `start` outlives the fiber
    // (this frame drives it to exit or cancellation before returning).
    let fiber = unsafe {
        Fiber::new(
            trampoline,
            &start as *const Start as u64,
            rt.evidence.clone(),
            rt.code.clone(),
            FiberConfig {
                stack_size: STACK_SIZE,
                ..FiberConfig::default()
            },
        )
    };
    let fiber = match fiber {
        Ok(fiber) => fiber,
        Err(e) => return rt.fault(format!("fiber: {e}")),
    };
    let outcome = rt.run_fiber(fiber);
    let value = rt.drive(handler, &start, outcome);
    // SAFETY: handler records are kept until the run ends.
    unsafe { &*handler }.active.set(false);
    value
}

/// `vesper_handlers_perform(rt, cap, op, args, count) -> word`.
///
/// # Safety
///
/// Called only by code this module's lowering generated, with the `rt` it
/// was entered with and pointers it wrote (descriptors, argument arrays,
/// continuations and capabilities this runtime handed out).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vesper_handlers_perform(
    rt: *const Rt,
    cap: u64,
    op: u64,
    args: *const u64,
    count: u64,
) -> u64 {
    // SAFETY: generated code passes its `rt` and `count` words at `args`.
    let rt = unsafe { &*rt };
    if rt.unwinding.get() != 0 {
        return 0;
    }
    let args = (0..count as usize)
        .map(|i| unsafe { *args.add(i) })
        .collect();
    rt.perform_now(cap as *const HandlerRec, op as u32, args)
}

/// A clause ending in a resumption can return directly to the driver.
/// The driver consumes the parked fiber after the clause frame has gone,
/// keeping a long run of tail resumptions at constant control-stack depth.
///
/// # Safety
/// `rt` must be a live runtime. It validates the opaque token `k`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vesper_handlers_tail_resume(
    rt: *const Rt,
    k: u64,
    value: u64,
    state: u64,
) -> u64 {
    let rt = unsafe { &*rt };
    let mut active = rt.state.borrow_mut();
    let Some(k) = active.continuations.get_mut(&k) else {
        return rt.fault("expired continuation");
    };
    if k.parked.is_none() || k.tail.is_some() {
        return rt.fault("a one-shot continuation was resumed twice");
    }
    let handler = unsafe { &*k.handler };
    if handler.stateful {
        handler.state.set(state);
    }
    k.tail = Some(value);
    0
}

/// `vesper_handlers_resume(rt, k, value, state) -> word`: resume a one-shot
/// continuation and return the value of the rest of its `handle`.
///
/// # Safety
/// `rt` must be a live runtime. It validates the opaque token `k`. For
/// a live token, `value` and `state` must match the operation's signature.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vesper_handlers_resume(
    rt: *const Rt,
    k: u64,
    value: u64,
    state: u64,
) -> u64 {
    let rt = unsafe { &*rt };
    if rt.unwinding.get() != 0 {
        return 0;
    }
    let mut active = rt.state.borrow_mut();
    let Some(k) = active.continuations.get_mut(&k) else {
        return rt.fault("expired continuation");
    };
    let Some(parked) = k.parked.take_if(|_| k.tail.is_none()) else {
        return rt.fault("a one-shot continuation was resumed twice");
    };
    let (handler, start) = (k.handler, k.start);
    drop(active);
    // The driver owns both records until the clause returns.
    let h = unsafe { &*handler };
    if h.stateful {
        h.state.set(state);
    }
    match rt.resume_fiber(parked, value) {
        Some(outcome) => rt.drive(handler, start, outcome),
        None => 0,
    }
}

/// `vesper_handlers_alloc(rt, words) -> pointer` to zeroed words that live
/// until the run ends.
///
/// # Safety
///
/// Called only by code this module's lowering generated, with the `rt` it
/// was entered with and pointers it wrote (descriptors, argument arrays,
/// continuations and capabilities this runtime handed out).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vesper_handlers_alloc(rt: *const Rt, words: u64) -> u64 {
    let rt = unsafe { &*rt };
    let mut block = vec![0u64; words.max(1) as usize].into_boxed_slice();
    let ptr = block.as_mut_ptr() as u64;
    rt.state.borrow_mut().arena.push(block);
    ptr
}

/// `vesper_handlers_fault(rt, code)`: a run-time check failed.
///
/// # Safety
///
/// Called only by code this module's lowering generated, with the `rt` it
/// was entered with and pointers it wrote (descriptors, argument arrays,
/// continuations and capabilities this runtime handed out).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vesper_handlers_fault(rt: *const Rt, code: u64) -> u64 {
    let rt = unsafe { &*rt };
    rt.fault(match code as i64 {
        RAISE_RESUMED => "raise resumed".to_owned(),
        NO_MATCH => "non-exhaustive match".to_owned(),
        other => format!("run-time fault {other}"),
    })
}
