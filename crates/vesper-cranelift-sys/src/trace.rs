//! A record of the builder calls a function was built with, for the
//! differential of `@vesper/cranelift-native` (packages/vesper-cranelift-native,
//! SH7 slice 6, #2216).
//!
//! While [`start`] is in effect on a thread, every builder made there with
//! `vcl_builder_new` keeps the calls made on it as words, and when it is
//! finalized the trace and the function Cranelift built (`display`) are
//! kept until [`take`]. The Vesper builder replays the same calls and must
//! build the same function, entity for entity.
//!
//! # Words
//!
//! Per call: the call's code ([`Call`]), the number of argument words, the
//! argument words, then the call's answer (0 for a call with none). A
//! signature an argument carries is `call_conv, n_params, (type, ext)...,
//! n_returns, (type, ext)...` in the codes of `codes.rs`; a list is its
//! length, then its elements.

use std::cell::RefCell;

use cranelift_codegen::ir::{ArgumentExtension, Function, Signature};
use cranelift_codegen::isa::CallConv;

/// The traced calls, numbered for the trace words.
#[repr(u64)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Call {
    BuilderNew = 1,
    ImportFunction = 2,
    ImportSignature = 3,
    ImportData = 4,
    CreateBlock = 5,
    AppendBlockParam = 6,
    AppendBlockParamsForFunctionParams = 7,
    BlockParam = 8,
    SwitchToBlock = 9,
    SealBlock = 10,
    SealAllBlocks = 11,
    DeclareVar = 12,
    DefVar = 13,
    UseVar = 14,
    StackSlot = 15,
    InstResult = 16,
    ValueType = 17,
    Iconst = 18,
    F32const = 19,
    F64const = 20,
    Binary = 21,
    BinaryImm = 22,
    Unary = 23,
    Convert = 24,
    Ternary = 25,
    Overflow = 26,
    Icmp = 27,
    IcmpImm = 28,
    Fcmp = 29,
    Load = 30,
    Store = 31,
    StackAddr = 32,
    StackLoad = 33,
    StackStore = 34,
    Extractlane = 35,
    Insertlane = 36,
    Vconst = 37,
    Shuffle = 38,
    AtomicRmw = 39,
    AtomicLoad = 40,
    AtomicStore = 41,
    AtomicCas = 42,
    Isplit = 43,
    Iconcat = 44,
    FuncAddr = 45,
    SymbolValue = 46,
    GlobalValue = 47,
    GetStackPointer = 48,
    CallDirect = 49,
    CallIndirect = 50,
    ReturnCall = 51,
    Jump = 52,
    Brif = 53,
    Return = 54,
    Trap = 55,
    TrapIf = 56,
    Emit = 57,
    ImportDataColocated = 58,
    SetSrcloc = 59,
    SetColdBlock = 60,
    CurrentBlock = 61,
    SetFuncName = 62,
    ImportFunctionColocated = 63,
    Switch = 64,
    CallMemset = 65,
    CallMemmove = 66,
}

/// One finished function: its calls, Cranelift's text of it and the
/// function itself as it was when the builder finalized (before any CLIF
/// pass, so a test can run `clif_words` on it).
#[derive(Debug, Clone)]
pub struct Traced {
    pub calls: Vec<u64>,
    pub clif: String,
    pub func: Function,
}

thread_local! {
    static TRACES: RefCell<Option<Vec<Traced>>> = const { RefCell::new(None) };
}

/// Trace every builder this thread makes from now on.
pub fn start() {
    TRACES.with(|t| *t.borrow_mut() = Some(Vec::new()));
}

/// The functions traced since [`start`]; tracing stops.
pub fn take() -> Vec<Traced> {
    TRACES.with(|t| t.borrow_mut().take().unwrap_or_default())
}

pub(crate) fn active() -> bool {
    TRACES.with(|t| t.borrow().is_some())
}

pub(crate) fn finished(calls: Vec<u64>, clif: String, func: Function) {
    TRACES.with(|t| {
        if let Some(all) = t.borrow_mut().as_mut() {
            all.push(Traced { calls, clif, func });
        }
    });
}

/// Appends one call to `trace`.
pub(crate) fn push(trace: &mut Vec<u64>, call: Call, args: &[u64], answer: u64) {
    trace.push(call as u64);
    trace.push(args.len() as u64);
    trace.extend_from_slice(args);
    trace.push(answer);
}

/// The calling convention's code (the inverse of `codes::call_conv`).
pub fn call_conv_code(cc: CallConv) -> u64 {
    use crate::codes::callconv;
    u64::from(match cc {
        CallConv::SystemV => callconv::SYSTEM_V,
        CallConv::WindowsFastcall => callconv::WINDOWS_FASTCALL,
        CallConv::AppleAarch64 => callconv::APPLE_AARCH64,
        CallConv::Tail => callconv::TAIL,
        CallConv::Fast => callconv::FAST,
        CallConv::Cold => callconv::COLD,
        _ => callconv::DEFAULT,
    })
}

fn ext_code(ext: ArgumentExtension) -> u64 {
    use crate::codes::ext as code;
    u64::from(match ext {
        ArgumentExtension::None => code::NONE,
        ArgumentExtension::Uext => code::UEXT,
        ArgumentExtension::Sext => code::SEXT,
    })
}

/// A signature's words (see the module docs).
pub fn signature(sig: &Signature) -> Vec<u64> {
    let mut out = vec![call_conv_code(sig.call_conv), sig.params.len() as u64];
    for p in &sig.params {
        out.push(u64::from(crate::codes::ty_code(p.value_type)));
        out.push(ext_code(p.extension));
    }
    out.push(sig.returns.len() as u64);
    for r in &sig.returns {
        out.push(u64::from(crate::codes::ty_code(r.value_type)));
        out.push(ext_code(r.extension));
    }
    out
}

/// A list's words: its length, then its elements.
pub fn list<T: Copy + Into<u64>>(items: &[T]) -> Vec<u64> {
    let mut out = Vec::with_capacity(items.len() + 1);
    out.push(items.len() as u64);
    out.extend(items.iter().map(|&x| x.into()));
    out
}
