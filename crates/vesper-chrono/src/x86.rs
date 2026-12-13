//! The x86 instruction decoder `ipt_flow` walks code images with.
//!
//! It answers what the flow reconstructor needs of a disassembler: whether
//! the bytes at an address decode, the instruction's length, its flow-control
//! class, whether it is a far transfer and the target of a near relative
//! branch. The Vesper port and the bootstrap reader share the immutable
//! decision tables in vesper/src/x86_tables.ves.

/// The flow-control class in table order.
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

#[cfg(any(not(vesper_port), test))]
#[path = "x86_seed.rs"]
mod seed;

#[cfg(not(vesper_port))]
pub(crate) use seed::decode_reference as decode;
#[cfg(all(vesper_port, test))]
pub(crate) use seed::decode_reference;
