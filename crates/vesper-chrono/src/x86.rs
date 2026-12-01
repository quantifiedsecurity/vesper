//! The x86 instruction decoder `ipt_flow` walks code images with.
//!
//! It answers what the flow reconstructor needs of a disassembler: whether
//! the bytes at an address decode, the instruction's length, its flow-control
//! class, whether it is a far transfer and the target of a near relative
//! branch. The port-backed build asks the Vesper package (`vesper/src/x86.ves`,
//! whose decision tables `vesper/src/x86_tables.ves` are generated from
//! `iced-x86` by `crates/vesper-oracles/src/bin/x86_tables.rs`); the seed copy
//! and the differential tests decode with `iced-x86`, the reference.

/// The flow-control class of an instruction (the classes of `iced-x86`'s
/// `FlowControl`, which the Vesper tables number in this order).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Flow {
    Next,
    UnconditionalBranch,
    IndirectBranch,
    ConditionalBranch,
    Return,
    Call,
    IndirectCall,
    Interrupt,
    XbeginXabortXend,
    Exception,
}

/// One decoded instruction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Insn {
    /// Length in bytes (1 to 15).
    pub len: u8,
    pub flow: Flow,
    /// A far transfer: far `jmp` and `call`, `retf`, `iret`, `syscall`,
    /// `sysret`, `sysenter` and `sysexit`.
    pub far: bool,
    /// The target of a near relative `jmp`, `jcc` or `call`, wrapped to the
    /// instruction pointer's width; 0 for any other instruction.
    pub target: u64,
}

/// The flow classes in the order of the Vesper tables' outcome words.
#[cfg(vesper_port)]
const FLOWS: [Flow; 10] = [
    Flow::Next,
    Flow::UnconditionalBranch,
    Flow::IndirectBranch,
    Flow::ConditionalBranch,
    Flow::Return,
    Flow::Call,
    Flow::IndirectCall,
    Flow::Interrupt,
    Flow::XbeginXabortXend,
    Flow::Exception,
];

/// Decode the instruction at the start of `bytes`, executing at `ip`, in
/// `bitness`-bit mode (16, 32 or 64). `None` when the bytes do not decode.
#[cfg(vesper_port)]
pub(crate) fn decode(bitness: u32, bytes: &[u8], ip: u64) -> Option<Insn> {
    /// Words of the Vesper result: length, flow class, far flag, target.
    const RESULT_LEN: usize = 0;
    const RESULT_FLOW: usize = 1;
    const RESULT_FAR: usize = 2;
    const RESULT_TARGET: usize = 3;
    const RESULT_WORDS: usize = 4;
    let mut w = [0u64; RESULT_WORDS];
    if crate::port::vesper::x86_decode(bytes, u64::from(bitness), ip, &mut w) == 0 {
        return None;
    }
    Some(Insn {
        len: w[RESULT_LEN] as u8,
        flow: FLOWS[w[RESULT_FLOW] as usize],
        far: w[RESULT_FAR] != 0,
        target: w[RESULT_TARGET],
    })
}

/// Decode with the reference (the seed copy of the crate).
#[cfg(not(vesper_port))]
pub(crate) fn decode(bitness: u32, bytes: &[u8], ip: u64) -> Option<Insn> {
    decode_reference(bitness, bytes, ip)
}

/// The `iced-x86` decoder: the reference of the Vesper port.
#[cfg(any(not(vesper_port), test))]
pub(crate) fn decode_reference(bitness: u32, bytes: &[u8], ip: u64) -> Option<Insn> {
    use iced_x86::{Decoder, DecoderOptions, FlowControl, Mnemonic};
    let mut decoder = Decoder::with_ip(bitness, bytes, ip, DecoderOptions::NONE);
    let insn = decoder.decode();
    if insn.is_invalid() {
        return None;
    }
    let far = insn.is_jmp_far()
        || insn.is_call_far()
        || insn.is_jmp_far_indirect()
        || insn.is_call_far_indirect()
        || matches!(
            insn.mnemonic(),
            Mnemonic::Retf
                | Mnemonic::Iret
                | Mnemonic::Iretd
                | Mnemonic::Iretq
                | Mnemonic::Syscall
                | Mnemonic::Sysret
                | Mnemonic::Sysretq
                | Mnemonic::Sysenter
                | Mnemonic::Sysexit
                | Mnemonic::Sysexitq
        );
    let flow = match insn.flow_control() {
        FlowControl::Next => Flow::Next,
        FlowControl::UnconditionalBranch => Flow::UnconditionalBranch,
        FlowControl::IndirectBranch => Flow::IndirectBranch,
        FlowControl::ConditionalBranch => Flow::ConditionalBranch,
        FlowControl::Return => Flow::Return,
        FlowControl::Call => Flow::Call,
        FlowControl::IndirectCall => Flow::IndirectCall,
        FlowControl::Interrupt => Flow::Interrupt,
        FlowControl::XbeginXabortXend => Flow::XbeginXabortXend,
        FlowControl::Exception => Flow::Exception,
    };
    let near = !far
        && matches!(
            flow,
            Flow::UnconditionalBranch | Flow::Call | Flow::ConditionalBranch
        );
    Some(Insn {
        len: insn.len() as u8,
        flow,
        far,
        target: if near { insn.near_branch_target() } else { 0 },
    })
}
