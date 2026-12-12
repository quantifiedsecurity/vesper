//! Register unwinding of parked fibers through DWARF CFI (§12, §31).
//!
//! The saved switch frame ([`RegisterFrame`]) gives the callee-saved
//! registers, stack pointer and resume address of the parking function. The
//! frames *below* it, the functions that called the parking function, are
//! recovered here by executing their DWARF call-frame information with
//! `gimli`: each step computes the frame's canonical frame address (CFA)
//! and the caller's callee-saved registers and return address from the
//! stack bytes.
//!
//! * CFI comes from a [`CfiTable`]: `.eh_frame` bytes with each function's
//!   address range and name.
//! * Memory comes from a [`StackImage`] (a live parked fiber's or one decoded
//!   from a [`crate::FiberImage`]); reading outside it stops the walk with
//!   a typed reason instead of touching memory.
//! * Frame 0 is the parking function itself:
//!   [`crate::fiber::vesper_fiber_park`] has no frame (it tail-jumps into the
//!   switch), so the switch frame's return address is the park call site.
//!
//! The walk ends at the first return address that no CFI covers (normally
//! the host's `fiber_main`), at a zero return address or at the frame limit.
//! [`CfiTable::with_host`] adds the current executable's unwind metadata.
//! [`crate::Fiber::capture_scheduler`] and [`crate::Parked::backtrace`] also
//! follow the switch back to the scheduler that last resumed the fiber.
//! Only the saved ABI portions of vector registers are recoverable.
use crate::abi::WORD_BYTES;
use crate::image::{FrameAbi, RegisterFrame, StackImage};
use crate::switch::SWITCH_FRAME_BYTES;
use gimli::{BaseAddresses, CfaRule, EhFrame, LittleEndian, Register, RegisterRule, UnwindSection};
use std::fmt;
use std::sync::Arc;

pub(crate) mod capture;
mod host;
pub(crate) use capture::capture_on_park;

/// One function with CFI.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CfiFunction {
    pub name: String,
    pub start: u64,
    pub len: u64,
}

/// `.eh_frame` for a set of generated functions. See the module docs.
#[derive(Clone, Default)]
pub struct CfiTable {
    eh_frame: Vec<u8>,
    functions: Vec<CfiFunction>,
    host: Option<Arc<host::Host>>,
}

impl fmt::Debug for CfiTable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CfiTable")
            .field("eh_frame_bytes", &self.eh_frame.len())
            .field("functions", &self.functions)
            .field("host", &self.host.is_some())
            .finish()
    }
}

/// Why a [`CfiTable`] could not be built.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CfiError {
    /// The ISA has no System V CIE (not x86_64 or AArch64).
    NoCie,
    /// A function's unwind information is not of the System V kind.
    NotSystemV(String),
    /// Overlapping or empty function ranges.
    BadRange(String),
    Write(String),
    Host(String),
}

impl fmt::Display for CfiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "cfi table: {self:?}")
    }
}
impl std::error::Error for CfiError {}

impl CfiTable {
    /// Load `.eh_frame` with absolute FDE addresses and validate that the
    /// named function ranges are nonempty, representable and disjoint.
    pub fn from_eh_frame(
        eh_frame: Vec<u8>,
        mut functions: Vec<CfiFunction>,
    ) -> Result<Self, CfiError> {
        for f in &functions {
            if f.len == 0 || f.start.checked_add(f.len).is_none() {
                return Err(CfiError::BadRange(f.name.clone()));
            }
        }
        functions.sort_by_key(|f| f.start);
        for w in functions.windows(2) {
            if w[0].start + w[0].len > w[1].start {
                return Err(CfiError::BadRange(w[1].name.clone()));
            }
        }
        Ok(Self {
            eh_frame,
            functions,
            host: None,
        })
    }
    /// Include unwind information from this process's main executable.
    /// Generated ranges take precedence. Only walk images of this process.
    pub fn with_host(mut self) -> Result<Self, CfiError> {
        self.host = Some(Arc::new(host::Host::load().map_err(CfiError::Host)?));
        Ok(self)
    }
    /// The raw `.eh_frame` bytes (absolute FDE addresses).
    pub fn eh_frame(&self) -> &[u8] {
        &self.eh_frame
    }
    pub fn functions(&self) -> &[CfiFunction] {
        &self.functions
    }
    /// The function whose code contains `pc`.
    pub fn function_at(&self, pc: u64) -> Option<&CfiFunction> {
        let i = self.functions.partition_point(|f| f.start <= pc);
        let f = self.functions.get(i.checked_sub(1)?)?;
        (pc < f.start + f.len).then_some(f)
    }
}

/// One recovered frame, innermost first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnwoundFrame {
    /// The return address this frame resumes at (frame 0: the park call
    /// site).
    pub pc: u64,
    /// The stack pointer while this frame runs that call (the callee's
    /// CFA).
    pub sp: u64,
    /// This frame's own CFA, the stack pointer of its caller.
    pub cfa: u64,
    pub function: String,
    /// Callee-saved general-purpose registers as this frame sees them, in
    /// ABI order (rbp/x29 included). A register is listed only if its value
    /// is known.
    pub registers: Vec<(&'static str, u64)>,
    /// Low 64 bits of d8–d15 or all 128 bits of xmm6–xmm15.
    pub vector: Vec<(&'static str, u128)>,
}

impl UnwoundFrame {
    pub fn get_vector(&self, name: &str) -> Option<u128> {
        self.vector
            .iter()
            .find(|(n, _)| *n == name)
            .map(|(_, v)| *v)
    }
    pub fn get(&self, name: &str) -> Option<u64> {
        self.registers
            .iter()
            .find(|(n, _)| *n == name)
            .map(|(_, v)| *v)
    }
}

/// Why a walk ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stop {
    /// The next return address is not covered by the table (for example the
    /// host function that called the generated entry).
    NoCfi { pc: u64 },
    /// A zero return address (the base of a fiber stack).
    End,
    /// `max_frames` frames were recovered.
    FrameLimit,
}

/// A walk that could not proceed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UnwindError {
    /// The register frame does not belong to this host's ABI.
    WrongAbi(FrameAbi),
    /// The stack image is shorter than a switch frame.
    Truncated,
    /// A CFI rule needed memory outside the stack image.
    Unreadable { frame: usize, address: u64 },
    /// An unsupported CFI rule, or a CFA register with no known value.
    Unsupported { frame: usize, detail: String },
    /// The CFA did not move toward the stack top, or left the stack.
    BadCfa { frame: usize, cfa: u64 },
    /// Malformed CFI.
    Cfi { frame: usize, detail: String },
}

impl fmt::Display for UnwindError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "unwind: {self:?}")
    }
}
impl std::error::Error for UnwindError {}

/// A recovered call chain.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Backtrace {
    pub frames: Vec<UnwoundFrame>,
    pub stop: Stop,
    /// Frame 0's callee-saved vector registers, from the switch frame.
    pub vector: Vec<(&'static str, u128)>,
}

impl Backtrace {
    /// Function names, innermost first.
    pub fn functions(&self) -> Vec<&str> {
        self.frames.iter().map(|f| f.function.as_str()).collect()
    }
}

/// DWARF numbers and names of the host ABI's callee-saved general registers
/// and of the stack pointer and return-address column.
struct Arch {
    callee_saved: &'static [(u16, &'static str)],
    sp: u16,
    ra: u16,
}

#[cfg(all(target_arch = "x86_64", not(windows)))]
const ARCH: Arch = Arch {
    callee_saved: &[
        (gimli::X86_64::RBX.0, "rbx"),
        (gimli::X86_64::RBP.0, "rbp"),
        (gimli::X86_64::R12.0, "r12"),
        (gimli::X86_64::R13.0, "r13"),
        (gimli::X86_64::R14.0, "r14"),
        (gimli::X86_64::R15.0, "r15"),
    ],
    sp: gimli::X86_64::RSP.0,
    ra: gimli::X86_64::RA.0,
};
#[cfg(all(target_arch = "x86_64", windows))]
const ARCH: Arch = Arch {
    callee_saved: &[
        (gimli::X86_64::RBX.0, "rbx"),
        (gimli::X86_64::RBP.0, "rbp"),
        (gimli::X86_64::RSI.0, "rsi"),
        (gimli::X86_64::RDI.0, "rdi"),
        (gimli::X86_64::R12.0, "r12"),
        (gimli::X86_64::R13.0, "r13"),
        (gimli::X86_64::R14.0, "r14"),
        (gimli::X86_64::R15.0, "r15"),
    ],
    sp: gimli::X86_64::RSP.0,
    ra: gimli::X86_64::RA.0,
};
#[cfg(target_arch = "aarch64")]
const ARCH: Arch = AARCH64;
#[cfg(any(test, target_arch = "aarch64"))]
const AARCH64: Arch = Arch {
    callee_saved: &[
        (gimli::AArch64::X19.0, "x19"),
        (gimli::AArch64::X20.0, "x20"),
        (gimli::AArch64::X21.0, "x21"),
        (gimli::AArch64::X22.0, "x22"),
        (gimli::AArch64::X23.0, "x23"),
        (gimli::AArch64::X24.0, "x24"),
        (gimli::AArch64::X25.0, "x25"),
        (gimli::AArch64::X26.0, "x26"),
        (gimli::AArch64::X27.0, "x27"),
        (gimli::AArch64::X28.0, "x28"),
        (gimli::AArch64::X29.0, "x29"),
    ],
    sp: gimli::AArch64::SP.0,
    ra: gimli::AArch64::X30.0,
};

#[cfg(target_arch = "aarch64")]
const VECTOR: &[(u16, &str)] = ARM_VECTOR;
#[cfg(any(test, target_arch = "aarch64"))]
const ARM_VECTOR: &[(u16, &str)] = &[
    (gimli::AArch64::V8.0, "d8"),
    (gimli::AArch64::V9.0, "d9"),
    (gimli::AArch64::V10.0, "d10"),
    (gimli::AArch64::V11.0, "d11"),
    (gimli::AArch64::V12.0, "d12"),
    (gimli::AArch64::V13.0, "d13"),
    (gimli::AArch64::V14.0, "d14"),
    (gimli::AArch64::V15.0, "d15"),
];
#[cfg(windows)]
const VECTOR: &[(u16, &str)] = &[
    (gimli::X86_64::XMM6.0, "xmm6"),
    (gimli::X86_64::XMM7.0, "xmm7"),
    (gimli::X86_64::XMM8.0, "xmm8"),
    (gimli::X86_64::XMM9.0, "xmm9"),
    (gimli::X86_64::XMM10.0, "xmm10"),
    (gimli::X86_64::XMM11.0, "xmm11"),
    (gimli::X86_64::XMM12.0, "xmm12"),
    (gimli::X86_64::XMM13.0, "xmm13"),
    (gimli::X86_64::XMM14.0, "xmm14"),
    (gimli::X86_64::XMM15.0, "xmm15"),
];
#[cfg(all(target_arch = "x86_64", not(windows)))]
const VECTOR: &[(u16, &str)] = &[];
const VECTOR_BYTES: usize = if cfg!(windows) {
    crate::image::XMM_BYTES
} else {
    WORD_BYTES
};
const EXPRESSION_STEPS: u32 = 256;

type Regs = std::collections::BTreeMap<u16, u128>;
type Eh<'a> = EhFrame<gimli::EndianSlice<'a, LittleEndian>>;

struct Cursor<'a> {
    stack: &'a StackImage,
    index: usize,
    sp: u64,
    pc: u64,
    regs: Regs,
}

struct Caller {
    cfa: u64,
    pc: u64,
    regs: Regs,
}

impl<'a> Cursor<'a> {
    fn new(
        stack: &'a StackImage,
        frame: &RegisterFrame,
        index: usize,
    ) -> Result<Self, UnwindError> {
        if frame.abi != FrameAbi::HOST {
            return Err(UnwindError::WrongAbi(frame.abi));
        }
        let sp = stack
            .saved_sp
            .checked_add(SWITCH_FRAME_BYTES as u64)
            .ok_or(UnwindError::Truncated)?;
        if stack.bytes.len() < SWITCH_FRAME_BYTES || sp > stack.top {
            return Err(UnwindError::Truncated);
        }
        let mut regs: Regs = ARCH
            .callee_saved
            .iter()
            .filter_map(|(n, name)| frame.get(name).map(|v| (*n, u128::from(v))))
            .collect();
        for &(n, name) in VECTOR {
            if let Some((_, value)) = frame.vector.iter().find(|(key, _)| *key == name) {
                regs.insert(n, *value);
            }
        }
        Ok(Self {
            stack,
            index,
            sp,
            pc: frame.return_address,
            regs,
        })
    }

    fn value(&self, r: Register) -> Option<u128> {
        if r.0 == ARCH.sp {
            Some(self.sp.into())
        } else {
            self.regs.get(&r.0).copied()
        }
    }

    fn scalar(&self, r: Register) -> Result<u64, UnwindError> {
        self.value(r)
            .and_then(|v| v.try_into().ok())
            .ok_or_else(|| self.unsupported(format!("unknown scalar register {}", r.0)))
    }

    fn read(&self, address: u64, width: usize) -> Result<u128, UnwindError> {
        let bad = UnwindError::Unreadable {
            frame: self.index,
            address,
        };
        let Some(start) = address.checked_sub(self.stack.saved_sp) else {
            return Err(bad);
        };
        if width == 0
            || width > size_of::<u128>()
            || address
                .checked_add(width as u64)
                .is_none_or(|end| end > self.stack.top)
        {
            return Err(bad);
        }
        let Some(bytes) = self.stack.bytes.get(start as usize..start as usize + width) else {
            return Err(bad);
        };
        let mut value = [0; size_of::<u128>()];
        value[..width].copy_from_slice(bytes);
        Ok(u128::from_le_bytes(value))
    }

    fn unsupported(&self, detail: impl Into<String>) -> UnwindError {
        UnwindError::Unsupported {
            frame: self.index,
            detail: detail.into(),
        }
    }
    fn error(&self, e: gimli::Error) -> UnwindError {
        UnwindError::Cfi {
            frame: self.index,
            detail: e.to_string(),
        }
    }

    // Resolve a single DWARF location. No access to live process memory,
    // including for DW_OP_deref. Bound back edges in untrusted expressions.
    fn expression(
        &self,
        eh: &Eh<'_>,
        encoding: gimli::Encoding,
        expr: gimli::UnwindExpression<usize>,
        cfa: Option<u64>,
        load: Option<usize>,
    ) -> Result<u128, UnwindError> {
        use gimli::{EvaluationResult as Eval, Location, Value};
        let mut eval = expr
            .get(eh)
            .map_err(|e| self.error(e))?
            .evaluation(encoding);
        eval.set_max_iterations(EXPRESSION_STEPS);
        if let Some(cfa) = cfa {
            eval.set_initial_value(cfa);
        }
        let mut status = eval.evaluate().map_err(|e| self.error(e))?;
        loop {
            status = match status {
                Eval::Complete => break,
                Eval::RequiresRegister { register, .. } => {
                    eval.resume_with_register(Value::Generic(self.scalar(register)?))
                }
                Eval::RequiresMemory {
                    address,
                    size,
                    space: None,
                    ..
                } => eval.resume_with_memory(Value::Generic(
                    self.read(address, usize::from(size))? as u64,
                )),
                Eval::RequiresCallFrameCfa => eval.resume_with_call_frame_cfa(
                    cfa.ok_or_else(|| self.unsupported("recursive CFA expression"))?,
                ),
                _ => return Err(self.unsupported("unsupported expression input")),
            }
            .map_err(|e| self.error(e))?;
        }
        let [piece] = eval.as_result() else {
            return Err(self.unsupported("composite location"));
        };
        match piece.location {
            Location::Address { address } => match load {
                Some(width) => self.read(address, width),
                None => Ok(address.into()),
            },
            Location::Register { register } => self
                .value(register)
                .ok_or_else(|| self.unsupported("unknown expression register")),
            Location::Value { value } => value
                .to_u64(u64::MAX)
                .map(u128::from)
                .map_err(|e| self.error(e)),
            _ => Err(self.unsupported("unsupported expression location")),
        }
    }

    fn dwarf(
        &self,
        eh: &Eh<'_>,
        encoding: gimli::Encoding,
        row: &gimli::UnwindTableRow<usize>,
    ) -> Result<Caller, UnwindError> {
        let cfa = match row.cfa() {
            CfaRule::RegisterAndOffset { register, offset } => {
                self.scalar(*register)?.wrapping_add_signed(*offset)
            }
            CfaRule::Expression(expr) => self.expression(eh, encoding, *expr, None, None)? as u64,
        };
        self.check_cfa(cfa)?;
        let recover = |n: u16, width: usize| -> Result<Option<u128>, UnwindError> {
            let r = Register(n);
            let v = match row.register(r) {
                RegisterRule::Undefined if n == ARCH.ra => None,
                RegisterRule::SameValue | RegisterRule::Undefined => self.value(r),
                RegisterRule::Offset(o) => Some(self.read(cfa.wrapping_add_signed(o), width)?),
                RegisterRule::ValOffset(o) => Some(cfa.wrapping_add_signed(o).into()),
                RegisterRule::Register(other) => self.value(other),
                RegisterRule::Constant(v) => Some(v.into()),
                RegisterRule::Expression(expr) => {
                    Some(self.expression(eh, encoding, expr, Some(cfa), Some(width))?)
                }
                RegisterRule::ValExpression(expr) => {
                    Some(self.expression(eh, encoding, expr, Some(cfa), None)?)
                }
                other => return Err(self.unsupported(format!("register {n} rule {other:?}"))),
            };
            Ok(v.map(|x| {
                if width == WORD_BYTES {
                    u128::from(x as u64)
                } else {
                    x
                }
            }))
        };
        let mut regs = Regs::new();
        for (set, width) in [(ARCH.callee_saved, WORD_BYTES), (VECTOR, VECTOR_BYTES)] {
            for &(n, _) in set {
                if let Some(value) = recover(n, width)? {
                    regs.insert(n, value);
                }
            }
        }
        let pc = recover(ARCH.ra, WORD_BYTES)?.unwrap_or_default() as u64;
        Ok(Caller { cfa, pc, regs })
    }

    fn check_cfa(&self, cfa: u64) -> Result<(), UnwindError> {
        if cfa <= self.sp || cfa > self.stack.top {
            return Err(UnwindError::BadCfa {
                frame: self.index,
                cfa,
            });
        }
        Ok(())
    }

    fn frame(&self, function: String, cfa: u64) -> UnwoundFrame {
        UnwoundFrame {
            pc: self.pc,
            sp: self.sp,
            cfa,
            function,
            registers: ARCH
                .callee_saved
                .iter()
                .filter_map(|(n, name)| self.regs.get(n).map(|v| (*name, *v as u64)))
                .collect(),
            vector: VECTOR
                .iter()
                .filter_map(|(n, name)| self.regs.get(n).map(|v| (*name, *v)))
                .collect(),
        }
    }
}

/// Walk a parked stack. A generated-only table still stops at the first
/// unknown address. Use `with_host` to opt into host frames.
pub fn unwind(
    stack: &StackImage,
    frame: &RegisterFrame,
    cfi: &CfiTable,
    max_frames: usize,
) -> Result<Backtrace, UnwindError> {
    walk(stack, frame, cfi, max_frames, None)
}

pub(crate) fn walk(
    stack: &StackImage,
    frame: &RegisterFrame,
    cfi: &CfiTable,
    max_frames: usize,
    mut scheduler: Option<&StackImage>,
) -> Result<Backtrace, UnwindError> {
    let mut cursor = Cursor::new(stack, frame, 0)?;
    let mut ctx = gimli::UnwindContext::new();
    let mut frames = Vec::new();
    let stop = loop {
        if cursor.pc == 0 {
            break Stop::End;
        }
        if frames.len() == max_frames {
            break Stop::FrameLimit;
        }
        let pc = cursor.pc;
        let address = pc - 1;
        let (function, next) = if let Some(function) = cfi.function_at(address) {
            let eh = EhFrame::new(&cfi.eh_frame, LittleEndian);
            let bases = BaseAddresses::default().set_eh_frame(cfi.eh_frame.as_ptr() as u64);
            let fde = eh
                .fde_for_address(&bases, address, EhFrame::cie_from_offset)
                .map_err(|e| cursor.error(e))?;
            let row = fde
                .unwind_info_for_address(&eh, &bases, &mut ctx, address)
                .map_err(|e| cursor.error(e))?;
            (
                function.name.clone(),
                cursor.dwarf(&eh, fde.cie().encoding(), row)?,
            )
        } else if let Some(host) = &cfi.host {
            if pc == crate::switch::vesper_fiber_start_return as *const () as u64 {
                // Only this exact trampoline return site connects the stacks.
                // The scheduler SP in a parked context is already stale.
                let Some(saved) = scheduler.take() else {
                    break Stop::End;
                };
                let registers = saved.register_frame().ok_or(UnwindError::Truncated)?;
                cursor = Cursor::new(saved, &registers, frames.len())?;
                continue;
            }
            let Some(step) = host.step(&cursor, address, &mut ctx)? else {
                break Stop::NoCfi { pc };
            };
            step
        } else {
            break Stop::NoCfi { pc };
        };
        cursor.check_cfa(next.cfa)?;
        frames.push(cursor.frame(function, next.cfa));
        cursor.index += 1;
        cursor.regs = next.regs;
        cursor.sp = next.cfa;
        cursor.pc = next.pc;
    };
    Ok(Backtrace {
        frames,
        stop,
        vector: frame.vector.clone(),
    })
}
