//! A finite scalar kernel the shipped `vesper` compiled, loaded into this
//! process (#2670, part of #1397).
//!
//! `vesper bench` measures native code in its own process, so it cannot ask
//! the compiler to run each call. Instead `vesper tool-facts bench` hands back
//! the kernel's native batch as machine code and relocations
//! (`native::batch::compile_code` in the root package), and this module
//! links those functions in one executable mapping. All relocation offsets
//! and function IDs refer to the compiler's batch.
use serde::Deserialize;
use serde_json::Value as Json;
use std::fmt;
use vesper_native_link::{Declaration, Executable, Function};

const MAX_RUNS: u64 = 1_000_000;
/// What one entry returns, as the compiler encoded it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ResultKind {
    Signed(u32),
    Unsigned(u32),
    F64,
    F32,
    Bool,
    Unit,
}

/// The result of one kernel call, displayed as the compiler's evaluator
/// displays the same value.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Scalar {
    Int(i64),
    UInt(u64),
    Float(f64),
    Float32(f32),
    Bool(bool),
    Unit,
}

impl fmt::Display for Scalar {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Int(v) => write!(f, "{v}"),
            Self::UInt(v) => write!(f, "{v}"),
            Self::Float(v) => write!(f, "{v}"),
            Self::Float32(v) => write!(f, "{v}"),
            Self::Bool(v) => write!(f, "{v}"),
            Self::Unit => write!(f, "()"),
        }
    }
}

/// The batch statistics the bench report carries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KernelStats {
    pub module_count: u64,
    pub compilation_count: u64,
    pub defined_functions: u64,
    pub entry_count: u64,
    pub runs: u64,
    pub max_entry_work: u64,
}

/// A loaded kernel. Code pointers never escape this owner; calls borrow it
/// exclusively, and dropping it frees its one module after every call has
/// returned.
pub struct NativeKernel {
    _image: Executable,
    code: *const u8,
    result: ResultKind,
    stats: KernelStats,
    _single_thread: std::marker::PhantomData<std::rc::Rc<()>>,
}

fn malformed(what: &str) -> String {
    format!("the compiler's native batch is malformed ({what}); use a matching vesper")
}

fn u64_field(value: &Json, name: &str) -> Result<u64, String> {
    value[name].as_u64().ok_or_else(|| malformed(name))
}

fn result_kind(value: &Json) -> Result<ResultKind, String> {
    let bits = |field: &str| {
        value[field]
            .as_u64()
            .and_then(|b| u32::try_from(b).ok())
            .filter(|b| matches!(b, 8 | 16 | 32 | 64))
            .ok_or_else(|| malformed("result"))
    };
    if value.get("signed").is_some() {
        return Ok(ResultKind::Signed(bits("signed")?));
    }
    if value.get("unsigned").is_some() {
        return Ok(ResultKind::Unsigned(bits("unsigned")?));
    }
    match value.as_str() {
        Some("f64") => Ok(ResultKind::F64),
        Some("f32") => Ok(ResultKind::F32),
        Some("bool") => Ok(ResultKind::Bool),
        Some("unit") => Ok(ResultKind::Unit),
        _ => Err(malformed("result")),
    }
}

#[derive(Deserialize)]
struct Entry {
    name: String,
    func_id: usize,
    result: Json,
}

#[derive(Deserialize)]
struct Batch {
    declarations: Vec<Declaration>,
    functions: Vec<Function>,
    entries: Vec<Entry>,
}

impl NativeKernel {
    /// Link the compiler's native batch and resolve the named entry.
    ///
    /// # Safety
    /// The batch must come from the trusted compiler for the current host.
    /// It supplies machine code and the signature used to call it.
    pub unsafe fn load(batch: &Json, entry: &str) -> Result<Self, String> {
        let module = Batch::deserialize(batch).map_err(|e| malformed(&e.to_string()))?;
        let image = Executable::link(&module.declarations, &module.functions)?;
        let entry = module
            .entries
            .iter()
            .find(|e| e.name == entry)
            .ok_or("unknown native batch entry")?;
        let code = image.function(entry.func_id)?;
        let result = result_kind(&entry.result)?;
        let stats = &batch["stats"];
        let stats = KernelStats {
            module_count: u64_field(stats, "modules")?,
            compilation_count: u64_field(stats, "compilations")?,
            defined_functions: u64_field(stats, "defined_functions")?,
            entry_count: u64_field(stats, "entries")?,
            runs: 0,
            max_entry_work: u64_field(stats, "max_entry_work")?,
        };
        Ok(Self {
            _image: image,
            code,
            result,
            stats,
            _single_thread: std::marker::PhantomData,
        })
    }
    pub fn stats(&self) -> KernelStats {
        self.stats
    }

    /// Call the entry once.
    pub fn run(&mut self) -> Result<Scalar, String> {
        if self.stats.runs >= MAX_RUNS {
            return Err("native batch run limit".into());
        }
        self.stats.runs = self
            .stats
            .runs
            .checked_add(1)
            .ok_or("native batch run overflow")?;
        // SAFETY: the compiler checked the kernel's complete direct-call
        // scalar closure, the absence of pointers, hidden effect and sret
        // arguments, the host C ABI, no entry arguments and the exact return
        // kind (`NativeBatch` preflight). The exclusively borrowed owner
        // keeps the executable memory alive; pointers cannot escape this API.
        let value = unsafe {
            match self.result {
                ResultKind::F64 => {
                    let call: unsafe extern "C" fn() -> f64 = std::mem::transmute(self.code);
                    Scalar::Float(call())
                }
                ResultKind::F32 => {
                    let call: unsafe extern "C" fn() -> f32 = std::mem::transmute(self.code);
                    Scalar::Float32(call())
                }
                kind => {
                    let call: unsafe extern "C" fn() -> i64 = std::mem::transmute(self.code);
                    integer(kind, call())?
                }
            }
        };
        Ok(value)
    }
}

/// The value of an integer-lane result, checked canonical for its type.
fn integer(kind: ResultKind, n: i64) -> Result<Scalar, String> {
    const WORD_BITS: u32 = 64;
    match kind {
        ResultKind::Signed(bits) => {
            if bits < WORD_BITS && (n << (WORD_BITS - bits)) >> (WORD_BITS - bits) != n {
                return Err("noncanonical native signed result".into());
            }
            Ok(Scalar::Int(n))
        }
        ResultKind::Unsigned(bits) => {
            let value = n as u64;
            if bits < WORD_BITS && value >> bits != 0 {
                return Err("noncanonical native unsigned result".into());
            }
            Ok(Scalar::UInt(value))
        }
        ResultKind::Bool => match n {
            0 => Ok(Scalar::Bool(false)),
            1 => Ok(Scalar::Bool(true)),
            _ => Err("noncanonical native bool result".into()),
        },
        ResultKind::Unit => {
            if n != 0 {
                return Err("noncanonical native Unit result".into());
            }
            Ok(Scalar::Unit)
        }
        ResultKind::F64 | ResultKind::F32 => unreachable!("float results are read as floats"),
    }
}
