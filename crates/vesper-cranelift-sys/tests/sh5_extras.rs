//! The shim calls SH4's lanes lacked (SH5 lane 2, #1325). Each call is
//! made through the C ABI and checked against the same Rust builder calls:
//! the objects must be byte-identical, and read-back must equal what
//! Cranelift reports to a Rust host.
mod support;

use support::*;
use vesper_cranelift_sys::cranelift_codegen::binemit::Reloc;
use vesper_cranelift_sys::cranelift_codegen::ir::{
    self, AbiParam, InstBuilder, Signature, StackSlotData, StackSlotKind, TrapCode, types,
};
use vesper_cranelift_sys::cranelift_codegen::settings::{self, Configurable};
use vesper_cranelift_sys::cranelift_codegen::{Context, FinalizedRelocTarget, control};
use vesper_cranelift_sys::cranelift_frontend::{FunctionBuilder, FunctionBuilderContext};
use vesper_cranelift_sys::cranelift_module::{
    DataDescription, Linkage, Module, ModuleReloc, default_libcall_names,
};
use vesper_cranelift_sys::cranelift_object::{ObjectBuilder, ObjectModule};
use vesper_cranelift_sys::*;

/// The handle counters are process-wide: every test that makes handles
/// runs alone, so the tests that count handles see only their own.
fn serial() -> std::sync::MutexGuard<'static, ()> {
    SERIAL.lock().unwrap_or_else(|e| e.into_inner())
}

/// Fixed targets, so every CI host checks the same bytes.
const TRIPLES: [&str; 2] = ["x86_64-unknown-linux-gnu", "aarch64-unknown-linux-gnu"];
const FLAGS: &str = "is_pic=true";
const TRAP_DEFINITION_READBACK: &str = "vesper_definition_readback=traps";
const SKIP_DEFINITION_READBACK: &str = "vesper_definition_readback=false";
const MSVC_TARGET: &str = "x86_64-pc-windows-msvc";
const NAME: &str = "sh5";

fn rust_module(triple: &str) -> ObjectModule {
    let mut flags = settings::builder();
    flags.set("is_pic", "true").unwrap();
    let isa = vesper_cranelift_sys::cranelift_codegen::isa::lookup_by_name(triple)
        .unwrap()
        .finish(settings::Flags::new(flags))
        .unwrap();
    ObjectModule::new(ObjectBuilder::new(isa, NAME, default_libcall_names()).unwrap())
}

/// A shim object module for `triple`.
fn shim_module(triple: &str) -> *mut vesper_cranelift_sys::Module {
    shim_module_with_flags(triple, FLAGS)
}

fn shim_module_with_flags(triple: &str, flags: &str) -> *mut vesper_cranelift_sys::Module {
    // SAFETY: valid (ptr, len) pairs.
    let m = unsafe {
        vcl_module_new(
            triple.as_ptr(),
            triple.len(),
            flags.as_ptr(),
            flags.len(),
            NAME.as_ptr(),
            NAME.len(),
        )
    };
    assert!(!m.is_null(), "{}", new_error());
    m
}
fn new_error() -> String {
    let mut out = vec![0u8; 4096];
    // SAFETY: a writable buffer.
    let n = unsafe { vcl_new_error(out.as_mut_ptr(), out.len()) } as usize;
    out.truncate(n.min(4096));
    String::from_utf8_lossy(&out).into_owned()
}
fn module_error(m: *const vesper_cranelift_sys::Module) -> String {
    let mut out = vec![0u8; 1 << 16];
    // SAFETY: a live handle and a writable buffer.
    let n = unsafe { vcl_module_error(m, out.as_mut_ptr(), out.len()) } as usize;
    out.truncate(n.min(1 << 16));
    String::from_utf8_lossy(&out).into_owned()
}
/// Finish `m` and return its object bytes.
fn finish(m: *mut vesper_cranelift_sys::Module) -> Vec<u8> {
    // SAFETY: a live owned module, consumed once; the object likewise.
    unsafe {
        let o = vcl_module_finish(m);
        assert!(!o.is_null(), "{}", new_error());
        let mut bytes = vec![0u8; vcl_object_len(o) as usize];
        vcl_object_read(o, 0, bytes.as_mut_ptr(), bytes.len());
        vcl_object_free(o);
        bytes
    }
}
/// Read a variable-length word table through `f(out, len) -> total`.
fn words(f: impl Fn(*mut u64, usize) -> u64) -> Vec<u64> {
    let n = f(std::ptr::null_mut(), 0) as usize;
    let mut out = vec![0u64; n];
    f(out.as_mut_ptr(), out.len());
    out
}
fn bytes_of(f: impl Fn(*mut u8, usize) -> u64) -> Vec<u8> {
    let n = f(std::ptr::null_mut(), 0) as usize;
    let mut out = vec![0u8; n];
    f(out.as_mut_ptr(), out.len());
    out
}
fn ty(t: ir::Type) -> u32 {
    codes::ty_code(t)
}
fn decl(m: *mut vesper_cranelift_sys::Module, name: &str, linkage: Linkage, sig: u32) -> u32 {
    // SAFETY: a live handle and a valid name.
    let f = unsafe {
        vcl_declare_function(
            m,
            name.as_ptr(),
            name.len(),
            codes::linkage_code(linkage),
            sig,
        )
    };
    assert_ne!(f, INVALID, "{}", module_error(m));
    f
}

// ---------------------------------------------------------------------------
// 1. sext/uext attributes.

fn ext_sig(m: &dyn Module) -> (Signature, Signature) {
    let mut callee = m.make_signature();
    callee.params.push(AbiParam::new(types::I8).sext());
    callee.params.push(AbiParam::new(types::I16).uext());
    callee.returns.push(AbiParam::new(types::I32).sext());
    let mut caller = m.make_signature();
    caller.params.push(AbiParam::new(types::I8).sext());
    caller.returns.push(AbiParam::new(types::I32).sext());
    (callee, caller)
}

fn rust_ext(triple: &str) -> Vec<u8> {
    let mut m = rust_module(triple);
    let (callee_sig, caller_sig) = ext_sig(&m);
    let callee = m
        .declare_function("ext_callee", Linkage::Import, &callee_sig)
        .unwrap();
    let caller = m
        .declare_function("ext_caller", Linkage::Export, &caller_sig)
        .unwrap();
    let mut ctx = m.make_context();
    ctx.func.signature = caller_sig;
    let mut fctx = FunctionBuilderContext::new();
    let mut b = FunctionBuilder::new(&mut ctx.func, &mut fctx);
    let entry = b.create_block();
    b.append_block_params_for_function_params(entry);
    b.switch_to_block(entry);
    let x = b.block_params(entry)[0];
    let seven = b.ins().iconst(types::I16, 7);
    let r = m.declare_func_in_func(callee, b.func);
    let call = b.ins().call(r, &[x, seven]);
    let v = b.inst_results(call)[0];
    b.ins().return_(&[v]);
    b.seal_all_blocks();
    b.finalize();
    m.define_function(caller, &mut ctx).unwrap();
    m.finish().emit().unwrap()
}

fn shim_ext(triple: &str) -> (Vec<u8>, String) {
    let m = shim_module(triple);
    // SAFETY: live handles from this module throughout.
    unsafe {
        vcl_module_keep_clif(m, true);
        let callee_sig = vcl_sig_new(m, 0);
        vcl_sig_param_ext(m, callee_sig, ty(types::I8), 2);
        vcl_sig_param_ext(m, callee_sig, ty(types::I16), 1);
        vcl_sig_return_ext(m, callee_sig, ty(types::I32), 2);
        let caller_sig = vcl_sig_new(m, 0);
        vcl_sig_param_ext(m, caller_sig, ty(types::I8), 2);
        vcl_sig_return_ext(m, caller_sig, ty(types::I32), 2);
        let callee = decl(m, "ext_callee", Linkage::Import, callee_sig);
        let caller = decl(m, "ext_caller", Linkage::Export, caller_sig);
        let b = vcl_builder_new(m, caller_sig);
        let entry = vcl_create_block(b);
        vcl_append_block_params_for_function_params(b, entry);
        vcl_switch_to_block(b, entry);
        let x = vcl_block_param(b, entry, 0);
        let seven = vcl_iconst(b, ty(types::I16), 7);
        let r = vcl_import_function(b, m, callee);
        let args = [x, seven];
        vcl_call(b, r, args.as_ptr(), args.len());
        let v = vcl_inst_result(b, 0);
        vcl_return(b, &v, 1);
        vcl_seal_all_blocks(b);
        assert_eq!(vcl_define_function(m, caller, b), 0, "{}", module_error(m));
        let clif = String::from_utf8(bytes_of(|o, n| vcl_module_last_clif(m, 0, o, n))).unwrap();
        (finish(m), clif)
    }
}

#[test]
fn sext_and_uext_attributes_match_the_rust_builder() {
    let _serial = serial();
    for triple in TRIPLES {
        let (shim, clif) = shim_ext(triple);
        assert_eq!(shim, rust_ext(triple), "{triple}: objects differ");
        assert!(
            clif.contains("i8 sext") && clif.contains("i32 sext"),
            "{clif}"
        );
    }
    // An unknown extension is refused and poisons the module.
    let m = shim_module(TRIPLES[0]);
    // SAFETY: a live handle.
    unsafe {
        let s = vcl_sig_new(m, 0);
        assert_eq!(vcl_sig_param_ext(m, s, ty(types::I8), 3), INVALID);
        assert!(module_error(m).contains("extension"));
        vcl_module_free(m);
    }
}

// ---------------------------------------------------------------------------
// 2. fvpromote_low / fvdemote.

fn rust_vector(triple: &str) -> Vec<u8> {
    let mut m = rust_module(triple);
    for (name, from, to, promote) in [
        ("promote", types::F32X4, types::F64X2, true),
        ("demote", types::F64X2, types::F32X4, false),
    ] {
        let mut sig = m.make_signature();
        sig.params.push(AbiParam::new(from));
        sig.returns.push(AbiParam::new(to));
        let f = m.declare_function(name, Linkage::Export, &sig).unwrap();
        let mut ctx = m.make_context();
        ctx.func.signature = sig;
        let mut fctx = FunctionBuilderContext::new();
        let mut b = FunctionBuilder::new(&mut ctx.func, &mut fctx);
        let entry = b.create_block();
        b.append_block_params_for_function_params(entry);
        b.switch_to_block(entry);
        let x = b.block_params(entry)[0];
        let v = if promote {
            b.ins().fvpromote_low(x)
        } else {
            b.ins().fvdemote(x)
        };
        b.ins().return_(&[v]);
        b.seal_all_blocks();
        b.finalize();
        m.define_function(f, &mut ctx).unwrap();
    }
    m.finish().emit().unwrap()
}

fn shim_vector(triple: &str) -> Vec<u8> {
    let m = shim_module(triple);
    // SAFETY: live handles from this module throughout.
    unsafe {
        for (name, from, to, op) in [
            ("promote", types::F32X4, types::F64X2, 20),
            ("demote", types::F64X2, types::F32X4, 21),
        ] {
            let sig = vcl_sig_new(m, 0);
            vcl_sig_param(m, sig, ty(from));
            vcl_sig_return(m, sig, ty(to));
            let f = decl(m, name, Linkage::Export, sig);
            let b = vcl_builder_new(m, sig);
            let entry = vcl_create_block(b);
            vcl_append_block_params_for_function_params(b, entry);
            vcl_switch_to_block(b, entry);
            let x = vcl_block_param(b, entry, 0);
            let v = vcl_unary(b, op, x);
            assert_eq!(vcl_value_type(b, v), ty(to));
            vcl_return(b, &v, 1);
            vcl_seal_all_blocks(b);
            assert_eq!(vcl_define_function(m, f, b), 0, "{}", module_error(m));
        }
        finish(m)
    }
}

#[test]
fn vector_float_conversions_match_the_rust_builder() {
    let _serial = serial();
    for triple in TRIPLES {
        assert_eq!(shim_vector(triple), rust_vector(triple), "{triple}");
    }
    // The batch form reaches them too (they are `vcl_unary` opcodes).
    let m = shim_module(TRIPLES[0]);
    // SAFETY: live handles from this module.
    unsafe {
        let sig = vcl_sig_new(m, 0);
        vcl_sig_param(m, sig, ty(types::F32X4));
        let b = vcl_builder_new(m, sig);
        let entry = vcl_create_block(b);
        vcl_append_block_params_for_function_params(b, entry);
        vcl_switch_to_block(b, entry);
        let x = vcl_block_param(b, entry, 0);
        let code = [
            batch::head(batch::UNARY, 20, 0),
            u64::from(x),
            batch::head(batch::UNARY, 21, 0),
            BATCH_RESULT,
        ];
        let mut out = [0u32; 2];
        assert_eq!(
            vcl_emit(b, code.as_ptr(), code.len(), out.as_mut_ptr(), 2),
            2
        );
        assert_eq!(vcl_value_type(b, out[0]), ty(types::F64X2));
        assert_eq!(vcl_value_type(b, out[1]), ty(types::F32X4));
        vcl_builder_free(b);
        vcl_module_free(m);
    }
}

#[test]
fn batched_low_word_query_preserves_the_last_instruction() {
    let _serial = serial();
    let m = shim_module(TRIPLES[0]);
    // SAFETY: all values belong to this live builder.
    unsafe {
        let sig = vcl_sig_new(m, 0);
        let b = vcl_builder_new(m, sig);
        let entry = vcl_create_block(b);
        vcl_switch_to_block(b, entry);
        let lo = vcl_iconst(b, ty(types::I64), 42);
        let hi = vcl_iconst(b, ty(types::I64), 2);
        let zero = vcl_binary_imm(b, codes::binary_imm::BAND_IMM, hi, 1);
        let concat = vcl_iconcat(b, lo, zero);
        let general = vcl_iconcat(b, lo, hi);
        let widened = vcl_convert(b, codes::convert::UEXTEND, ty(types::I128), lo);
        let query = batch::head(batch::UNSIGNED_LOW_WORD, 0, 0);
        let records = [
            query,
            u64::from(widened),
            query,
            u64::from(concat),
            query,
            u64::from(general),
        ];
        let mut answers = [INVALID; 3];
        assert_eq!(
            vcl_emit(
                b,
                records.as_ptr(),
                records.len(),
                answers.as_mut_ptr(),
                answers.len()
            ),
            answers.len() as u32
        );
        assert_eq!(answers, [lo, lo, INVALID]);
        assert_eq!(vcl_inst_result(b, 0), widened);
        let malformed = [query, u64::from(INVALID)];
        assert_eq!(
            vcl_emit(
                b,
                malformed.as_ptr(),
                malformed.len(),
                answers.as_mut_ptr(),
                answers.len()
            ),
            INVALID
        );
        vcl_builder_free(b);
        vcl_module_free(m);
    }
}

// ---------------------------------------------------------------------------
// 3. Declaration listing.

#[test]
fn immutable_data_is_interned_by_bytes_and_alignment() {
    let _serial = serial();
    let m = shim_module(TRIPLES[0]);
    // SAFETY: a live module and byte slices valid for each call.
    unsafe {
        let intern = |bytes: &[u8], alignment| {
            vcl_intern_readonly_data(m, bytes.as_ptr(), bytes.len(), alignment)
        };
        let first = intern(b"sample", 1);
        assert_ne!(first, INVALID);
        assert_eq!(first, intern(b"sample", 1));
        assert_ne!(first, intern(b"sample", 8));
        assert_ne!(first, intern(b"samplE", 1));
        assert_eq!(vcl_module_data_count(m), 3);
        assert_eq!(intern(b"sample", 3), INVALID);
        vcl_module_free(m);
    }
}

#[test]
fn declarations_are_listed_with_their_names_linkage_and_signatures() {
    let _serial = serial();
    let m = shim_module(TRIPLES[0]);
    // SAFETY: live handles from this module throughout.
    unsafe {
        let s2 = vcl_sig_new(m, 0);
        vcl_sig_param(m, s2, ty(types::I64));
        vcl_sig_param(m, s2, ty(types::I32));
        vcl_sig_return(m, s2, ty(types::I64));
        let s0 = vcl_sig_new(m, 0);
        let f = decl(m, "listed_f", Linkage::Export, s2);
        let g = decl(m, "listed_g", Linkage::Import, s0);
        let d = vcl_declare_data(m, b"listed_d".as_ptr(), 8, 1, true, false);
        let t = vcl_declare_data(m, b"listed_t".as_ptr(), 8, 0, false, true);
        assert_eq!(vcl_module_function_count(m), 2);
        assert_eq!(vcl_module_function_at(m, 0), f);
        assert_eq!(vcl_module_function_at(m, 1), g);
        assert_eq!(vcl_module_function_at(m, 2), INVALID);
        assert_eq!(vcl_module_function_linkage(m, f), 4);
        assert_eq!(vcl_module_function_linkage(m, g), 0);
        let name = bytes_of(|o, n| vcl_module_function_name(m, g, o, n));
        assert_eq!(name, b"listed_g");
        // The declared signature comes back as a new signature index that
        // builds a function with the same parameters.
        let s = vcl_module_function_signature(m, f);
        assert_ne!(s, INVALID);
        let b = vcl_builder_new(m, s);
        let entry = vcl_create_block(b);
        assert_eq!(vcl_append_block_params_for_function_params(b, entry), 2);
        vcl_builder_free(b);
        assert_eq!(vcl_module_data_count(m), 2);
        assert_eq!(vcl_module_data_at(m, 0), d);
        assert_eq!(vcl_module_data_at(m, 1), t);
        assert_eq!(vcl_module_data_at(m, 2), INVALID);
        assert_eq!(
            bytes_of(|o, n| vcl_module_data_name(m, t, o, n)),
            b"listed_t"
        );
        assert_eq!(vcl_module_data_linkage(m, d), 1 | 1 << 8);
        assert_eq!(vcl_module_data_linkage(m, t), 1 << 9);
        assert!(module_error(m).is_empty(), "{}", module_error(m));
        assert_eq!(vcl_module_function_linkage(m, 9), INVALID);
        vcl_module_free(m);
    }
}

#[test]
fn a_lent_module_lists_the_hosts_declarations_by_cranelift_id() {
    let _serial = serial();
    let mut m = rust_module(TRIPLES[0]);
    let sig = m.make_signature();
    let a = m.declare_function("a", Linkage::Local, &sig).unwrap();
    let b = m.declare_function("b", Linkage::Export, &sig).unwrap();
    let d = m.declare_data("d", Linkage::Local, false, false).unwrap();
    let (got, crossing) = lend_module(&mut m, 0, &[], |call| {
        // SAFETY: the lent call's address, live for this closure.
        unsafe {
            let lm = vcl_call_module(call);
            let got = (
                vcl_module_function_at(lm, 0),
                vcl_module_function_at(lm, 1),
                vcl_module_function_linkage(lm, b.as_u32()),
                vcl_module_data_at(lm, 0),
                bytes_of(|o, n| vcl_module_data_name(lm, d.as_u32(), o, n)),
            );
            vcl_call_return_module(call, lm);
            got
        }
    });
    assert!(crossing.error.is_none(), "{:?}", crossing.error);
    assert_eq!(got, (a.as_u32(), b.as_u32(), 4, d.as_u32(), b"d".to_vec()));
}

// ---------------------------------------------------------------------------
// 4 and 5. Read-back and functions defined from bytes.

/// The function the read-back checks compile: a stack slot, a call to an
/// imported function, a data address and a conditional trap.
///
/// fn probe(x: i64) -> i64 { slot = x; if x == 0 trap; callee(slot) + &table }
struct Probe {
    callee: u32,
    table: u32,
}

fn rust_probe(b: &mut FunctionBuilder, callee: ir::FuncRef, table: ir::GlobalValue) {
    let entry = b.create_block();
    b.append_block_params_for_function_params(entry);
    b.switch_to_block(entry);
    let x = b.block_params(entry)[0];
    let slot = b.create_sized_stack_slot(StackSlotData::new(StackSlotKind::ExplicitSlot, 32, 3));
    b.ins().stack_store(x, slot, 8);
    b.ins().trapz(x, TrapCode::STACK_OVERFLOW);
    let y = b.ins().stack_load(types::I64, slot, 8);
    let call = b.ins().call(callee, &[y]);
    let r = b.inst_results(call)[0];
    let t = b.ins().symbol_value(types::I64, table);
    let v = b.ins().iadd(r, t);
    b.ins().return_(&[v]);
    b.seal_all_blocks();
}

type Ids = (
    vesper_cranelift_sys::cranelift_module::FuncId,
    vesper_cranelift_sys::cranelift_module::FuncId,
    vesper_cranelift_sys::cranelift_module::DataId,
);

/// Declare the probe's callee, table and itself, in the shim test's order.
fn rust_declare(m: &mut ObjectModule) -> (Signature, Ids) {
    let mut sig = m.make_signature();
    sig.params.push(AbiParam::new(types::I64));
    sig.returns.push(AbiParam::new(types::I64));
    let callee = m
        .declare_function("probe_callee", Linkage::Import, &sig)
        .unwrap();
    let table = m
        .declare_data("probe_table", Linkage::Local, false, false)
        .unwrap();
    let probe = m.declare_function("probe", Linkage::Export, &sig).unwrap();
    let mut d = DataDescription::new();
    d.define_zeroinit(16);
    m.define_data(table, &d).unwrap();
    (sig, (callee, probe, table))
}

/// What Cranelift tells a Rust host about the compiled probe, in the
/// shim's words: (code, relocs, call sites, traps, frame size, CLIF).
type Readback = (Vec<u8>, Vec<u64>, Vec<u64>, Vec<u64>, u64, String);

/// Compile the probe in Rust; optionally define it from its bytes.
fn rust_readback(triple: &str, define_bytes: bool) -> (Readback, Vec<u8>) {
    let mut m = rust_module(triple);
    let (sig, (callee, probe, table)) = rust_declare(&mut m);
    let mut ctx = Context::new();
    ctx.func.signature = sig;
    let mut fctx = FunctionBuilderContext::new();
    {
        let mut b = FunctionBuilder::new(&mut ctx.func, &mut fctx);
        let cr = m.declare_func_in_func(callee, b.func);
        let tg = m.declare_data_in_func(table, b.func);
        rust_probe(&mut b, cr, tg);
        b.finalize();
    }
    let clif = ctx.func.display().to_string();
    ctx.compile(m.isa(), &mut control::ControlPlane::default())
        .unwrap();
    let c = ctx.compiled_code().unwrap();
    let code = c.code_buffer().to_vec();
    // The shim's handle indices: callee 0, probe 1; table 0.
    let mut relocs = Vec::new();
    for r in c.buffer.relocs() {
        let (kind, target) = match &r.target {
            FinalizedRelocTarget::ExternalName(ir::ExternalName::User(reff)) => {
                let name = &ctx.func.params.user_named_funcs()[*reff];
                assert!(name.namespace <= 1);
                let index = if name.namespace == 0 {
                    [callee, probe]
                        .iter()
                        .position(|f| f.as_u32() == name.index)
                        .unwrap()
                } else {
                    assert_eq!(name.index, table.as_u32());
                    0
                };
                (u64::from(name.namespace), index as u64)
            }
            FinalizedRelocTarget::Func(off) => (4, u64::from(*off)),
            other => panic!("unexpected relocation target {other:?}"),
        };
        let code_of = codes::reloc_code(r.kind);
        assert_ne!(code_of, 0, "{:?} missing from codes::RELOC", r.kind);
        relocs.extend([
            u64::from(r.offset),
            u64::from(code_of),
            kind,
            target,
            r.addend as u64,
        ]);
    }
    let calls = c
        .buffer
        .call_sites()
        .flat_map(|s| {
            [
                u64::from(s.ret_addr),
                s.frame_offset.map_or(u64::MAX, u64::from),
            ]
        })
        .collect();
    let traps = c
        .buffer
        .traps()
        .iter()
        .flat_map(|t| [u64::from(t.offset), u64::from(t.code.as_raw().get())])
        .collect();
    let frame = u64::from(c.frame_size);
    let module_relocs: Vec<ModuleReloc> = c
        .buffer
        .relocs()
        .iter()
        .map(|r| ModuleReloc::from_mach_reloc(r, &ctx.func, probe))
        .collect();
    if define_bytes {
        m.define_function_bytes(probe, 16, &code, &module_relocs)
            .unwrap();
    }
    let object = if define_bytes {
        m.finish().emit().unwrap()
    } else {
        Vec::new()
    };
    ((code, relocs, calls, traps, frame, clif), object)
}

/// The same through the shim.
fn shim_readback(triple: &str, define_bytes: bool) -> (Readback, Vec<u8>) {
    let m = shim_module(triple);
    // SAFETY: live handles from this module throughout.
    unsafe {
        vcl_module_keep_clif(m, true);
        let sig = vcl_sig_new(m, 0);
        vcl_sig_param(m, sig, ty(types::I64));
        vcl_sig_return(m, sig, ty(types::I64));
        let p = Probe {
            callee: decl(m, "probe_callee", Linkage::Import, sig),
            table: vcl_declare_data(m, b"probe_table".as_ptr(), 11, 1, false, false),
        };
        let probe = decl(m, "probe", Linkage::Export, sig);
        let d = vcl_data_new();
        vcl_data_zeroinit(d, 16);
        assert_eq!(vcl_define_data(m, p.table, d), 0);
        let b = vcl_builder_new(m, sig);
        let cr = vcl_import_function(b, m, p.callee);
        let tg = vcl_import_data(b, m, p.table);
        let entry = vcl_create_block(b);
        vcl_append_block_params_for_function_params(b, entry);
        vcl_switch_to_block(b, entry);
        let x = vcl_block_param(b, entry, 0);
        let slot = vcl_stack_slot(b, 32, 3);
        vcl_stack_store(b, x, slot, 8);
        vcl_trap_if(b, x, false, 1);
        let y = vcl_stack_load(b, ty(types::I64), slot, 8);
        vcl_call(b, cr, &y, 1);
        let r = vcl_inst_result(b, 0);
        let t = vcl_symbol_value(b, ty(types::I64), tg);
        let v = vcl_binary(b, 1, r, t);
        vcl_return(b, &v, 1);
        vcl_seal_all_blocks(b);
        let size = vcl_compile(m, b);
        assert_ne!(size, u64::MAX, "{}", module_error(m));
        let code = bytes_of(|o, n| vcl_module_last_code(m, 0, o, n));
        assert_eq!(code.len() as u64, size);
        let relocs = words(|o, n| vcl_module_last_relocs(m, o, n));
        let calls = words(|o, n| vcl_module_last_call_sites(m, o, n));
        let traps = words(|o, n| vcl_module_last_traps(m, o, n));
        let frame = vcl_module_last_frame_size(m);
        let clif = String::from_utf8(bytes_of(|o, n| vcl_module_last_clif(m, 0, o, n))).unwrap();
        if define_bytes {
            let r = vcl_define_function_bytes(
                m,
                probe,
                16,
                code.as_ptr(),
                code.len(),
                relocs.as_ptr(),
                relocs.len(),
            );
            assert_eq!(r, 0, "{}", module_error(m));
        }
        let object = if define_bytes {
            finish(m)
        } else {
            // The exported probe is not defined: the object cannot finish.
            vcl_module_free(m);
            Vec::new()
        };
        ((code, relocs, calls, traps, frame, clif), object)
    }
}

#[test]
fn read_back_equals_what_cranelift_reports_to_a_rust_host() {
    let _serial = serial();
    for triple in TRIPLES {
        let (shim, _) = shim_readback(triple, false);
        let (rust, _) = rust_readback(triple, false);
        assert_eq!(shim.0, rust.0, "{triple}: code");
        assert_eq!(shim.1, rust.1, "{triple}: relocations");
        assert_eq!(shim.2, rust.2, "{triple}: call sites");
        assert_eq!(shim.3, rust.3, "{triple}: traps");
        assert_eq!(shim.4, rust.4, "{triple}: frame size");
        assert_eq!(shim.5, rust.5, "{triple}: CLIF");
        // The probe calls once, references the callee and the table, traps
        // once and has a frame (its 32-byte slot at least).
        assert_eq!(shim.2.len(), 2, "{triple}: one call site");
        assert!(shim.1.len() >= 2 * 5, "{triple}: {:?}", shim.1);
        assert_eq!(shim.3.len(), 2, "{triple}: one trap");
        assert!(shim.4 >= 32, "{triple}: frame of {}", shim.4);
        assert!(shim.5.contains("ss0 = explicit_slot 32"), "{}", shim.5);
    }
}

#[test]
fn windows_coff_keeps_unwind_tables_without_definition_readback() {
    use object::{Object as _, ObjectSection as _};
    use vesper_cranelift_sys::windows_unwind::RUNTIME_FUNCTION_SIZE;

    let _serial = serial();
    let m = shim_module_with_flags(MSVC_TARGET, &format!("{FLAGS};{SKIP_DEFINITION_READBACK}"));
    // SAFETY: the stub, caller, and builder belong to this live module.
    let bytes = unsafe {
        let sig = vcl_sig_new(m, 0);
        let callee = decl(m, "callee", Linkage::Import, sig);
        let caller = decl(m, "caller", Linkage::Export, sig);
        let leaf = decl(m, "raw_leaf", Linkage::Export, sig);
        let ret = [0xc3];
        assert_eq!(
            vcl_define_function_bytes(m, leaf, 1, ret.as_ptr(), ret.len(), std::ptr::null(), 0),
            0
        );
        let b = vcl_builder_new(m, sig);
        let reference = vcl_import_function(b, m, callee);
        let entry = vcl_create_block(b);
        vcl_switch_to_block(b, entry);
        vcl_call(b, reference, std::ptr::null(), 0);
        vcl_return(b, std::ptr::null(), 0);
        vcl_seal_all_blocks(b);
        assert_eq!(vcl_define_function(m, caller, b), 0, "{}", module_error(m));
        assert_eq!(vcl_module_last_unwind(m, std::ptr::null_mut(), 0), 0);
        finish(m)
    };
    let coff = object::File::parse(bytes.as_slice()).unwrap();
    assert!(
        !coff
            .section_by_name(".xdata")
            .unwrap()
            .data()
            .unwrap()
            .is_empty()
    );
    let table = coff.section_by_name(".pdata").unwrap();
    assert_eq!(table.size(), RUNTIME_FUNCTION_SIZE as u64);
    let relocations: Vec<_> = table
        .relocations()
        .map(|(_, relocation)| relocation.flags())
        .collect();
    assert_eq!(
        relocations,
        vec![
            object::RelocationFlags::Coff {
                typ: object::pe::IMAGE_REL_AMD64_ADDR32NB,
            };
            RUNTIME_FUNCTION_SIZE / std::mem::size_of::<u32>()
        ]
    );
}

#[test]
fn jit_invokes_published_nullary_scalars_with_the_declared_abi() {
    let _lock = serial();
    // SAFETY: each result buffer is writable and all function handles stay
    // in their defining module until its final call.
    unsafe {
        let empty = std::ptr::null();
        let m = vcl_jit_module_new(empty, 0, empty, 0, std::ptr::null(), 0);
        assert!(!m.is_null(), "{}", new_error());
        let entries = [
            ("word", types::I64, u64::MAX),
            ("single", types::F32, u64::from((-0.0_f32).to_bits())),
            ("double", types::F64, (-19.75_f64).to_bits()),
        ];
        let mut ids = Vec::new();
        for (name, lane, bits) in entries {
            let sig = vcl_sig_new(m, 0);
            vcl_sig_return(m, sig, ty(lane));
            let id = decl(m, name, Linkage::Export, sig);
            let b = vcl_builder_new(m, sig);
            let block = vcl_create_block(b);
            vcl_switch_to_block(b, block);
            let value = match lane {
                types::I64 => vcl_iconst(b, ty(lane), bits as i64),
                types::F32 => vcl_f32const(b, bits as u32),
                types::F64 => vcl_f64const(b, bits),
                _ => unreachable!(),
            };
            vcl_return(b, &value, 1);
            vcl_seal_all_blocks(b);
            assert_eq!(vcl_define_function(m, id, b), 0, "{}", module_error(m));
            ids.push(id);
        }
        let mut result = 0;
        assert_ne!(
            vcl_jit_invoke_scalar(m, ids[0], ty(types::I64), &mut result, 1),
            0
        );
        assert_eq!(result, 0);
        assert!(module_error(m).contains("not finalized"));
        assert_eq!(vcl_module_finalize(m), 0, "{}", module_error(m));
        for ((_, lane, bits), id) in entries.into_iter().zip(ids.iter().copied()) {
            assert_eq!(vcl_jit_invoke_scalar(m, id, ty(lane), &mut result, 1), 0);
            assert_eq!(result, bits);
        }
        let previous = result;
        assert_ne!(
            vcl_jit_invoke_scalar(m, ids[0], ty(types::F64), &mut result, 1),
            0
        );
        assert_eq!(result, previous);
        vcl_module_free(m);
    }
}

#[test]
#[cfg(unix)]
fn explicit_jit_imports_only_require_bindings_for_referenced_symbols() {
    let _lock = serial();
    let flags = b"vesper_explicit_jit_imports=true";
    let null = std::ptr::null();
    // SAFETY: live module and builder handles with the declared signatures.
    unsafe {
        let m = vcl_jit_module_new(flags.as_ptr(), flags.len(), null, 0, std::ptr::null(), 0);
        assert!(!m.is_null(), "{}", new_error());
        let sig = vcl_sig_new(m, 0);
        vcl_sig_return(m, sig, ty(types::I32));
        let getpid = decl(m, "getpid", Linkage::Import, sig);
        let first = decl(m, "first", Linkage::Export, sig);
        let b = vcl_builder_new(m, sig);
        let entry = vcl_create_block(b);
        vcl_switch_to_block(b, entry);
        let value = vcl_iconst(b, ty(types::I32), 42);
        vcl_return(b, &value, 1);
        vcl_seal_all_blocks(b);
        assert_eq!(vcl_define_function(m, first, b), 0, "{}", module_error(m));
        assert_eq!(vcl_module_finalize(m), 0, "{}", module_error(m));

        let second = decl(m, "second", Linkage::Export, sig);
        let b = vcl_builder_new(m, sig);
        let entry = vcl_create_block(b);
        vcl_switch_to_block(b, entry);
        let callee = vcl_import_function(b, m, getpid);
        vcl_call(b, callee, std::ptr::null(), 0);
        let value = vcl_inst_result(b, 0);
        vcl_return(b, &value, 1);
        vcl_seal_all_blocks(b);
        assert_eq!(vcl_define_function(m, second, b), 0, "{}", module_error(m));
        assert_ne!(vcl_module_finalize(m), 0);
        assert!(!module_error(m).is_empty());
        vcl_module_free(m);
    }
}

#[test]
fn functions_defined_from_bytes_match_the_rust_module() {
    let _serial = serial();
    for triple in TRIPLES {
        let (_, shim) = shim_readback(triple, true);
        let (_, rust) = rust_readback(triple, true);
        assert_eq!(shim, rust, "{triple}: objects differ");
    }
}

#[test]
fn malformed_relocations_are_refused() {
    let _serial = serial();
    let m = shim_module(TRIPLES[0]);
    // SAFETY: live handles from this module.
    unsafe {
        let sig = vcl_sig_new(m, 0);
        let f = decl(m, "bad", Linkage::Export, sig);
        let code = [0xc3u8];
        let short = [0u64; 4];
        assert_eq!(
            vcl_define_function_bytes(m, f, 1, code.as_ptr(), 1, short.as_ptr(), short.len()),
            1
        );
        assert!(
            module_error(m).contains("multiple of 5"),
            "{}",
            module_error(m)
        );
        vcl_module_free(m);
        for bad in [
            [0, 999, 0, 0, 0],
            [0, codes::reloc_code(Reloc::Abs8) as u64, 0, 7, 0],
            [0, codes::reloc_code(Reloc::Abs8) as u64, 5, 0, 0],
        ] {
            let m = shim_module(TRIPLES[0]);
            let sig = vcl_sig_new(m, 0);
            let f = decl(m, "bad", Linkage::Export, sig);
            let code = [0u8; 8];
            assert_eq!(
                vcl_define_function_bytes(m, f, 1, code.as_ptr(), 8, bad.as_ptr(), 5),
                1,
                "{bad:?}"
            );
            vcl_module_free(m);
        }
    }
}

#[test]
fn every_relocation_kind_round_trips_its_code() {
    for (code, r) in codes::RELOC {
        assert_eq!(codes::reloc(*code), Some(*r));
        assert_eq!(codes::reloc_code(*r), *code);
    }
    assert_eq!(codes::reloc(0), None);
}

// ---------------------------------------------------------------------------
// The calls from Vesper (tests/fixtures/sh5_extras.ves).

/// Built by Stage 2 and run with the Cranelift component
/// (tests/support/stage2.rs).
#[test]
fn vesper_reaches_every_new_call() {
    let Some(stage2) = stage2::stage2() else {
        return;
    };
    let extras = fixture("sh5_extras.ves");
    assert_eq!(
        stage2.answer(&extras, "typed_words"),
        1,
        "typed entity words"
    );
    let id = stage2.answer(&extras, "extras");
    assert_ne!(id, 0, "the fixture failed");
    let shim = stage2.published(id).expect("published object");
    let _serial = serial();
    let (_, rust) = rust_readback(TRIPLES[0], true);
    assert_eq!(shim, rust, "the Vesper-built object differs from Rust's");
}

#[test]
fn host_encoder_only_handles_plain_object_definitions() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let _serial = serial();
    const ENCODED_NAME: &str = "host_encoded";
    const X86_UD2: [u8; 2] = [0x0f, 0x0b];
    static ENCODED: AtomicUsize = AtomicUsize::new(0);
    install_object_definition(|module, id, _| {
        if module.declarations().get_function_decl(id).name.as_deref() != Some(ENCODED_NAME) {
            return None;
        }
        ENCODED.fetch_add(1, Ordering::Relaxed);
        Some(
            module
                .define_function_bytes(id, 1, &X86_UD2, &[])
                .map(|()| X86_UD2.len())
                .map_err(|e| e.to_string()),
        )
    })
    .unwrap();
    for (flags, plain) in [
        ("vesper_definition_readback=false", true),
        (TRAP_DEFINITION_READBACK, false),
    ] {
        let m = shim_module_with_flags(TRIPLES[0], flags);
        // SAFETY: the builder, block and function all belong to this module.
        unsafe {
            let sig = vcl_sig_new(m, 0);
            let f = decl(m, ENCODED_NAME, Linkage::Export, sig);
            let b = vcl_builder_new(m, sig);
            let block = vcl_create_block(b);
            vcl_switch_to_block(b, block);
            vcl_trap(b, 1);
            vcl_seal_all_blocks(b);
            assert_eq!(vcl_define_function(m, f, b), 0, "{}", module_error(m));
            if plain {
                assert_eq!(vcl_module_code_bytes(m), X86_UD2.len() as u64);
            }
            assert_eq!(
                words(|out, len| vcl_module_last_traps(m, out, len)).is_empty(),
                plain
            );
            assert!(!finish(m).is_empty());
        }
    }
    assert_eq!(ENCODED.load(Ordering::Relaxed), 1);
}

#[test]
fn trap_only_definitions_keep_the_object_and_trap_records() {
    let _serial = serial();
    for triple in TRIPLES {
        let mut results = Vec::new();
        for (flags, full) in [
            (FLAGS.to_owned(), true),
            (format!("{FLAGS};{TRAP_DEFINITION_READBACK}"), false),
        ] {
            let m = shim_module_with_flags(triple, &flags);
            // SAFETY: the builder and signatures belong to this live module.
            unsafe {
                let sig = vcl_sig_new(m, 0);
                let f = decl(m, "trap", Linkage::Export, sig);
                let b = vcl_builder_new(m, sig);
                let block = vcl_create_block(b);
                vcl_switch_to_block(b, block);
                vcl_trap(b, 1);
                vcl_seal_all_blocks(b);
                assert_eq!(vcl_define_function(m, f, b), 0, "{}", module_error(m));
                let code = bytes_of(|out, len| vcl_module_last_code(m, 0, out, len));
                assert_eq!(code.is_empty(), !full);
                let traps = words(|out, len| vcl_module_last_traps(m, out, len));
                assert!(!traps.is_empty());
                let size = vcl_module_code_bytes(m);
                assert_ne!(size, 0);
                results.push((traps, size, finish(m)));
            }
        }
        assert!(
            results[0] == results[1],
            "{triple}: trap-only output differs"
        );
    }
}

#[test]
fn defining_bytes_replaces_the_read_back() {
    let _serial = serial();
    let m = shim_module(TRIPLES[0]);
    // SAFETY: live handles from this module.
    unsafe {
        let sig = vcl_sig_new(m, 0);
        let f = decl(m, "compiled", Linkage::Local, sig);
        let g = decl(m, "placed", Linkage::Local, sig);
        let _ = f;
        let b = vcl_builder_new(m, sig);
        let e = vcl_create_block(b);
        vcl_switch_to_block(b, e);
        vcl_trap(b, 1);
        vcl_seal_all_blocks(b);
        assert_ne!(vcl_compile(m, b), u64::MAX, "{}", module_error(m));
        assert_eq!(words(|o, n| vcl_module_last_traps(m, o, n)).len(), 2);
        let code = [0xc3u8, 0x90, 0x90, 0x90, 0, 0, 0, 0, 0, 0, 0, 0];
        let relocs = [4, codes::reloc_code(Reloc::Abs8) as u64, 4, 0, 0];
        let r = vcl_define_function_bytes(m, g, 1, code.as_ptr(), 12, relocs.as_ptr(), 5);
        assert_eq!(r, 0, "{}", module_error(m));
        assert_eq!(bytes_of(|o, n| vcl_module_last_code(m, 0, o, n)), code);
        assert_eq!(words(|o, n| vcl_module_last_relocs(m, o, n)), relocs);
        assert!(words(|o, n| vcl_module_last_traps(m, o, n)).is_empty());
        assert!(words(|o, n| vcl_module_last_call_sites(m, o, n)).is_empty());
        assert_eq!(vcl_module_last_frame_size(m), 0);
        vcl_module_free(m);
    }
}

#[test]
fn finishing_a_jit_module_frees_it() {
    let _serial = serial();
    let before = live_handles();
    // SAFETY: an owned JIT module, consumed by the refused finish.
    unsafe {
        let m = vcl_jit_module_new(
            std::ptr::null(),
            0,
            std::ptr::null(),
            0,
            std::ptr::null(),
            0,
        );
        assert!(!m.is_null(), "{}", new_error());
        assert!(vcl_module_finish(m).is_null());
    }
    assert!(new_error().contains("finalized"), "{}", new_error());
    assert_eq!(
        live_handles(),
        before,
        "the refused finish leaked the module"
    );
}
