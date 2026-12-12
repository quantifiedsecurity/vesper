//! One-shot fibers running generated code on pinned stacks.
//!
//! Ownership summary (see the RFC for the full contract):
//! * [`Fiber`] owns the context, stack, data frame, a share of the evidence
//!   vector and a share of the code that the stack may return into.
//! * [`Parked`] is the one-shot continuation. It is move-only; `resume`
//!   consumes it, and a rejected resume hands it back in [`Rejected`].
//! * [`ContinuationTable`] maps raw `(fiber_id, generation)` tokens (the value
//!   a completion queue carries) back to their owned continuation and rejects
//!   unknown, repeated and stale tokens without consuming anything.
//!
//! Lifecycle (explicit owners, see RFC §5):
//! * [`Fiber::cancel`] cancels a fiber before it starts: no generated code
//!   runs and the result is an [`Exit`] with status `CANCELLED`.
//! * [`Parked::cancel`] delivers exactly one `Cancelled` resume. A fiber whose
//!   cancellation edge parks again comes back as [`Outcome::Parked`]: the live
//!   continuation stays owned by the caller, never reported as completion.
//! * [`ContinuationTable::cancel_all`] cancels every owned continuation once
//!   and keeps those that re-park (at their new generation).
//! * `Drop` is the unrecoverable fallback, not a protocol: dropping a
//!   [`Parked`] delivers at most one best-effort `Cancelled` resume; if the
//!   fiber parks again it is abandoned (stack, context and data freed while
//!   nothing can run on or point into them) and counted by
//!   [`abandoned_fibers`]. Source-level linear exhaustion is never derived
//!   from Rust RAII, the counter or `mem::forget`; `mem::forget` of a
//!   continuation simply leaks its stack, code share and evidence share.
use crate::abi::{
    ABI_VERSION, CONTEXT_MAGIC, EvidenceId, FLAG_FP_ENV_SAVED, FLAG_STACK_PINNED, FiberContext,
    FiberState, ParkRequest, ResumeKind, ResumeSignal, WORD_BYTES, exit,
};
use crate::data::DataFrame;
use crate::evidence::EvidenceVector;
use crate::image::{FiberImage, ImageError, RegisterFrame, StackImage};
use crate::stack::FiberStack;
pub(crate) mod stack_slab;
use crate::switch::{initial_stack, vesper_fiber_switch};
use std::any::Any;
use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::io;
use std::ptr::NonNull;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use vesper_pulse::frames::{FrameError, FrameStack};

/// Generated fiber entry: `(ctx, arg) -> exit status`.
pub type EntryFn = unsafe extern "C" fn(*mut FiberContext, u64) -> u64;

static NEXT_FIBER: AtomicU64 = AtomicU64::new(1);

fn allocate_fiber_id(counter: &AtomicU64) -> io::Result<u64> {
    let mut id = counter.load(Ordering::Relaxed);
    loop {
        let next = id
            .checked_add(1)
            .ok_or_else(|| io::Error::other("fiber identities exhausted"))?;
        match counter.compare_exchange_weak(id, next, Ordering::Relaxed, Ordering::Relaxed) {
            Ok(_) => return Ok(id),
            Err(current) => id = current,
        }
    }
}

fn next_generation(generation: u64) -> Option<u64> {
    generation.checked_add(1)
}
thread_local! {
    static ABANDONED: Cell<u64> = const { Cell::new(0) };
}

/// Number of fibers on this thread that were dropped while still parked after
/// their cancellation resume (their linear obligations were not discharged).
/// Diagnostic only: it is not an obligation audit and does not see leaked
/// (`mem::forget`) continuations.
pub fn abandoned_fibers() -> u64 {
    ABANDONED.with(Cell::get)
}

/// Park entry called by generated code after it filled `ctx.park`.
///
/// Returns a pointer to `ctx.resume` once resumed, or null if `ctx` is not a
/// running current-ABI context (generated code must then exit with
/// [`exit::ABI_VIOLATION`]).
///
/// The park entry has no frame of its own: it validates the context in
/// [`park_prepare`] and then *tail-jumps* into the switch with the stack
/// pointer it was called with. The saved switch frame's return address is
/// therefore the call site in the parking code, and the frame below the
/// switch frame is the parking function's own. That is what lets
/// [`crate::unwind`] walk a parked stack with only the generated code's CFI.
/// The resumer passes `&ctx.resume` as the switch argument, which the switch
/// returns here.
///
/// # Safety
/// `ctx` must be null or the context passed to the running generated entry.
#[unsafe(no_mangle)]
#[unsafe(naked)]
pub unsafe extern "C" fn vesper_fiber_park(ctx: *mut FiberContext) -> *const ResumeSignal {
    // SysV x86_64: rdi = ctx. The push realigns the stack for the call.
    #[cfg(all(target_arch = "x86_64", not(windows)))]
    std::arch::naked_asm!(
        "push rdi",
        "call {prepare}",
        "pop rdi",
        "test rax, rax",
        "jz 2f",
        "mov rsi, [rdi + {scheduler}]",
        "lea rdi, [rdi + {saved}]",
        "xor edx, edx",
        "jmp {switch}",
        "2:",
        "xor eax, eax",
        "ret",
        prepare = sym park_prepare,
        switch = sym vesper_fiber_switch,
        saved = const crate::abi::offsets::CTX_SAVED_SP,
        scheduler = const crate::abi::offsets::CTX_SCHEDULER_SP,
    );
    // Microsoft x64: rcx = ctx; 8 (push) + 32 (shadow space) keeps the call
    // 16-byte aligned. The switch takes rcx, rdx, r8.
    #[cfg(all(target_arch = "x86_64", windows))]
    std::arch::naked_asm!(
        "push rcx",
        "sub rsp, 32",
        "call {prepare}",
        "add rsp, 32",
        "pop rcx",
        "test rax, rax",
        "jz 2f",
        "mov rdx, [rcx + {scheduler}]",
        "lea rcx, [rcx + {saved}]",
        "xor r8d, r8d",
        "jmp {switch}",
        "2:",
        "xor eax, eax",
        "ret",
        prepare = sym park_prepare,
        switch = sym vesper_fiber_switch,
        saved = const crate::abi::offsets::CTX_SAVED_SP,
        scheduler = const crate::abi::offsets::CTX_SCHEDULER_SP,
    );
    // AAPCS64 / Apple arm64: x0 = ctx, x30 = return address. The frame
    // record is popped again before the jump, so the switch saves the
    // caller's x29/x30.
    #[cfg(target_arch = "aarch64")]
    std::arch::naked_asm!(
        "stp x29, x30, [sp, #-16]!",
        "mov x29, sp",
        "str x0, [sp, #-16]!",
        "bl {prepare}",
        "mov x9, x0",
        "ldr x0, [sp], #16",
        "ldp x29, x30, [sp], #16",
        "cbz x9, 2f",
        "ldr x1, [x0, #{scheduler}]",
        "add x0, x0, #{saved}",
        "mov x2, #0",
        "b {switch}",
        "2:",
        "mov x0, #0",
        "ret",
        prepare = sym park_prepare,
        switch = sym vesper_fiber_switch,
        saved = const crate::abi::offsets::CTX_SAVED_SP,
        scheduler = const crate::abi::offsets::CTX_SCHEDULER_SP,
    );
}

/// The checks and state change of [`vesper_fiber_park`]: 1 if `ctx` is a
/// running current-ABI context, now marked parked at its next generation,
/// else 0 (nothing changed).
unsafe extern "C" fn park_prepare(ctx: *mut FiberContext) -> u64 {
    if ctx.is_null() {
        return 0;
    }
    // SAFETY: the caller passes its own live context; fields are accessed
    // through the raw pointer only.
    unsafe {
        if (*ctx).magic != CONTEXT_MAGIC
            || (*ctx).abi_version != ABI_VERSION
            || (*ctx).state != FiberState::Running as u32
        {
            return 0;
        }
        let Some(generation) = next_generation((*ctx).generation) else {
            return 0;
        };
        (*ctx).state = FiberState::Parked as u32;
        (*ctx).generation = generation;
        crate::unwind::capture_on_park((*ctx).scheduler_sp);
    }
    1
}

unsafe extern "C" fn fiber_main(ctx: *mut FiberContext, _arg: u64) -> ! {
    // SAFETY: `ctx` was installed by `Fiber::new` and outlives the fiber.
    unsafe {
        let entry: EntryFn = std::mem::transmute::<u64, EntryFn>((*ctx).entry);
        let status = entry(ctx, (*ctx).entry_arg);
        (*ctx).exit_status = status;
        (*ctx).state = FiberState::Exited as u32;
        let mut discarded = 0u64;
        vesper_fiber_switch(&mut discarded, (*ctx).scheduler_sp, 0);
    }
    // An exited context is never switched to again.
    std::process::abort()
}

/// Parameters for a new fiber.
#[derive(Clone, Copy, Debug)]
pub struct FiberConfig {
    pub stack_size: usize,
    pub data_bytes: usize,
    /// Reserve the stack at exactly this address (see
    /// [`FiberStack::with_fixed_base`]): the reservation then also holds the
    /// fiber context, so every address a parked fiber's stack bytes can
    /// refer to is the same in any fiber created at this base, which is what
    /// [`Parked::image`] and [`Fiber::from_image`] need. Creation fails with
    /// [`io::ErrorKind::AlreadyExists`] while anything else occupies the
    /// range; nothing is ever replaced. `None` (the default) keeps the
    /// kernel-chosen placement and a heap-allocated context.
    pub fixed_stack_base: Option<usize>,
}

impl Default for FiberConfig {
    fn default() -> Self {
        Self {
            stack_size: crate::stack::DEFAULT_STACK_SIZE,
            data_bytes: 64,
            fixed_stack_base: None,
        }
    }
}

impl FiberConfig {
    /// This configuration at a currently free fixed address (see
    /// [`FiberStack::free_fixed_base`]).
    pub fn at_free_fixed_base(self) -> io::Result<Self> {
        Ok(Self {
            fixed_stack_base: Some(FiberStack::free_fixed_base(self.stack_size)?),
            ..self
        })
    }
}

pub struct Fiber {
    ctx: NonNull<FiberContext>,
    stack: stack_slab::Lease,
    data: DataFrame,
    evidence: Rc<EvidenceVector>,
    /// Keeps the machine code alive while any frame on `stack` may return into
    /// it. Dropped only together with the stack.
    code: Rc<dyn Any>,
    parks: u64,
    cancel_on_drop: bool,
    /// The context lives in the stack reservation's context page (fixed
    /// stacks) rather than in its own heap allocation.
    ctx_in_stack: bool,
    capture_scheduler: bool,
    scheduler_image: Option<Box<StackImage>>,
}

impl fmt::Debug for Fiber {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Fiber")
            .field("id", &self.id())
            .field("state", &self.state())
            .finish_non_exhaustive()
    }
}

impl Fiber {
    /// Prepare a fiber that will call `entry(ctx, arg)` on its own stack.
    ///
    /// # Safety
    /// `entry` must follow the ABI entry contract and must be machine code
    /// owned (directly or transitively) by `code`.
    pub unsafe fn new(
        entry: EntryFn,
        arg: u64,
        evidence: Rc<EvidenceVector>,
        code: Rc<dyn Any>,
        config: FiberConfig,
    ) -> io::Result<Self> {
        let fiber_id = allocate_fiber_id(&NEXT_FIBER)?;
        let stack = stack_slab::Lease::new(config.stack_size, config.fixed_stack_base)?;
        let data = DataFrame::new(config.data_bytes);
        let context = FiberContext {
            magic: CONTEXT_MAGIC,
            abi_version: ABI_VERSION,
            state: FiberState::Created as u32,
            flags: FLAG_STACK_PINNED | FLAG_FP_ENV_SAVED,
            generation: 0,
            fiber_id,
            saved_sp: 0,
            scheduler_sp: 0,
            evidence: evidence.header(),
            data_base: data.base(),
            data_len: data.len() as u64,
            park: ParkRequest::default(),
            resume: ResumeSignal::default(),
            entry: entry as *const () as u64,
            entry_arg: arg,
            exit_status: 0,
            result: 0,
            stack_base: stack.base() as u64,
            stack_len: stack.len() as u64,
        };
        let ctx_in_stack = stack.context_slot().is_some();
        let ctx = match stack.context_slot() {
            Some(slot) => {
                let slot = slot.cast::<FiberContext>();
                // SAFETY: the context page is page-aligned, read/write, at
                // least one page long and owned by this fiber's stack.
                unsafe { slot.write(context) };
                NonNull::new(slot).unwrap()
            }
            None => NonNull::new(Box::into_raw(Box::new(context))).unwrap(),
        };
        // SAFETY: the stack is fresh, aligned and exclusively ours.
        #[cfg(not(windows))]
        let sp = unsafe { initial_stack(stack.top() as u64, ctx.as_ptr(), fiber_main) };
        // SAFETY: as above; Windows also installs the stack's TEB limits.
        #[cfg(windows)]
        let sp = unsafe {
            initial_stack(
                stack.top() as u64,
                ctx.as_ptr(),
                fiber_main,
                stack.teb_limits(),
            )
        };
        // SAFETY: just allocated.
        unsafe { (*ctx.as_ptr()).saved_sp = sp };
        Ok(Self {
            ctx,
            stack,
            data,
            evidence,
            code,
            parks: 0,
            cancel_on_drop: true,
            ctx_in_stack,
            capture_scheduler: false,
            scheduler_image: None,
        })
    }
    /// Save the scheduler's active stack at each park, for host backtraces.
    /// Opt-in because it copies stack memory. Never serialized in FiberImage.
    pub fn capture_scheduler(&mut self, capture: bool) {
        self.capture_scheduler = capture;
    }
    /// Whether this fiber's stack and context are at a fixed address, so
    /// that it can be imaged ([`Parked::image`]) and restored.
    pub fn is_fixed_address(&self) -> bool {
        self.ctx_in_stack
    }
    /// `(start, len)` of the stack reservation (including any context page
    /// and guard).
    pub fn reservation(&self) -> (u64, u64) {
        (
            self.stack.reservation_base() as u64,
            self.stack.reservation_len() as u64,
        )
    }
    /// `[base, top)` of the usable stack.
    pub fn stack_range(&self) -> (u64, u64) {
        (self.stack.base() as u64, self.stack.top() as u64)
    }

    /// Restore a parked activation from `image` onto `template`, a created
    /// fiber of the same entry, argument, code owner, evidence vector, data
    /// size and stack size, at the image's fixed reservation (normally one
    /// made from the same [`FiberConfig`] after the captured fiber's
    /// reservation was released). The stack bytes, generation, park request,
    /// park count and data frame are copied in; the restored continuation has
    /// the template's fiber id. Any difference is a typed error that hands
    /// the template back untouched.
    ///
    /// A restored continuation is a new owner of the activation's
    /// obligations: the image does not discharge or transfer the captured
    /// fiber's. Rust ownership here is not the Vesper linear typing rules;
    /// restoring the same image twice re-runs everything after the park
    /// twice, which is what a checkpoint is for.
    pub fn from_image(template: Fiber, image: &FiberImage) -> Result<Parked, Box<ImageRejected>> {
        match template.check_image(image) {
            Ok(()) => {}
            Err(error) => return Err(Box::new(ImageRejected { error, template })),
        }
        let mut fiber = template;
        let c = fiber.ctx.as_ptr();
        let s = &image.stack;
        // SAFETY: check_image established that [saved_sp, top) lies inside
        // this fiber's own usable stack, which nothing is running on (it is
        // Created), and that the context is this fiber's own.
        unsafe {
            std::ptr::copy_nonoverlapping(s.bytes.as_ptr(), s.saved_sp as *mut u8, s.bytes.len());
            (*c).saved_sp = s.saved_sp;
            (*c).generation = image.generation;
            (*c).park = image.park;
            (*c).resume = ResumeSignal::default();
            (*c).state = FiberState::Parked as u32;
        }
        fiber.data.bytes_mut().copy_from_slice(&image.data);
        fiber.parks = image.parks;
        Ok(Parked {
            fiber: Box::new(fiber),
        })
    }

    fn check_image(&self, image: &FiberImage) -> Result<(), ImageError> {
        if self.state() != FiberState::Created {
            return Err(ImageError::NotFresh);
        }
        image.validate()?;
        let ctx = self.ctx();
        if ctx.entry != image.entry {
            return Err(ImageError::EntryMismatch {
                captured: image.entry,
                template: ctx.entry,
            });
        }
        if ctx.entry_arg != image.entry_arg {
            return Err(ImageError::ArgumentMismatch {
                captured: image.entry_arg,
                template: ctx.entry_arg,
            });
        }
        let (code, evidence) =
            crate::image::anchor_matches(image.anchor, &self.code, &self.evidence);
        if !code {
            return Err(ImageError::CodeMismatch);
        }
        if !evidence || self.evidence.header() as u64 != image.evidence_header {
            return Err(ImageError::EvidenceMismatch);
        }
        let ids: Vec<_> = self.evidence.slots().iter().map(|s| s.identity).collect();
        if ids != image.evidence {
            return Err(ImageError::EvidenceMismatch);
        }
        if self.data.len() != image.data.len() {
            return Err(ImageError::DataSize {
                captured: image.data.len(),
                template: self.data.len(),
            });
        }
        if !self.ctx_in_stack {
            return Err(ImageError::NotFixedAddress);
        }
        let (base, len) = self.reservation();
        if base != image.reservation_base {
            return Err(ImageError::AddressMismatch {
                captured: image.reservation_base,
                template: base,
            });
        }
        if len != image.reservation_len || self.stack.top() as u64 != image.stack.top {
            return Err(ImageError::StackSize {
                captured: image.reservation_len,
                template: len,
            });
        }
        if self.ctx.as_ptr() as u64 != image.context
            || image.stack.saved_sp < self.stack.base() as u64
        {
            return Err(ImageError::Malformed(
                "context or stack pointer outside the template",
            ));
        }
        Ok(())
    }
    fn ctx(&self) -> &FiberContext {
        // SAFETY: owned; no generated code runs while `&self` is observable.
        unsafe { self.ctx.as_ref() }
    }
    pub fn id(&self) -> u64 {
        self.ctx().fiber_id
    }
    pub fn state(&self) -> FiberState {
        FiberState::from_raw(self.ctx().state).unwrap_or(FiberState::Poisoned)
    }
    pub fn context_ptr(&self) -> *const FiberContext {
        self.ctx.as_ptr()
    }
    pub fn data(&self) -> &[u8] {
        self.data.bytes()
    }
    pub fn data_mut(&mut self) -> &mut [u8] {
        self.data.bytes_mut()
    }
    pub fn evidence(&self) -> &EvidenceVector {
        &self.evidence
    }
    /// Cancel a fiber that never started. No generated code runs: there is no
    /// obligation to discharge yet. Returns an [`Exit`] with status
    /// [`exit::CANCELLED`], result 0, zero parks and the initial data image.
    /// The stack, context and code share are released when this returns.
    pub fn cancel(self) -> Exit {
        debug_assert_eq!(self.state(), FiberState::Created);
        Exit {
            fiber_id: self.id(),
            status: exit::CANCELLED,
            result: 0,
            data: self.data.bytes().to_vec(),
            parks: 0,
            data_relocations: self.data.relocations(),
        }
    }
    /// Start the fiber. Consumes the created fiber; returns the continuation
    /// if it parks.
    pub fn start(mut self) -> Outcome {
        debug_assert_eq!(self.state(), FiberState::Created);
        self.run(None);
        Box::new(self).into_outcome()
    }
    /// Switch onto the fiber stack until it parks or exits.
    fn run(&mut self, signal: Option<ResumeSignal>) {
        let c = self.ctx.as_ptr();
        let capture =
            crate::unwind::capture::begin(self.capture_scheduler, self.stack.top() as u64);
        // SAFETY: the fiber is Created or Parked (checked by callers), so its
        // saved_sp holds a valid switch frame on the pinned stack.
        unsafe {
            let mut signal = signal.unwrap_or_default();
            signal.data_base = self.data.base();
            (*c).resume = signal;
            (*c).data_base = self.data.base();
            (*c).data_len = self.data.len() as u64;
            (*c).state = FiberState::Running as u32;
            // Created generations are zero; parked generations are even.
            // A running generation may reach u64::MAX, but its next park is
            // rejected above rather than wrapping and revalidating old tokens.
            (*c).generation = next_generation((*c).generation)
                .expect("created or parked generation must have a successor");
            // The argument is what a parked fiber's `vesper_fiber_park`
            // returns (a fresh fiber's start trampoline ignores it).
            vesper_fiber_switch(
                &raw mut (*c).scheduler_sp,
                (*c).saved_sp,
                &raw const (*c).resume as u64,
            );
        }
        self.scheduler_image = capture.finish();
        // The fiber has run past every reload point that could observe a
        // retired allocation.
        self.data.release_retired();
        if self.state() == FiberState::Parked {
            self.parks += 1;
        }
    }
    fn into_outcome(self: Box<Self>) -> Outcome {
        match self.state() {
            FiberState::Parked => Outcome::Parked(Parked { fiber: self }),
            _ => {
                let ctx = self.ctx();
                Outcome::Exited(Exit {
                    fiber_id: ctx.fiber_id,
                    status: ctx.exit_status,
                    result: ctx.result,
                    data: self.data.bytes().to_vec(),
                    parks: self.parks,
                    data_relocations: self.data.relocations(),
                })
            }
        }
    }
}

impl Drop for Fiber {
    fn drop(&mut self) {
        // Unrecoverable fallback (explicit owners use `Parked::cancel`): a
        // dropped continuation is resumed at most once more, along its
        // cancellation edge. If it parks again it is abandoned. Freeing the
        // stack is then memory safe: no frame on it is executing, nothing can
        // resume it, and neither the data frame nor the runtime holds a
        // pointer into it (direct handlers must not retain stack addresses
        // past their call; see `Installation::direct`). Its remaining
        // obligations are lost and counted. Field order then frees the stack
        // before the data frame, evidence share and code share, so code
        // outlives every frame that could return into it.
        if self.state() == FiberState::Parked && self.cancel_on_drop {
            self.cancel_on_drop = false;
            let evidence = self.ctx().park.evidence;
            self.run(Some(ResumeSignal {
                kind: ResumeKind::Cancelled as u32,
                evidence,
                ..Default::default()
            }));
            if self.state() == FiberState::Parked {
                ABANDONED.with(|a| a.set(a.get() + 1));
            }
        }
        if !self.ctx_in_stack {
            // SAFETY: allocated by Box::into_raw in `new`; not running.
            drop(unsafe { Box::from_raw(self.ctx.as_ptr()) });
        }
        // A fixed-address context lives in the stack's context page and is
        // released with the stack (FiberContext has no destructor).
    }
}

/// Result of starting or resuming a fiber.
#[derive(Debug)]
pub enum Outcome {
    Parked(Parked),
    Exited(Exit),
}

impl Outcome {
    pub fn parked(self) -> Option<Parked> {
        match self {
            Outcome::Parked(p) => Some(p),
            Outcome::Exited(_) => None,
        }
    }
    pub fn exited(self) -> Option<Exit> {
        match self {
            Outcome::Exited(e) => Some(e),
            Outcome::Parked(_) => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Exit {
    pub fiber_id: u64,
    /// One of [`exit`].
    pub status: u64,
    pub result: u64,
    /// Final data frame image.
    pub data: Vec<u8>,
    pub parks: u64,
    pub data_relocations: u64,
}

impl Exit {
    pub fn completed(&self) -> bool {
        self.status == exit::COMPLETE
    }
    pub fn word(&self, index: usize) -> u64 {
        let start = index * WORD_BYTES;
        u64::from_le_bytes(self.data[start..start + WORD_BYTES].try_into().unwrap())
    }
}

/// How the resumer answers a park.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Resumption {
    pub evidence: EvidenceId,
    pub kind: ResumeKind,
    pub value: u64,
}

impl Resumption {
    pub fn value(evidence: EvidenceId, value: u64) -> Self {
        Self {
            evidence,
            kind: ResumeKind::Value,
            value,
        }
    }
    pub fn error(evidence: EvidenceId, code: u64) -> Self {
        Self {
            evidence,
            kind: ResumeKind::Error,
            value: code,
        }
    }
    pub fn cancelled(evidence: EvidenceId) -> Self {
        Self {
            evidence,
            kind: ResumeKind::Cancelled,
            value: 0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResumeError {
    /// The resumption names a different handler installation than the park.
    WrongEvidence {
        parked: EvidenceId,
        offered: EvidenceId,
    },
    /// No parked continuation with this fiber id is owned by the table (it was
    /// already resumed, or never inserted).
    UnknownToken,
    /// The fiber is parked, but at a later generation than the token.
    StaleToken { current: u64, offered: u64 },
}

impl fmt::Display for ResumeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for ResumeError {}

/// A rejected [`Fiber::from_image`] returns the untouched template.
#[derive(Debug)]
pub struct ImageRejected {
    pub error: ImageError,
    pub template: Fiber,
}

/// A rejected resume returns ownership of the untouched continuation.
#[derive(Debug)]
pub struct Rejected {
    pub error: ResumeError,
    pub continuation: Parked,
}

/// The raw one-shot continuation token, e.g. carried in `sqe.user_data`.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RawContinuation {
    pub fiber_id: u64,
    pub generation: u64,
}

/// A parked one-shot continuation (`k :_linear^own`).
///
/// ```compile_fail
/// fn twice(k: vesper_fiber_abi::Parked, r: vesper_fiber_abi::Resumption) {
///     let _ = k.resume(r);
///     let _ = k.resume(r); // error[E0382]: use of moved value
/// }
/// ```
///
/// Continuations stay on their originating thread (pinned stack, `Rc` code
/// and evidence shares); they are `!Send`:
///
/// ```compile_fail
/// fn send<T: Send>(_: T) {}
/// fn move_to_thread(k: vesper_fiber_abi::Parked) {
///     send(k); // error[E0277]: cannot be sent between threads safely
/// }
/// ```
#[derive(Debug)]
pub struct Parked {
    fiber: Box<Fiber>,
}

impl Parked {
    /// Include the last scheduler stack when captured and the table was
    /// extended with `CfiTable::with_host`.
    pub fn backtrace(
        &self,
        table: &crate::unwind::CfiTable,
        max_frames: usize,
    ) -> Result<crate::unwind::Backtrace, crate::unwind::UnwindError> {
        crate::unwind::walk(
            &self.stack_image(),
            &self.register_frame(),
            table,
            max_frames,
            self.fiber.scheduler_image.as_deref(),
        )
    }
    pub fn request(&self) -> ParkRequest {
        self.fiber.ctx().park
    }
    pub fn token(&self) -> RawContinuation {
        RawContinuation {
            fiber_id: self.fiber.id(),
            generation: self.fiber.ctx().generation,
        }
    }
    pub fn fiber_id(&self) -> u64 {
        self.fiber.id()
    }
    /// Deliver exactly one `Cancelled` resume for the current park.
    ///
    /// The fiber takes its cancellation edge. If that edge parks again (for
    /// example to await cleanup I/O), the live continuation is returned as
    /// [`Outcome::Parked`] at its new generation; it is not completed,
    /// dropped or reported as an error. Answer that park like any other.
    /// Never rejected: the signal names the parked evidence identity.
    pub fn cancel(self) -> Outcome {
        let evidence = self.request().evidence;
        match self.resume(Resumption::cancelled(evidence)) {
            Ok(outcome) => outcome,
            Err(_) => unreachable!("a cancellation for the parked evidence is never rejected"),
        }
    }
    pub fn fiber(&self) -> &Fiber {
        &self.fiber
    }
    /// The suspended data frame. Writes are observed by the fiber after it
    /// resumes (this is how completions deliver into mutable places).
    pub fn data(&self) -> &[u8] {
        self.fiber.data()
    }
    pub fn data_mut(&mut self) -> &mut [u8] {
        self.fiber.data_mut()
    }
    pub fn data_base(&self) -> u64 {
        self.fiber.data.base()
    }
    /// Move the suspended data frame to a new allocation.
    pub fn relocate_data(&mut self) {
        self.fiber.data.relocate();
    }
    /// Move the suspended data frame through a `vesper_pulse` frame stack.
    pub fn relocate_data_through(&mut self, frames: &mut FrameStack) -> Result<(), FrameError> {
        self.fiber.data.relocate_through(frames)
    }
    /// Words between the saved stack pointer and the stack top whose values
    /// point into the same physical stack, as `(address, value)` pairs. A
    /// non-empty result shows the stack cannot be moved by copying bytes.
    pub fn stack_self_pointers(&self) -> Vec<(u64, u64)> {
        let sp = self.fiber.ctx().saved_sp;
        let top = self.fiber.stack.top() as u64;
        let mut found = vec![];
        let mut at = sp;
        let word = WORD_BYTES as u64;
        while at + word <= top {
            // SAFETY: [saved_sp, top) is initialized, mapped, and not running.
            let value = unsafe { (at as *const u64).read() };
            if self.fiber.stack.contains(value) {
                found.push((at, value));
            }
            at += word;
        }
        found
    }
    /// The stack bytes `[saved_sp, top)` of the parked fiber, saved switch
    /// frame first.
    pub fn stack_image(&self) -> StackImage {
        let saved_sp = self.fiber.ctx().saved_sp;
        let top = self.fiber.stack.top() as u64;
        let len = (top - saved_sp) as usize;
        let mut bytes = vec![0u8; len];
        // SAFETY: [saved_sp, top) is initialized, mapped, inside this
        // fiber's stack, and nothing runs on it while parked.
        unsafe {
            std::ptr::copy_nonoverlapping(saved_sp as *const u8, bytes.as_mut_ptr(), len);
        }
        StackImage {
            saved_sp,
            top,
            bytes,
        }
    }
    /// The callee-saved registers and floating-point environment the fiber
    /// resumes with, decoded from its saved switch frame.
    pub fn register_frame(&self) -> RegisterFrame {
        self.stack_image()
            .register_frame()
            .expect("a parked fiber always holds a full switch frame")
    }
    /// A restorable image of this parked fiber. Needs a fixed-address
    /// stack ([`FiberConfig::fixed_stack_base`]).
    pub fn image(&self) -> Result<FiberImage, ImageError> {
        let f = &self.fiber;
        if !f.ctx_in_stack {
            return Err(ImageError::NotFixedAddress);
        }
        let ctx = f.ctx();
        let (reservation_base, reservation_len) = f.reservation();
        let image = FiberImage {
            stack: self.stack_image(),
            reservation_base,
            reservation_len,
            context: f.ctx.as_ptr() as u64,
            fiber_id: ctx.fiber_id,
            generation: ctx.generation,
            park: ctx.park,
            parks: f.parks,
            data: f.data.bytes().to_vec(),
            entry: ctx.entry,
            entry_arg: ctx.entry_arg,
            evidence_header: f.evidence.header() as u64,
            evidence: f.evidence.slots().iter().map(|s| s.identity).collect(),
            anchor: crate::image::anchor(&f.code, &f.evidence),
        };
        image.validate()?;
        Ok(image)
    }
    /// Resume exactly once. On rejection the continuation is returned intact.
    pub fn resume(mut self, resumption: Resumption) -> Result<Outcome, Rejected> {
        let parked = self.fiber.ctx().park.evidence;
        if resumption.evidence != parked {
            return Err(Rejected {
                error: ResumeError::WrongEvidence {
                    parked,
                    offered: resumption.evidence,
                },
                continuation: self,
            });
        }
        self.fiber.run(Some(ResumeSignal {
            kind: resumption.kind as u32,
            value: resumption.value,
            evidence: resumption.evidence,
            ..Default::default()
        }));
        Ok(self.fiber.into_outcome())
    }
}

/// Owns parked continuations keyed by raw token, as a completion table does.
#[derive(Default, Debug)]
pub struct ContinuationTable {
    parked: BTreeMap<u64, Parked>,
    /// Fibers that already received their cancellation resume.
    cancelled: BTreeSet<u64>,
}

/// Result of [`ContinuationTable::cancel_all`].
#[derive(Debug, Default)]
pub struct TableCancel {
    /// Fibers whose cancellation edge ran to exit, in fiber-id order.
    pub exited: Vec<Exit>,
    /// Fibers whose cancellation edge parked again. They remain owned by the
    /// table under these new tokens and are not cancelled a second time.
    pub reparked: Vec<RawContinuation>,
}

impl ContinuationTable {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn len(&self) -> usize {
        self.parked.len()
    }
    pub fn is_empty(&self) -> bool {
        self.parked.is_empty()
    }
    pub fn insert(&mut self, k: Parked) -> RawContinuation {
        let token = k.token();
        self.parked.insert(token.fiber_id, k);
        token
    }
    /// Tokens of every owned continuation, in fiber-id order.
    pub fn tokens(&self) -> Vec<RawContinuation> {
        self.parked.values().map(Parked::token).collect()
    }
    /// Whether this fiber already received a cancellation resume through
    /// [`Self::cancel_all`].
    pub fn cancel_delivered(&self, fiber_id: u64) -> bool {
        self.cancelled.contains(&fiber_id)
    }
    /// Deliver one `Cancelled` resume to every owned continuation that has
    /// not had one yet. Exits are returned; continuations that park again
    /// stay in the table at their new generation (old tokens become stale).
    /// Calling it again only reaches continuations inserted since.
    pub fn cancel_all(&mut self) -> TableCancel {
        let mut report = TableCancel::default();
        let ids: Vec<u64> = self
            .parked
            .keys()
            .copied()
            .filter(|id| !self.cancelled.contains(id))
            .collect();
        for id in ids {
            let k = self.parked.remove(&id).expect("id taken from the table");
            match k.cancel() {
                Outcome::Exited(e) => report.exited.push(e),
                Outcome::Parked(k) => {
                    self.cancelled.insert(id);
                    report.reparked.push(self.insert(k));
                }
            }
        }
        report
    }
    /// Give every owned continuation back to the caller (fiber-id order).
    pub fn into_parked(mut self) -> Vec<Parked> {
        std::mem::take(&mut self.parked).into_values().collect()
    }
    fn check(&self, token: RawContinuation) -> Result<(), ResumeError> {
        let k = self
            .parked
            .get(&token.fiber_id)
            .ok_or(ResumeError::UnknownToken)?;
        let current = k.token().generation;
        if current != token.generation {
            return Err(ResumeError::StaleToken {
                current,
                offered: token.generation,
            });
        }
        Ok(())
    }
    pub fn get_mut(&mut self, token: RawContinuation) -> Result<&mut Parked, ResumeError> {
        self.check(token)?;
        Ok(self.parked.get_mut(&token.fiber_id).unwrap())
    }
    /// Remove a continuation without resuming it.
    pub fn take(&mut self, token: RawContinuation) -> Result<Parked, ResumeError> {
        self.check(token)?;
        self.cancelled.remove(&token.fiber_id);
        Ok(self.parked.remove(&token.fiber_id).unwrap())
    }
    /// Resume the continuation named by `token`. Any rejection leaves the
    /// table unchanged.
    pub fn resume(
        &mut self,
        token: RawContinuation,
        resumption: Resumption,
    ) -> Result<Outcome, ResumeError> {
        self.check(token)?;
        let k = self.parked.remove(&token.fiber_id).unwrap();
        match k.resume(resumption) {
            Ok(Outcome::Parked(k)) if self.cancelled.contains(&token.fiber_id) => {
                // Still in its cancellation cleanup: keep the record so a
                // later cancel_all does not cancel the cleanup park.
                Ok(Outcome::Parked(k))
            }
            Ok(outcome) => {
                self.cancelled.remove(&token.fiber_id);
                Ok(outcome)
            }
            Err(rejected) => {
                self.parked.insert(token.fiber_id, rejected.continuation);
                Err(rejected.error)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exhausted_identities_are_never_reused() {
        let counter = AtomicU64::new(u64::MAX - 1);
        assert_eq!(allocate_fiber_id(&counter).unwrap(), u64::MAX - 1);
        assert!(allocate_fiber_id(&counter).is_err());
        assert!(allocate_fiber_id(&counter).is_err());
        assert_eq!(counter.load(Ordering::Relaxed), u64::MAX);
    }

    #[test]
    fn generations_cannot_wrap_to_an_old_token() {
        assert_eq!(next_generation(u64::MAX - 1), Some(u64::MAX));
        assert_eq!(next_generation(u64::MAX), None);
    }
}
