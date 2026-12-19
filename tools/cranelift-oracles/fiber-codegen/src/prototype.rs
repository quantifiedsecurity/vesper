//! Hand-built CLIF for the park/resume prototype.
//!
//! This is not source lowering: the entries below are written directly
//! against the [`crate::clif`] helpers to exercise the ABI. The RFC describes
//! the adapter that would emit the same shapes from Place IR.
//!
//! Data-frame layout used by both entries (byte offsets):
//! * `0`: `counter: i64`, a mutable place updated before and after each park.
//! * `8`: `exit_note: i64`, written on the error/cancellation edges.
//! * `16..32`: `inbox: [u8; 16]`, filled by the resumer while parked (I/O).
//! * `32`, `40`: nested-evidence answers.
use crate::clif::{self, branch_on_kind, emit_exit, emit_park, emit_violation, load_evidence};
use cranelift_codegen::Context;
use cranelift_codegen::ir::{
    InstBuilder, MemFlags, StackSlotData, StackSlotKind, condcodes::IntCC, types,
};
use cranelift_codegen::isa::TargetIsa;
use cranelift_codegen::isa::unwind::{UnwindInfo, UnwindInfoKind};
use cranelift_codegen::settings::{self, Configurable};
use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext};
use cranelift_module::{FuncId, Linkage, Module};
use std::rc::Rc;
use vesper_fiber_abi::abi::exit;
use vesper_fiber_abi::evidence::EvidenceVector;

#[cfg(any(
    all(
        target_os = "linux",
        any(target_arch = "x86_64", target_arch = "aarch64")
    ),
    all(target_os = "macos", target_arch = "aarch64"),
    all(target_os = "windows", target_arch = "x86_64")
))]
mod host;
#[cfg(any(
    all(
        target_os = "linux",
        any(target_arch = "x86_64", target_arch = "aarch64")
    ),
    all(target_os = "macos", target_arch = "aarch64"),
    all(target_os = "windows", target_arch = "x86_64")
))]
pub use host::JitPrototype;

// The data-frame layout, evidence shapes and expected results are shared
// with the machine-code prototype of the root workspace.
pub use vesper_native_encoder_tests::prototype::*;

pub struct Ids {
    pub pulse_read: FuncId,
    pub nested: FuncId,
    pub stale_base: FuncId,
    pub cancel_repark: FuncId,
}

/// A function defined in a module, with what an unwinder needs.
pub struct DefinedFn {
    pub id: FuncId,
    pub name: &'static str,
    /// Machine-code size in bytes.
    pub size: u64,
    /// System V (DWARF CFI) unwind information, generated on every host.
    pub unwind: Option<UnwindInfo>,
}

fn record(
    defined: &mut Vec<DefinedFn>,
    isa: &dyn TargetIsa,
    name: &'static str,
    id: FuncId,
    ctx: &Context,
) -> Result<(), String> {
    let code = ctx
        .compiled_code()
        .ok_or_else(|| format!("{name}: no compiled code"))?;
    let unwind = code
        .create_unwind_info_of_kind(isa, UnwindInfoKind::SystemV)
        .map_err(|e| format!("{name}: {e:?}"))?;
    defined.push(DefinedFn {
        id,
        name,
        size: u64::from(code.code_info().total_size),
        unwind,
    });
    Ok(())
}

/// Define the prototype entries in `module`. Returns their ids and the CLIF
/// text (for inspection and review).
pub fn define<M: Module>(module: &mut M, linkage: Linkage) -> Result<(Ids, String), String> {
    define_recording(module, linkage, &mut vec![])
}

fn define_recording<M: Module>(
    module: &mut M,
    linkage: Linkage,
    defined: &mut Vec<DefinedFn>,
) -> Result<(Ids, String), String> {
    let park = clif::declare_park(module).map_err(|e| e.to_string())?;
    let call_conv = module.isa().default_call_conv();
    let ptr = module.isa().pointer_type();
    let sig = clif::entry_signature(call_conv, ptr);
    let pulse_read = module
        .declare_function(PULSE_READ_SYMBOL, linkage, &sig)
        .map_err(|e| e.to_string())?;
    let nested = module
        .declare_function(NESTED_SYMBOL, linkage, &sig)
        .map_err(|e| e.to_string())?;
    let stale_base = module
        .declare_function(STALE_BASE_SYMBOL, linkage, &sig)
        .map_err(|e| e.to_string())?;
    let cancel_repark = module
        .declare_function(CANCEL_REPARK_SYMBOL, linkage, &sig)
        .map_err(|e| e.to_string())?;
    let mut text = String::new();
    let mut fctx = FunctionBuilderContext::new();

    // ---- pulse_read ---------------------------------------------------
    let mut ctx = Context::new();
    ctx.func.signature = sig.clone();
    {
        let mut b = FunctionBuilder::new(&mut ctx.func, &mut fctx);
        let park_ref = module.declare_func_in_func(park, b.func);
        let handler_sig = b.import_signature(clif::handler_signature(call_conv, ptr));
        let entry = b.create_block();
        b.append_block_params_for_function_params(entry);
        b.switch_to_block(entry);
        let fiber = b.block_params(entry)[0];
        let arg = b.block_params(entry)[1];
        let mem = MemFlags::trusted();
        let violation = b.create_block();
        let failed = b.create_block();
        b.append_block_param(failed, types::I64); // error code
        b.append_block_param(failed, ptr); // current data base
        let cancelled = b.create_block();
        b.append_block_param(cancelled, ptr);

        // Live scalar in an SSA value across both parks.
        let three = b.ins().imul_imm(arg, 3);
        let scalar = b.ins().iadd_imm(three, 1);
        // Live aggregate in a stack slot on the pinned fiber stack.
        let agg = b.create_sized_stack_slot(StackSlotData::new(StackSlotKind::ExplicitSlot, 24, 3));
        let a = b.ins().iadd_imm(arg, 100);
        b.ins().stack_store(a, agg, 0);
        let bfield = b.ins().iconst(types::I32, 0x5a5a);
        b.ins().stack_store(bfield, agg, 8);
        let cfield = b.ins().iconst(types::I32, -7);
        b.ins().stack_store(cfield, agg, 12);
        let dfield = b.ins().f64const(2.5);
        b.ins().stack_store(dfield, agg, 16);
        // Stack-resident mutable place passed to the inline handler.
        let local =
            b.create_sized_stack_slot(StackSlotData::new(StackSlotKind::ExplicitSlot, 8, 3));
        let five = b.ins().iconst(types::I64, 5);
        b.ins().stack_store(five, local, 0);
        let local_addr = b.ins().stack_addr(ptr, local, 0);

        // counter += 1 through the entry base.
        let base0 = clif::entry_data_base(&mut b, ptr, fiber);
        let c0 = b.ins().load(types::I64, mem, base0, COUNTER as i32);
        let c1 = b.ins().iadd_imm(c0, 1);
        b.ins().store(mem, c1, base0, COUNTER as i32);

        // Tail-resumptive Clock::now via direct evidence call (no switch).
        let clock = load_evidence(&mut b, ptr, fiber, 0);
        let op_now = b.ins().iconst(types::I32, i64::from(OP_NOW));
        let now_call = b.ins().call_indirect(
            handler_sig,
            clock.handler_fn,
            &[clock.state_ptr, op_now, local_addr],
        );
        let now = b.inst_results(now_call)[0];

        // Async::yield_now parks.
        let async_ev = load_evidence(&mut b, ptr, fiber, 1);
        let zero = b.ins().iconst(types::I64, 0);
        let r1 = emit_park(
            &mut b,
            ptr,
            park_ref,
            fiber,
            async_ev.identity,
            OP_YIELD,
            zero,
            zero,
            violation,
        );
        let after_yield = b.create_block();
        let yield_error = b.create_block();
        let yield_cancel = b.create_block();
        branch_on_kind(
            &mut b,
            r1.kind,
            after_yield,
            yield_error,
            yield_cancel,
            violation,
        );
        b.switch_to_block(yield_error);
        b.ins()
            .jump(failed, &[r1.value.into(), r1.data_base.into()]);
        b.switch_to_block(yield_cancel);
        b.ins().jump(cancelled, &[r1.data_base.into()]);

        b.switch_to_block(after_yield);
        let base1 = r1.data_base;
        let c = b.ins().load(types::I64, mem, base1, COUNTER as i32);
        let c = b.ins().iadd_imm(c, 10);
        b.ins().store(mem, c, base1, COUNTER as i32);

        // Net::read_some parks with (len, inbox offset).
        let net = load_evidence(&mut b, ptr, fiber, 2);
        let len = b.ins().iconst(types::I64, READ_LEN as i64);
        let dest = b.ins().iconst(types::I64, INBOX as i64);
        let r2 = emit_park(
            &mut b,
            ptr,
            park_ref,
            fiber,
            net.identity,
            OP_READ,
            len,
            dest,
            violation,
        );
        let after_read = b.create_block();
        let read_error = b.create_block();
        let read_cancel = b.create_block();
        branch_on_kind(
            &mut b,
            r2.kind,
            after_read,
            read_error,
            read_cancel,
            violation,
        );
        b.switch_to_block(read_error);
        b.ins()
            .jump(failed, &[r2.value.into(), r2.data_base.into()]);
        b.switch_to_block(read_cancel);
        b.ins().jump(cancelled, &[r2.data_base.into()]);

        // Sum the delivered bytes: for i in 0..min(n, 16).
        b.switch_to_block(after_read);
        let base2 = r2.data_base;
        let cap = b.ins().iconst(types::I64, INBOX_LEN as i64);
        let n = b.ins().umin(r2.value, cap);
        let head = b.create_block();
        b.append_block_param(head, types::I64);
        b.append_block_param(head, types::I64);
        let body = b.create_block();
        let done = b.create_block();
        b.append_block_param(done, types::I64);
        let zero = b.ins().iconst(types::I64, 0);
        b.ins().jump(head, &[zero.into(), zero.into()]);
        b.switch_to_block(head);
        let i = b.block_params(head)[0];
        let acc = b.block_params(head)[1];
        let more = b.ins().icmp(IntCC::UnsignedLessThan, i, n);
        b.ins().brif(more, body, &[], done, &[acc.into()]);
        b.switch_to_block(body);
        let at = b.ins().iadd(base2, i);
        let byte = b.ins().uload8(types::I64, mem, at, INBOX as i32);
        let acc2 = b.ins().iadd(acc, byte);
        let i2 = b.ins().iadd_imm(i, 1);
        b.ins().jump(head, &[i2.into(), acc2.into()]);
        b.switch_to_block(done);
        let bytes = b.block_params(done)[0];

        let c = b.ins().load(types::I64, mem, base2, COUNTER as i32);
        let c = b.ins().iadd_imm(c, 100);
        b.ins().store(mem, c, base2, COUNTER as i32);

        // Read the aggregate back from the fiber stack.
        let a = b.ins().stack_load(types::I64, agg, 0);
        let bf = b.ins().stack_load(types::I32, agg, 8);
        let bf = b.ins().sextend(types::I64, bf);
        let cf = b.ins().stack_load(types::I32, agg, 12);
        let cf = b.ins().sextend(types::I64, cf);
        let df = b.ins().stack_load(types::F64, agg, 16);
        let two = b.ins().f64const(2.0);
        let df = b.ins().fmul(df, two);
        let df = b.ins().fcvt_to_sint(types::I64, df);
        let sum = b.ins().iadd(a, bf);
        let sum = b.ins().iadd(sum, cf);
        let aggregate = b.ins().iadd(sum, df);
        let place = b.ins().stack_load(types::I64, local, 0);
        let place = b.ins().imul_imm(place, 1000);

        let r = b.ins().iadd(scalar, aggregate);
        let r = b.ins().iadd(r, bytes);
        let r = b.ins().iadd(r, now);
        let r = b.ins().iadd(r, place);
        emit_exit(&mut b, fiber, exit::COMPLETE, r);

        // Error edge: record the code in the data frame, exit FAILED.
        b.switch_to_block(failed);
        let code = b.block_params(failed)[0];
        let base = b.block_params(failed)[1];
        b.ins().store(mem, code, base, EXIT_NOTE as i32);
        emit_exit(&mut b, fiber, exit::FAILED, code);

        // Cancellation edge: run cleanup (mark the place), exit CANCELLED
        // with the counter as observed by the cleanup.
        b.switch_to_block(cancelled);
        let base = b.block_params(cancelled)[0];
        let note = b.ins().iconst(types::I64, CANCEL_NOTE as i64);
        b.ins().store(mem, note, base, EXIT_NOTE as i32);
        let c = b.ins().load(types::I64, mem, base, COUNTER as i32);
        emit_exit(&mut b, fiber, exit::CANCELLED, c);

        emit_violation(&mut b, violation);
        b.seal_all_blocks();
        b.finalize();
    }
    text.push_str(&ctx.func.display().to_string());
    module
        .define_function(pulse_read, &mut ctx)
        .map_err(|e| format!("{e:?}"))?;
    record(defined, module.isa(), PULSE_READ_SYMBOL, pulse_read, &ctx)?;
    module.clear_context(&mut ctx);

    // ---- nested ---------------------------------------------------------
    ctx.func.signature = sig;
    {
        let mut b = FunctionBuilder::new(&mut ctx.func, &mut fctx);
        let park_ref = module.declare_func_in_func(park, b.func);
        let entry = b.create_block();
        b.append_block_params_for_function_params(entry);
        b.switch_to_block(entry);
        let fiber = b.block_params(entry)[0];
        let arg = b.block_params(entry)[1];
        let mem = MemFlags::trusted();
        let violation = b.create_block();
        let stop = b.create_block();

        // Innermost Ask (depth 1) first, then the outer one (depth 0), as a
        // forwarded/named operation would address it.
        let inner = load_evidence(&mut b, ptr, fiber, 1);
        let r1 = emit_park(
            &mut b,
            ptr,
            park_ref,
            fiber,
            inner.identity,
            OP_ASK,
            arg,
            arg,
            violation,
        );
        let got_inner = b.create_block();
        branch_on_kind(&mut b, r1.kind, got_inner, stop, stop, violation);
        b.switch_to_block(got_inner);
        b.ins()
            .store(mem, r1.value, r1.data_base, NESTED_INNER as i32);
        let outer = load_evidence(&mut b, ptr, fiber, 0);
        let r2 = emit_park(
            &mut b,
            ptr,
            park_ref,
            fiber,
            outer.identity,
            OP_ASK,
            arg,
            arg,
            violation,
        );
        let got_outer = b.create_block();
        branch_on_kind(&mut b, r2.kind, got_outer, stop, stop, violation);
        b.switch_to_block(got_outer);
        b.ins()
            .store(mem, r2.value, r2.data_base, NESTED_OUTER as i32);
        let hi = b.ins().imul_imm(r1.value, 1000);
        let r = b.ins().iadd(hi, r2.value);
        // The identities themselves are observable: XOR them into the result
        // word's high half would hide bugs, so return them via the frame.
        emit_exit(&mut b, fiber, exit::COMPLETE, r);

        b.switch_to_block(stop);
        let zero = b.ins().iconst(types::I64, 0);
        emit_exit(&mut b, fiber, exit::FAILED, zero);
        emit_violation(&mut b, violation);
        b.seal_all_blocks();
        b.finalize();
    }
    text.push_str(&ctx.func.display().to_string());
    module
        .define_function(nested, &mut ctx)
        .map_err(|e| format!("{e:?}"))?;
    record(defined, module.isa(), NESTED_SYMBOL, nested, &ctx)?;
    module.clear_context(&mut ctx);

    // ---- stale_base (negative fixture) ----------------------------------
    // Violates the base-relative data invariant on purpose: it loads the
    // counter through the entry base after a park. Used to show that data
    // relocation is observable and that the invariant is load-bearing.
    ctx.func.signature = clif::entry_signature(call_conv, ptr);
    {
        let mut b = FunctionBuilder::new(&mut ctx.func, &mut fctx);
        let park_ref = module.declare_func_in_func(park, b.func);
        let entry = b.create_block();
        b.append_block_params_for_function_params(entry);
        b.switch_to_block(entry);
        let fiber = b.block_params(entry)[0];
        let mem = MemFlags::trusted();
        let violation = b.create_block();
        let base0 = clif::entry_data_base(&mut b, ptr, fiber);
        let ev = load_evidence(&mut b, ptr, fiber, 1);
        let zero = b.ins().iconst(types::I64, 0);
        let r = emit_park(
            &mut b,
            ptr,
            park_ref,
            fiber,
            ev.identity,
            OP_YIELD,
            zero,
            zero,
            violation,
        );
        let _ = r;
        let stale = b.ins().load(types::I64, mem, base0, COUNTER as i32);
        emit_exit(&mut b, fiber, exit::COMPLETE, stale);
        emit_violation(&mut b, violation);
        b.seal_all_blocks();
        b.finalize();
    }
    text.push_str(&ctx.func.display().to_string());
    module
        .define_function(stale_base, &mut ctx)
        .map_err(|e| format!("{e:?}"))?;
    record(defined, module.isa(), STALE_BASE_SYMBOL, stale_base, &ctx)?;
    module.clear_context(&mut ctx);

    // ---- cancel_repark (lifecycle fixture) --------------------------------
    // counter += 1; park Async::yield_now.
    //   Value:     counter += 10, exit COMPLETE(counter).
    //   Error:     exit FAILED(code).
    //   Cancelled: exit_note = CANCEL_NOTE, then park Async::yield_now again
    //              (cleanup awaits something before discharging obligations).
    //     Value:     counter += CLEANUP_DONE, exit CANCELLED(counter).
    //     Error:     exit FAILED(code).
    //     Cancelled: exit_note = CANCEL_TWICE_NOTE, exit CANCELLED(counter).
    ctx.func.signature = clif::entry_signature(call_conv, ptr);
    {
        let mut b = FunctionBuilder::new(&mut ctx.func, &mut fctx);
        let park_ref = module.declare_func_in_func(park, b.func);
        let entry = b.create_block();
        b.append_block_params_for_function_params(entry);
        b.switch_to_block(entry);
        let fiber = b.block_params(entry)[0];
        let mem = MemFlags::trusted();
        let violation = b.create_block();
        let failed = b.create_block();
        b.append_block_param(failed, types::I64);
        b.append_block_param(failed, ptr);
        let cleanup = b.create_block();
        b.append_block_param(cleanup, ptr);

        let base0 = clif::entry_data_base(&mut b, ptr, fiber);
        let c = b.ins().load(types::I64, mem, base0, COUNTER as i32);
        let c = b.ins().iadd_imm(c, 1);
        b.ins().store(mem, c, base0, COUNTER as i32);
        let ev = load_evidence(&mut b, ptr, fiber, 1);
        let zero = b.ins().iconst(types::I64, 0);
        let r1 = emit_park(
            &mut b,
            ptr,
            park_ref,
            fiber,
            ev.identity,
            OP_YIELD,
            zero,
            zero,
            violation,
        );
        let resumed = b.create_block();
        let error1 = b.create_block();
        let cancel1 = b.create_block();
        branch_on_kind(&mut b, r1.kind, resumed, error1, cancel1, violation);
        b.switch_to_block(error1);
        b.ins()
            .jump(failed, &[r1.value.into(), r1.data_base.into()]);
        b.switch_to_block(cancel1);
        b.ins().jump(cleanup, &[r1.data_base.into()]);

        b.switch_to_block(resumed);
        let c = b.ins().load(types::I64, mem, r1.data_base, COUNTER as i32);
        let c = b.ins().iadd_imm(c, 10);
        b.ins().store(mem, c, r1.data_base, COUNTER as i32);
        emit_exit(&mut b, fiber, exit::COMPLETE, c);

        b.switch_to_block(cleanup);
        let base = b.block_params(cleanup)[0];
        let note = b.ins().iconst(types::I64, CANCEL_NOTE as i64);
        b.ins().store(mem, note, base, EXIT_NOTE as i32);
        let ev = load_evidence(&mut b, ptr, fiber, 1);
        let zero = b.ins().iconst(types::I64, 0);
        let r2 = emit_park(
            &mut b,
            ptr,
            park_ref,
            fiber,
            ev.identity,
            OP_YIELD,
            zero,
            zero,
            violation,
        );
        let cleaned = b.create_block();
        let error2 = b.create_block();
        let cancel2 = b.create_block();
        branch_on_kind(&mut b, r2.kind, cleaned, error2, cancel2, violation);
        b.switch_to_block(error2);
        b.ins()
            .jump(failed, &[r2.value.into(), r2.data_base.into()]);

        b.switch_to_block(cleaned);
        let c = b.ins().load(types::I64, mem, r2.data_base, COUNTER as i32);
        let c = b.ins().iadd_imm(c, CLEANUP_DONE as i64);
        b.ins().store(mem, c, r2.data_base, COUNTER as i32);
        emit_exit(&mut b, fiber, exit::CANCELLED, c);

        b.switch_to_block(cancel2);
        let note = b.ins().iconst(types::I64, CANCEL_TWICE_NOTE as i64);
        b.ins().store(mem, note, r2.data_base, EXIT_NOTE as i32);
        let c = b.ins().load(types::I64, mem, r2.data_base, COUNTER as i32);
        emit_exit(&mut b, fiber, exit::CANCELLED, c);

        b.switch_to_block(failed);
        let code = b.block_params(failed)[0];
        let base = b.block_params(failed)[1];
        b.ins().store(mem, code, base, EXIT_NOTE as i32);
        emit_exit(&mut b, fiber, exit::FAILED, code);

        emit_violation(&mut b, violation);
        b.seal_all_blocks();
        b.finalize();
    }
    text.push_str(&ctx.func.display().to_string());
    module
        .define_function(cancel_repark, &mut ctx)
        .map_err(|e| format!("{e:?}"))?;
    record(
        defined,
        module.isa(),
        CANCEL_REPARK_SYMBOL,
        cancel_repark,
        &ctx,
    )?;
    module.clear_context(&mut ctx);
    Ok((
        Ids {
            pulse_read,
            nested,
            stale_base,
            cancel_repark,
        },
        text,
    ))
}

/// Define the deep-call fixture (see [`DEEP_ENTRY_SYMBOL`]). Each frame
/// stores `get_stack_pointer` and `get_frame_pointer` (which needs
/// `preserve_frame_pointers`) at its call site, keeps one value live across
/// its call and adds it to the result, so an unwinder's recovered stack and
/// frame pointers can be checked against what the code itself saw.
fn define_deep<M: Module>(
    module: &mut M,
    linkage: Linkage,
    defined: &mut Vec<DefinedFn>,
) -> Result<(FuncId, String), String> {
    let park = clif::declare_park(module).map_err(|e| e.to_string())?;
    let call_conv = module.isa().default_call_conv();
    let ptr = module.isa().pointer_type();
    let sig = clif::entry_signature(call_conv, ptr);
    let mut declare = |name| {
        module
            .declare_function(name, linkage, &sig)
            .map_err(|e| e.to_string())
    };
    let entry_id = declare(DEEP_ENTRY_SYMBOL)?;
    let mid_id = declare(DEEP_MID_SYMBOL)?;
    let leaf_id = declare(DEEP_LEAF_SYMBOL)?;
    let mut text = String::new();
    let mut fctx = FunctionBuilderContext::new();
    let mut ctx = Context::new();
    let mem = MemFlags::trusted();
    let record_pointers = |b: &mut FunctionBuilder, fiber, word: usize| {
        let base = clif::entry_data_base(b, ptr, fiber);
        let sp = b.ins().get_stack_pointer(ptr);
        b.ins().store(mem, sp, base, (word * 8) as i32);
        let fp = b.ins().get_frame_pointer(ptr);
        b.ins().store(mem, fp, base, (word * 8 + 8) as i32);
    };

    // leaf(ctx, arg): park yield; Value(v) -> v + arg, otherwise -1.
    ctx.func.signature = sig.clone();
    {
        let mut b = FunctionBuilder::new(&mut ctx.func, &mut fctx);
        let park_ref = module.declare_func_in_func(park, b.func);
        let entry = b.create_block();
        b.append_block_params_for_function_params(entry);
        b.switch_to_block(entry);
        let fiber = b.block_params(entry)[0];
        let arg = b.block_params(entry)[1];
        let violation = b.create_block();
        record_pointers(&mut b, fiber, DEEP_LEAF_WORDS);
        let ev = load_evidence(&mut b, ptr, fiber, 1);
        let r = emit_park(
            &mut b,
            ptr,
            park_ref,
            fiber,
            ev.identity,
            OP_YIELD,
            arg,
            arg,
            violation,
        );
        let is_value = b.ins().icmp_imm(
            IntCC::Equal,
            r.kind,
            vesper_fiber_abi::abi::ResumeKind::Value as i64,
        );
        let sum = b.ins().iadd(r.value, arg);
        let failed = b.ins().iconst(types::I64, -1);
        let out = b.ins().select(is_value, sum, failed);
        b.ins().return_(&[out]);
        b.switch_to_block(violation);
        let failed = b.ins().iconst(types::I64, -1);
        b.ins().return_(&[failed]);
        b.seal_all_blocks();
        b.finalize();
    }
    text.push_str(&ctx.func.display().to_string());
    module
        .define_function(leaf_id, &mut ctx)
        .map_err(|e| format!("{e:?}"))?;
    record(defined, module.isa(), DEEP_LEAF_SYMBOL, leaf_id, &ctx)?;
    module.clear_context(&mut ctx);

    // mid(ctx, arg): live = data[DEEP_MID_SECRET]; v = leaf(ctx, arg + 1);
    // v == -1 ? -1 : v + live.
    ctx.func.signature = sig.clone();
    {
        let mut b = FunctionBuilder::new(&mut ctx.func, &mut fctx);
        let leaf_ref = module.declare_func_in_func(leaf_id, b.func);
        let entry = b.create_block();
        b.append_block_params_for_function_params(entry);
        b.switch_to_block(entry);
        let fiber = b.block_params(entry)[0];
        let arg = b.block_params(entry)[1];
        let base = clif::entry_data_base(&mut b, ptr, fiber);
        let live = b
            .ins()
            .load(types::I64, mem, base, (DEEP_MID_SECRET * 8) as i32);
        record_pointers(&mut b, fiber, DEEP_MID_WORDS);
        let next = b.ins().iadd_imm(arg, 1);
        let call = b.ins().call(leaf_ref, &[fiber, next]);
        let v = b.inst_results(call)[0];
        let failed = b.ins().icmp_imm(IntCC::Equal, v, -1);
        let sum = b.ins().iadd(v, live);
        let out = b.ins().select(failed, v, sum);
        b.ins().return_(&[out]);
        b.seal_all_blocks();
        b.finalize();
    }
    text.push_str(&ctx.func.display().to_string());
    module
        .define_function(mid_id, &mut ctx)
        .map_err(|e| format!("{e:?}"))?;
    record(defined, module.isa(), DEEP_MID_SYMBOL, mid_id, &ctx)?;
    module.clear_context(&mut ctx);

    // entry(ctx, arg): live = data[DEEP_ENTRY_SECRET]; v = mid(ctx, arg + 1);
    // v == -1 ? FAILED(0) : COMPLETE(v + live).
    ctx.func.signature = sig.clone();
    {
        let mut b = FunctionBuilder::new(&mut ctx.func, &mut fctx);
        let mid_ref = module.declare_func_in_func(mid_id, b.func);
        let entry = b.create_block();
        b.append_block_params_for_function_params(entry);
        b.switch_to_block(entry);
        let fiber = b.block_params(entry)[0];
        let arg = b.block_params(entry)[1];
        let base = clif::entry_data_base(&mut b, ptr, fiber);
        let live = b
            .ins()
            .load(types::I64, mem, base, (DEEP_ENTRY_SECRET * 8) as i32);
        record_pointers(&mut b, fiber, DEEP_ENTRY_WORDS);
        let next = b.ins().iadd_imm(arg, 1);
        let call = b.ins().call(mid_ref, &[fiber, next]);
        let v = b.inst_results(call)[0];
        let failed = b.ins().icmp_imm(IntCC::Equal, v, -1);
        let ok = b.create_block();
        let bad = b.create_block();
        b.ins().brif(failed, bad, &[], ok, &[]);
        b.switch_to_block(ok);
        let sum = b.ins().iadd(v, live);
        emit_exit(&mut b, fiber, exit::COMPLETE, sum);
        b.switch_to_block(bad);
        let zero = b.ins().iconst(types::I64, 0);
        emit_exit(&mut b, fiber, exit::FAILED, zero);
        b.seal_all_blocks();
        b.finalize();
    }
    text.push_str(&ctx.func.display().to_string());
    module
        .define_function(entry_id, &mut ctx)
        .map_err(|e| format!("{e:?}"))?;
    record(defined, module.isa(), DEEP_ENTRY_SYMBOL, entry_id, &ctx)?;
    module.clear_context(&mut ctx);
    Ok((entry_id, text))
}

/// Cranelift optimization level for the prototype.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OptLevel {
    None,
    Speed,
}

impl OptLevel {
    fn name(self) -> &'static str {
        match self {
            OptLevel::None => "none",
            OptLevel::Speed => "speed",
        }
    }
}

fn flags(pic: bool, opt: OptLevel) -> Result<settings::Flags, String> {
    flags_with(pic, opt, false)
}

fn flags_with(pic: bool, opt: OptLevel, frame_pointers: bool) -> Result<settings::Flags, String> {
    let mut f = settings::builder();
    if frame_pointers {
        f.set("preserve_frame_pointers", "true")
            .map_err(|e| e.to_string())?;
    }
    f.set("is_pic", if pic { "true" } else { "false" })
        .map_err(|e| e.to_string())?;
    f.set("use_colocated_libcalls", "false")
        .map_err(|e| e.to_string())?;
    f.set("opt_level", opt.name()).map_err(|e| e.to_string())?;
    f.set("enable_verifier", "true")
        .map_err(|e| e.to_string())?;
    Ok(settings::Flags::new(f))
}

/// Emit a relocatable object containing the prototype entries for `triple`
/// (`x86_64-unknown-linux-gnu` or `aarch64-unknown-linux-gnu` as ELF,
/// `aarch64-apple-darwin` as Mach-O with the Apple arm64 calling convention).
/// The object imports `vesper_fiber_park`; the CLIF text is returned for
/// review. Object generation is not execution evidence for that target.
pub fn emit_object(triple: &str, opt: OptLevel) -> Result<(Vec<u8>, String), String> {
    let triple: target_lexicon::Triple = triple.parse().map_err(|e| format!("{e}"))?;
    if !matches!(
        triple.architecture,
        target_lexicon::Architecture::X86_64 | target_lexicon::Architecture::Aarch64(_)
    ) {
        return Err("ABI v2 targets x86_64 and AArch64 only".into());
    }
    let isa = cranelift_codegen::isa::lookup(triple)
        .map_err(|e| e.to_string())?
        .finish(flags(true, opt)?)
        .map_err(|e| e.to_string())?;
    let builder = cranelift_object::ObjectBuilder::new(
        isa,
        "vesper_native_pulse",
        cranelift_module::default_libcall_names(),
    )
    .map_err(|e| e.to_string())?;
    let mut module = cranelift_object::ObjectModule::new(builder);
    let (_, text) = define(&mut module, Linkage::Export)?;
    let bytes = module.finish().emit().map_err(|e| e.to_string())?;
    Ok((bytes, text))
}
