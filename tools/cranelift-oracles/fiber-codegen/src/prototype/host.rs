use super::*;
use vesper_fiber_abi::{
    fiber,
    unwind::{CfiError, CfiFunction, CfiTable},
};

/// JIT-compiled prototype for the host. Dropping this handle does not free the
/// machine code while any fiber created from it is alive.
pub struct JitPrototype {
    code: Rc<vesper_native_link::Executable>,
    pulse_read: fiber::EntryFn,
    nested: fiber::EntryFn,
    stale_base: fiber::EntryFn,
    cancel_repark: fiber::EntryFn,
    deep: fiber::EntryFn,
    cfi: CfiTable,
    clif: String,
}

impl JitPrototype {
    pub fn new(opt: OptLevel) -> Result<Self, String> {
        let isa = cranelift_native::builder()
            .map_err(str::to_string)?
            .finish(flags_with(false, opt, true)?)
            .map_err(|e| e.to_string())?;
        let imports = std::collections::HashMap::from([(
            clif::PARK_SYMBOL.to_owned(),
            fiber::vesper_fiber_park as *const u8,
        )]);
        let mut module = vesper_cranelift_sys::host_jit::HostModule::new(isa.clone());
        let mut defined = vec![];
        let (ids, mut clif) = define_recording(&mut module, Linkage::Local, &mut defined)?;
        let (deep, deep_clif) = define_deep(&mut module, Linkage::Local, &mut defined)?;
        clif.push_str(&deep_clif);
        let image = module.link(&imports)?;
        let mut functions = vec![];
        for f in defined {
            if let Some(unwind) = f.unwind {
                let start = image.function(f.id.as_u32() as usize)? as u64;
                functions.push((f.name.to_string(), start, f.size, unwind));
            }
        }
        let cfi = build_cfi(isa.as_ref(), functions).map_err(|e| e.to_string())?;
        // SAFETY: both functions were defined with `entry_signature`.
        let entry = |id: FuncId| -> Result<fiber::EntryFn, String> {
            let pointer = image.function(id.as_u32() as usize)?;
            Ok(unsafe { std::mem::transmute::<*const u8, fiber::EntryFn>(pointer) })
        };
        let (pulse_read, nested, stale_base, cancel_repark, deep) = (
            entry(ids.pulse_read)?,
            entry(ids.nested)?,
            entry(ids.stale_base)?,
            entry(ids.cancel_repark)?,
            entry(deep)?,
        );
        Ok(Self {
            code: Rc::new(image),
            pulse_read,
            nested,
            stale_base,
            cancel_repark,
            deep,
            cfi,
            clif,
        })
    }
    /// DWARF CFI of every generated function, at its final address (see
    /// [`vesper_fiber_abi::unwind`]).
    pub fn cfi(&self) -> &CfiTable {
        &self.cfi
    }
    /// Spawn the deep-call fixture ([`DEEP_ENTRY_SYMBOL`]; Async at depth
    /// 1, the `pulse_read` evidence shape).
    pub fn spawn_deep(
        &self,
        arg: u64,
        evidence: Rc<EvidenceVector>,
    ) -> std::io::Result<fiber::Fiber> {
        self.spawn_deep_with(
            arg,
            evidence,
            fiber::FiberConfig {
                data_bytes: DEEP_DATA_BYTES,
                ..Default::default()
            },
        )
    }
    /// [`Self::spawn_deep`] with a caller-chosen configuration
    /// (`config.data_bytes` at least [`DEEP_DATA_BYTES`]).
    pub fn spawn_deep_with(
        &self,
        arg: u64,
        evidence: Rc<EvidenceVector>,
        config: fiber::FiberConfig,
    ) -> std::io::Result<fiber::Fiber> {
        if config.data_bytes < DEEP_DATA_BYTES {
            return Err(std::io::Error::other("deep fixture data frame is 64 bytes"));
        }
        self.spawn(self.deep, PULSE_READ_EVIDENCE, arg, evidence, config)
    }
    pub fn clif(&self) -> &str {
        &self.clif
    }
    /// Observe whether the machine code is still mapped.
    pub fn code_liveness(&self) -> std::rc::Weak<dyn std::any::Any> {
        let strong: Rc<dyn std::any::Any> = self.code.clone();
        Rc::downgrade(&strong)
    }
    pub fn pulse_read_entry(&self) -> fiber::EntryFn {
        self.pulse_read
    }
    pub fn nested_entry(&self) -> fiber::EntryFn {
        self.nested
    }
    /// The owner of this prototype's machine code (what fibers share).
    pub fn code(&self) -> Rc<dyn std::any::Any> {
        self.code.clone()
    }
    /// [`Self::spawn_pulse_read`] with a caller-chosen configuration (for
    /// example a fixed stack base); `config.data_bytes` must be at least
    /// [`DATA_BYTES`].
    pub fn spawn_pulse_read_with(
        &self,
        arg: u64,
        evidence: Rc<EvidenceVector>,
        config: fiber::FiberConfig,
    ) -> std::io::Result<fiber::Fiber> {
        self.spawn(self.pulse_read, PULSE_READ_EVIDENCE, arg, evidence, config)
    }
    /// [`Self::spawn_nested`] with a caller-chosen configuration.
    pub fn spawn_nested_with(
        &self,
        arg: u64,
        evidence: Rc<EvidenceVector>,
        config: fiber::FiberConfig,
    ) -> std::io::Result<fiber::Fiber> {
        self.spawn(self.nested, NESTED_EVIDENCE, arg, evidence, config)
    }
    fn spawn(
        &self,
        entry: fiber::EntryFn,
        requirements: Requirements,
        arg: u64,
        evidence: Rc<EvidenceVector>,
        config: fiber::FiberConfig,
    ) -> std::io::Result<fiber::Fiber> {
        requirements
            .check(&evidence)
            .map_err(std::io::Error::other)?;
        if config.data_bytes < DATA_BYTES {
            return Err(std::io::Error::other("prototype data frame is 48 bytes"));
        }
        // SAFETY: entry is code owned by `self.code`, defined with the ABI
        // entry signature; evidence depths were checked above.
        unsafe { fiber::Fiber::new(entry, arg, evidence, self.code.clone(), config) }
    }
    pub fn spawn_pulse_read(
        &self,
        arg: u64,
        evidence: Rc<EvidenceVector>,
    ) -> std::io::Result<fiber::Fiber> {
        self.spawn(
            self.pulse_read,
            PULSE_READ_EVIDENCE,
            arg,
            evidence,
            fiber::FiberConfig {
                data_bytes: DATA_BYTES,
                ..Default::default()
            },
        )
    }
    /// Spawn the deliberately invalid stale-base fixture (Async at depth 1).
    pub fn spawn_stale_base(&self, evidence: Rc<EvidenceVector>) -> std::io::Result<fiber::Fiber> {
        self.spawn(
            self.stale_base,
            PULSE_READ_EVIDENCE,
            0,
            evidence,
            fiber::FiberConfig {
                data_bytes: DATA_BYTES,
                ..Default::default()
            },
        )
    }
    /// Spawn the lifecycle fixture whose cancellation edge parks again
    /// (Async at depth 1; uses the `pulse_read` evidence shape).
    pub fn spawn_cancel_repark(
        &self,
        evidence: Rc<EvidenceVector>,
    ) -> std::io::Result<fiber::Fiber> {
        self.spawn(
            self.cancel_repark,
            PULSE_READ_EVIDENCE,
            0,
            evidence,
            fiber::FiberConfig {
                data_bytes: DATA_BYTES,
                ..Default::default()
            },
        )
    }
    pub fn spawn_nested(
        &self,
        arg: u64,
        evidence: Rc<EvidenceVector>,
    ) -> std::io::Result<fiber::Fiber> {
        self.spawn(
            self.nested,
            NESTED_EVIDENCE,
            arg,
            evidence,
            fiber::FiberConfig {
                data_bytes: DATA_BYTES,
                ..Default::default()
            },
        )
    }
}

fn build_cfi(
    isa: &dyn TargetIsa,
    functions: Vec<(String, u64, u64, UnwindInfo)>,
) -> Result<CfiTable, CfiError> {
    // Cranelift emits System V CFI even for the Windows calling convention.
    let cie = isa.create_systemv_cie().ok_or(CfiError::NoCie)?;
    let mut table = gimli::write::FrameTable::default();
    let cie = table.add_cie(cie);
    let mut ranges = Vec::with_capacity(functions.len());
    for (name, start, len, info) in functions {
        let UnwindInfo::SystemV(info) = info else {
            return Err(CfiError::NotSystemV(name));
        };
        table.add_fde(cie, info.to_fde(gimli::write::Address::Constant(start)));
        ranges.push(CfiFunction { name, start, len });
    }
    let mut eh = gimli::write::EhFrame(gimli::write::EndianVec::new(gimli::LittleEndian));
    table
        .write_eh_frame(&mut eh)
        .map_err(|e| CfiError::Write(e.to_string()))?;
    // A zero-length record terminates the frame table.
    let mut bytes = eh.0.into_vec();
    bytes.extend_from_slice(&0u32.to_le_bytes());
    CfiTable::from_eh_frame(bytes, ranges)
}
