//! Lexical handler lowering. The two relocated targets have distinct
//! signatures. Resume transfers the operation result. Reap posts a
//! prebuilt job to the enclosing handler's single-consumer mailbox.
//! Pulse entries use a pre-admitted shard cell, including for the ticket
//! and argument packet. A standalone lexical handler ticks its own job
//! at clause return while the enclosing activation is still alive.
use super::*;
use crate::check::fission::admission::Admission;
use std::sync::{Arc, OnceLock};
use std::task::Poll;
use vesper_fiber_abi::escrow::{LandingPads, PulseWorkerShard, ReapToken};

const WORD: u32 = size_of::<u64>() as u32;
const WORD_TYPE: &str = "u64";
const BOOLEAN: &str = "bool";
const CELL: i32 = 0;
const STEP: i32 = WORD as i32;
const QUEUE_BYTES: u32 = WORD * 2;
const TICKET_COUNT: i32 = 0;
const RESUME_IP: i32 = std::mem::offset_of!(LandingPads, resume_ip) as i32;
const REAP_IP: i32 = std::mem::offset_of!(LandingPads, reap_ip) as i32;

#[derive(Clone, PartialEq, Eq)]
pub(super) struct WorkerPlan {
    pub(super) entry: String,
    layout: Arc<OnceLock<WorkerLayout>>,
}

#[derive(Default, Clone, Copy, PartialEq, Eq)]
struct WorkerLayout {
    bytes: usize,
    tickets: usize,
}

/// A single installation can resume arbitrarily many times. A reap
/// abandons its body, so at most one packet ever escapes the activation.
pub(super) struct WorkerCell {
    address: ir::Value,
    handler: Option<ir::Block>,
    layout: WorkerLayout,
}

impl WorkerCell {
    pub(super) fn new(address: ir::Value) -> Self {
        Self {
            address,
            handler: None,
            layout: WorkerLayout::default(),
        }
    }

    fn register(
        &mut self,
        control: &HandlerControl,
        bytes: u32,
        tickets: usize,
    ) -> Result<ir::Value, String> {
        if control.cycle_depth != 0
            || *self.handler.get_or_insert(control.dispatch) != control.dispatch
        {
            return Err(
                "Pulse needs a separate lease for each asynchronous handler installation".into(),
            );
        }
        self.layout.bytes = self.layout.bytes.max(bytes as usize);
        self.layout.tickets = self.layout.tickets.max(tickets);
        Ok(self.address)
    }

    pub(super) fn publish(self, plan: &WorkerPlan) -> Result<(), String> {
        if self.handler.is_some() {
            plan.layout
                .set(self.layout)
                .map_err(|_| "duplicate Pulse entry layout")?;
        }
        Ok(())
    }
}

#[derive(Clone, Copy)]
enum Input {
    Word,
    Bool,
    Record(usize),
}

struct Worker {
    plan: WorkerPlan,
    admission: Admission,
    arity: usize,
    inputs: Vec<Input>,
}

impl Worker {
    fn check(world: &World, entry: &str, fibers: u64, capacity: u64) -> Result<Self, String> {
        let admission = Admission::for_worker(world, entry, fibers, capacity)?;
        let f = &world.functions[entry];
        let arity = f.params.len() + 1;
        if arity > MAX_WORD_FUNCTION_ARGS
            || !f.generics.is_empty()
            || f.effects.tail.is_some()
            || !f
                .effects
                .instances
                .iter()
                .all(crate::check::fission::is_grade)
        {
            return Err("Pulse requires a closed word entry with space for its cell".into());
        }
        if f.result.name() != WORD_TYPE {
            return Err("a Pulse entry requires a u64 result".into());
        }
        let mut inputs = Vec::with_capacity(f.params.len());
        for p in &f.params {
            if matches!(p.pass, Pass::Inout | Pass::Out) {
                return Err("mutable Pulse inputs require an exclusive lease".into());
            }
            inputs.push(match p.ty.name() {
                WORD_TYPE => Input::Word,
                BOOLEAN => Input::Bool,
                _ => {
                    let layout = Layout::of(world, &p.ty)?;
                    let LayoutKind::Product(fields) = layout.kind else {
                        return Err("unsupported Pulse input".into());
                    };
                    if p.pass != Pass::In
                        || fields.is_empty()
                        || fields.iter().any(|field| field.ty.name() != WORD_TYPE)
                        || layout.size as usize != fields.len() * size_of::<u64>()
                    {
                        return Err("Pulse needs a flat in record of u64 fields".into());
                    }
                    Input::Record(fields.len())
                }
            });
        }
        // A recursive invocation would share the outer activation's slot.
        let mut work = vec![entry.to_owned()];
        let mut seen = BTreeSet::new();
        while let Some(name) = work.pop() {
            if !seen.insert(name.clone()) {
                continue;
            }
            if let Some(body) = &world.functions[&name].body {
                visit(body, &mut |e| {
                    if let ExprKind::Name(callee) = &e.kind
                        && world.functions.contains_key(callee)
                    {
                        work.push(callee.clone());
                    }
                });
                if work.iter().any(|s| s == entry) {
                    return Err("recursive Pulse entry requires another escrow lease".into());
                }
            }
        }
        let plan = WorkerPlan {
            entry: entry.into(),
            layout: Arc::default(),
        };
        Ok(Self {
            plan,
            admission,
            arity,
            inputs,
        })
    }

    fn layout(&self) -> Result<WorkerLayout, String> {
        self.plan
            .layout
            .get()
            .copied()
            .ok_or_else(|| "Pulse entry has no asynchronous suspension".into())
    }

    fn install<L>(&self, code: WordFunction, owner: L) -> Result<PulseEntry<L>, String> {
        let layout = self.layout()?;
        Ok(PulseEntry {
            shard: self
                .admission
                .allocate_frame(layout.bytes, layout.tickets)?,
            code,
            inputs: self.inputs.clone(),
            _owner: owner,
        })
    }
}

/// A relocatable Pulse entry. Its last host-ABI argument is the exclusive
/// cell address. No writable module-global state is shared between shards.
pub struct PulseObject {
    worker: Worker,
    bytes: Vec<u8>,
}

impl PulseObject {
    pub fn compile(
        world: &World,
        entry: &str,
        fibers: u64,
        capacity: u64,
        target: Option<&str>,
    ) -> Result<Self, String> {
        let worker = Worker::check(world, entry, fibers, capacity)?;
        let isa = object_isa_optimized(world, target, true)?;
        let mut module = elf::ObjectModule::for_emission(isa, elf::MODULE_NAME, false)?;
        compile_entry(
            &mut module,
            crate::check::IrInput::from_world(world),
            entry,
            true,
            None,
            None,
            CodegenOptions::default(),
            EntryEffects::Pulse(&worker.plan),
            DefinitionLinkage::Object,
            &BTreeMap::new(),
        )?;
        worker.layout()?;
        let bytes = module.emit().map_err(|e| e.to_string())?;
        Ok(Self { worker, bytes })
    }

    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// Bind a linked instance of this object to a fresh worker.
    ///
    /// # Safety
    ///
    /// `address` must be this object's entry symbol linked for the current
    /// host. `owner` must keep the image loaded until the worker is dropped.
    pub unsafe fn bind<L>(
        &self,
        address: std::ptr::NonNull<u8>,
        owner: L,
    ) -> Result<PulseEntry<L>, String> {
        let code = WordFunction {
            _module: None,
            code: address.as_ptr() as usize,
            arity: self.worker.arity,
        };
        self.worker.install(code, owner)
    }
}

/// One shard's compiled entry. The executable and the
/// private ring have the same owner. No queued code address outlives it.
pub struct PulseEntry<L = ()> {
    shard: PulseWorkerShard,
    code: WordFunction,
    inputs: Vec<Input>,
    _owner: L,
}

impl PulseEntry {
    /// Compile an entry and prove admission before accepting work.
    pub fn compile(world: &World, entry: &str, fibers: u64, capacity: u64) -> Result<Self, String> {
        let worker = Worker::check(world, entry, fibers, capacity)?;
        let code = WordFunction::compile_with(
            world,
            entry,
            true,
            Some(EntryEffects::Pulse(&worker.plan)),
        )?;
        worker.install(code, ())
    }
}

impl<L> PulseEntry<L> {
    /// Bind a standalone worker using the checked source's argument layouts.
    ///
    /// # Safety
    /// The address must be the standalone Pulse symbol emitted for this
    /// exact checked entry. The owner must keep it executable until drop.
    pub unsafe fn bind_checked_stage2(
        address: std::ptr::NonNull<u8>,
        owner: L,
        world: &World,
        entry: &str,
        fibers: u64,
        capacity: u64,
    ) -> Result<Self, String> {
        let worker = Worker::check(world, entry, fibers, capacity)?;
        Self::standalone(address, owner, worker.admission, worker.inputs)
    }

    /// Install the standalone compiler's `vesper_pulse_<entry>` symbol.
    /// Each inline ticket fits within the combined width of its loans.
    /// Admission charges only the loans. The mailbox, terminal
    /// count and ticket words are private metadata.
    ///
    /// # Safety
    ///
    /// The address must be the generated scalar-only host entry with exactly
    /// `arity` source arguments (bool positions in `boolean_params`) and
    /// one trailing cell pointer. The admitted peak must cover the entry's
    /// checked EscrowMem grade. The owner must keep the image loaded.
    pub unsafe fn bind_stage2(
        address: std::ptr::NonNull<u8>,
        owner: L,
        admission: Admission,
        arity: usize,
        boolean_params: Vec<usize>,
    ) -> Result<Self, String> {
        if arity >= MAX_WORD_FUNCTION_ARGS || boolean_params.iter().any(|&i| i >= arity) {
            return Err("invalid Pulse word signature".into());
        }
        let mut inputs = vec![Input::Word; arity];
        for i in boolean_params {
            inputs[i] = Input::Bool;
        }
        Self::standalone(address, owner, admission, inputs)
    }

    fn standalone(
        address: std::ptr::NonNull<u8>,
        owner: L,
        admission: Admission,
        inputs: Vec<Input>,
    ) -> Result<Self, String> {
        let arity = inputs.len();
        let payload = usize::try_from(admission.peak()).map_err(|_| "escrow payload overflow")?;
        let tickets = payload / size_of::<u64>();
        let bytes = payload
            .checked_mul(2)
            .and_then(|n| n.checked_add((QUEUE_BYTES + WORD) as usize))
            .ok_or("escrow frame size overflow")?;
        Ok(Self {
            shard: admission.allocate_frame(bytes, tickets)?,
            code: WordFunction {
                _module: None,
                code: address.as_ptr() as usize,
                arity: arity + 1,
            },
            inputs,
            _owner: owner,
        })
    }

    pub(super) fn arguments(&self, args: &[u64]) -> Result<[u64; MAX_WORD_FUNCTION_ARGS], String> {
        let mut words = [0; MAX_WORD_FUNCTION_ARGS];
        let mut rest = args;
        for (word, input) in words.iter_mut().zip(&self.inputs) {
            let width = match input {
                Input::Record(n) => *n,
                _ => 1,
            };
            let (arg, tail) = rest
                .split_at_checked(width)
                .ok_or("Pulse entry arity mismatch")?;
            *word = match input {
                Input::Bool if arg[0] > 1 => {
                    return Err("invalid bool argument to Pulse entry".into());
                }
                Input::Record(_) => arg.as_ptr() as u64,
                _ => arg[0],
            };
            rest = tail;
        }
        if !rest.is_empty() {
            return Err("Pulse entry arity mismatch".into());
        }
        Ok(words)
    }

    /// Pass flat records as consecutive words in declaration order. Only
    /// the generated call sees their address. Backpressure returns None
    /// without starting the activation. A detached exit returns a
    /// terminal-completion capability to the driver.
    pub fn run(&mut self, args: &[u64]) -> Result<Option<(u64, Option<ReapToken>)>, String> {
        let mut words = self.arguments(args)?;
        let mut value = 0;
        let Some((lease, token)) = self.shard.acquire_batch(run_generated, |bytes| {
            // SAFETY: this call has an exclusive lease on the entire cell.
            // All cuts share one handler and the frame fits every packet.
            // A non-null mailbox always carries a positive ticket count.
            unsafe {
                bytes[..QUEUE_BYTES as usize].fill(0);
                words[self.inputs.len()] = bytes.as_mut_ptr() as u64;
                value = self
                    .code
                    .call(&words[..self.code.arity])
                    .expect("checked arity");
                if bytes.as_ptr().cast::<u64>().read() == 0 {
                    0
                } else {
                    bytes
                        .as_ptr()
                        .add(QUEUE_BYTES as usize)
                        .cast::<u64>()
                        .read() as usize
                }
            }
        }) else {
            return Ok(None);
        };
        if token.operations() != 0 {
            self.shard.detach(lease);
            Ok(Some((value, Some(token))))
        } else {
            // A normal claim already consumed the submission's completion.
            assert!(self.shard.claim(lease).is_ok());
            Ok(Some((value, None)))
        }
    }

    pub fn pending(&self) -> usize {
        self.shard.pending()
    }

    pub fn poll_one(&mut self) -> Option<Poll<()>> {
        self.shard.poll_one()
    }
}

fn run_generated(frame: &mut [u8], _: u64) -> Poll<()> {
    // SAFETY: only PulseEntry queues this private function, and only after
    // the landing pad stored the module-owned step of signature (ptr)->().
    // The packet is inline and its address never changes while quarantined.
    unsafe {
        let base = frame.as_mut_ptr();
        let step = base
            .add(STEP as usize)
            .cast::<unsafe extern "C" fn(*mut u8)>()
            .read();
        step(base.add(QUEUE_BYTES as usize));
    }
    Poll::Ready(())
}

#[derive(Clone, Copy)]
pub(super) struct Landing {
    pair: cranelift_module::DataId,
    queue: ir::Value,
    local_queue: Option<ir::StackSlot>,
    packet: Option<ir::Value>,
    resume: ir::SigRef,
    reap: ir::SigRef,
    step: ir::SigRef,
}

impl Landing {
    pub(super) fn detaches(self) -> bool {
        self.packet.is_some()
    }
}

struct Call {
    id: FuncId,
    words: Vec<(ir::Type, i32, bool)>,
}

fn helper<M: Module>(
    m: &mut M,
    signature: ir::Signature,
    emit: impl FnOnce(&mut M, &mut FunctionBuilder<'_>, &[ir::Value]),
) -> Result<FuncId, String> {
    let id = m
        .declare_anonymous_function(&signature)
        .map_err(|e| e.to_string())?;
    let mut ctx = m.make_context();
    ctx.func.signature = signature;
    let mut frontend = FunctionBuilderContext::new();
    let mut b = FunctionBuilder::new(&mut ctx.func, &mut frontend);
    let start = b.create_block();
    b.append_block_params_for_function_params(start);
    b.switch_to_block(start);
    let args = b.block_params(start).to_vec();
    emit(m, &mut b, &args);
    b.seal_all_blocks();
    b.finalize();
    let linkage = if is_host_module::<M>() {
        DefinitionLinkage::Jit
    } else {
        DefinitionLinkage::Object
    };
    linkage.normalize_references(&mut ctx.func);
    machine::define(m, id, &mut ctx, Some(linkage))?;
    Ok(id)
}

impl<M: Module> Codegen<'_, '_, M> {
    pub(super) fn prepare_fission(
        &mut self,
        entry: ir::Block,
        control: &HandlerControl,
        pads: &[(Rc<GraphScope>, crate::ir::LandingPad)],
    ) -> Result<Landing, String> {
        if self.m.isa().pointer_type() != types::I64 {
            return Err("fission landing pads require 64-bit pointers".into());
        }
        let mut args = Vec::new();
        let mut calls = Vec::new();
        let pulse = self.abi.worker.is_some();
        let mut bytes = if pulse { WORD } else { 0 };
        // A generic or evidence-taking cleanup is specialized in its
        // lexical environment. It has no separately callable native ABI.
        let direct = pads
            .iter()
            .flat_map(|(_, p)| &p.steps)
            .filter(|s| !s.escrow.is_empty())
            .all(|s| {
                self.ids.contains_key(&s.function)
                    && self.world.functions[&s.function]
                        .params
                        .iter()
                        .all(|p| p.pass != Pass::Inout)
                    && s.arguments.iter().all(|p| {
                        p.path
                            .iter()
                            .all(|s| crate::check::fission::interval(s).is_none())
                    })
            });
        if pulse && !direct {
            return Err("Pulse needs a separately callable asynchronous reaper".into());
        }
        if direct {
            let previous = (
                self.vars.clone(),
                self.local_types.clone(),
                self.generic_vars.clone(),
            );
            for (scope, pad) in pads {
                self.vars.clone_from(&scope.0);
                self.local_types.clone_from(&scope.1);
                self.generic_vars.clone_from(&scope.2);
                for step in pad.steps.iter().filter(|s| !s.escrow.is_empty()) {
                    let ticket = crate::check::Place {
                        root: step.ticket.clone(),
                        path: vec![],
                    };
                    let mut words = Vec::new();
                    let params = &self.world.functions[&step.function].params;
                    for (place, param) in
                        std::iter::once(&ticket).chain(&step.arguments).zip(params)
                    {
                        let expr = ir_place_expr(place, Span::default());
                        let value = self.expr(&expr)?;
                        let ty = self.b.func.dfg.value_type(value);
                        let offset = i32::try_from(bytes).map_err(|_| "reaper packet too large")?;
                        let layout = Layout::of(self.world, &param.ty)?;
                        if pulse && !crate::check::fission::portable(&layout) {
                            return Err("Pulse reaper capture must be pointer-free".into());
                        }
                        let inline = pulse && layout.aggregate();
                        let width = if inline { layout.size } else { ty.bytes() }.max(WORD);
                        bytes = bytes.checked_add(width).ok_or("reaper packet too large")?;
                        words.push((ty, offset, inline));
                        args.push((value, offset, inline, layout.size));
                    }
                    calls.push(Call {
                        id: self.ids[&step.function],
                        words,
                    });
                }
            }
            (self.vars, self.local_types, self.generic_vars) = previous;
        }
        let word = AbiParam::new(types::I64);
        let result = AbiParam::new(self.b.func.dfg.value_type(self.b.block_params(entry)[0]));
        let mut resume_sig = self.m.make_signature();
        resume_sig.params.extend([word, result]);
        resume_sig.returns.push(result);
        let resume = self.b.import_signature(resume_sig.clone());
        let resume_id = helper(self.m, resume_sig, |_, b, args| {
            let empty = b.ins().iconst(types::I64, 0);
            b.ins().store(ir::MemFlags::new(), empty, args[0], CELL);
            b.ins().return_(&[args[1]]);
        })?;
        let mut step_sig = self.m.make_signature();
        step_sig.params.push(word);
        let step = self.b.import_signature(step_sig.clone());
        let mut local_queue = None;
        let queue = if pulse && !args.is_empty() {
            let frame = bytes
                .checked_add(QUEUE_BYTES)
                .ok_or("reaper packet too large")?;
            self.worker_cell
                .as_mut()
                .ok_or("Pulse suspension must belong to the worker entry")?
                .register(control, frame, calls.len())?
        } else {
            let (slot, ptr) = self.capture_slot(QUEUE_BYTES);
            local_queue = Some(slot);
            let zero = self.zero();
            self.b.ins().store(ir::MemFlags::new(), zero, ptr, CELL);
            ptr
        };
        let (packet, worker) = if args.is_empty() {
            (None, None)
        } else {
            let packet = if pulse {
                let packet = self.b.ins().iadd_imm(queue, i64::from(QUEUE_BYTES));
                let count = self.b.ins().iconst(types::I64, calls.len() as i64);
                self.b
                    .ins()
                    .store(ir::MemFlags::new(), count, packet, TICKET_COUNT);
                packet
            } else {
                self.alloc(bytes)
            };
            for (value, offset, inline, size) in args {
                if inline {
                    let dest = self.b.ins().iadd_imm(packet, i64::from(offset));
                    self.copy_bytes(value, dest, size);
                } else {
                    self.b
                        .ins()
                        .store(ir::MemFlags::new(), value, packet, offset);
                }
            }
            let worker = helper(self.m, step_sig, |m, b, params| {
                for call in calls {
                    let callee = m.declare_func_in_func(call.id, b.func);
                    let values = call
                        .words
                        .into_iter()
                        .map(|(ty, off, inline)| {
                            if inline {
                                b.ins().iadd_imm(params[0], i64::from(off))
                            } else {
                                b.ins().load(ty, ir::MemFlags::new(), params[0], off)
                            }
                        })
                        .collect::<Vec<_>>();
                    b.ins().call(callee, &values);
                }
                b.ins().return_(&[]);
            })?;
            (Some(packet), Some(worker))
        };
        let mut reap_sig = self.m.make_signature();
        reap_sig.params.extend([word, word]);
        let reap = self.b.import_signature(reap_sig.clone());
        let reap_id = helper(self.m, reap_sig, |m, b, args| {
            if let Some(worker) = worker {
                let f = m.declare_func_in_func(worker, b.func);
                let pointer = b.ins().func_addr(types::I64, f);
                b.ins().store(ir::MemFlags::new(), pointer, args[0], STEP);
                b.ins().store(ir::MemFlags::new(), args[1], args[0], CELL);
            }
            b.ins().return_(&[]);
        })?;
        let name = format!("vesper.fission.{}", resume_id.as_u32());
        let pair = define_fission_pair(self.m, &name, resume_id, reap_id)?;
        Ok(Landing {
            pair,
            queue,
            local_queue,
            packet,
            resume,
            reap,
            step,
        })
    }

    fn target_ip(&mut self, landing: Landing, offset: i32) -> ir::Value {
        let gv = self.m.declare_data_in_func(landing.pair, self.b.func);
        let address = self.b.ins().global_value(types::I64, gv);
        self.b
            .ins()
            .load(types::I64, ir::MemFlags::new(), address, offset)
    }

    pub(super) fn resume_fission(&mut self, landing: Landing, value: ir::Value) -> ir::Value {
        let ip = self.target_ip(landing, RESUME_IP);
        let call = self
            .b
            .ins()
            .call_indirect(landing.resume, ip, &[landing.queue, value]);
        self.b.inst_results(call)[0]
    }

    pub(super) fn detach_fission(&mut self, landing: Landing) {
        let ip = self.target_ip(landing, REAP_IP);
        let packet = landing.packet.unwrap_or_else(|| self.zero());
        self.b
            .ins()
            .call_indirect(landing.reap, ip, &[landing.queue, packet]);
    }

    pub(super) fn poll_fission(&mut self, landing: Landing) {
        let Some(slot) = landing.local_queue else {
            return;
        };
        if !landing.detaches() {
            return;
        }
        // A handler's shared return dispatcher also has edges from
        // other suspensions. The stack slot survives that join, but the
        // original address SSA value need not dominate the poll.
        let queue = self.control_stack_addr(slot, 0);
        let work = self.b.create_block();
        let done = self.b.create_block();
        let cell = self
            .b
            .ins()
            .load(types::I64, ir::MemFlags::new(), queue, CELL);
        self.b.ins().brif(cell, work, &[], done, &[]);
        self.b.switch_to_block(work);
        let ip = self
            .b
            .ins()
            .load(types::I64, ir::MemFlags::new(), queue, STEP);
        self.b.ins().call_indirect(landing.step, ip, &[cell]);
        self.b.ins().jump(done, &[]);
        self.b.switch_to_block(done);
    }
}
