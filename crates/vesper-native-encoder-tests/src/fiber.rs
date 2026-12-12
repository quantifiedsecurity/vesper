//! SH7 machine-code prototype for exercising the native park/resume ABI.
//! The executable and its CFI are generated together. A spawned fiber
//! retains ownership of the linked image until it exits.

use crate::binding;
use std::io;
use std::rc::Rc;
use vesper_fiber_abi::{
    Fiber, FiberConfig,
    abi::EFFECT_ASYNC,
    evidence::{EvidenceRegistry, EvidenceVector, Installation},
    fiber::{EntryFn, vesper_fiber_park},
    unwind::{CfiFunction, CfiTable},
};
use vesper_native_link::{
    Declaration, Executable, FUNCTION_NAMESPACE, Function, Kind, Linkage, Relocation, Target,
};

mod tapes;
pub use tapes::*;

const ARM: bool = cfg!(target_arch = "aarch64");
const CODE_ALIGNMENT: usize = 16;
pub const RELOCATION_WORDS: usize = 3;
const PLT_CALL: u64 = 0;
const ARM64_CALL: u64 = 4;
pub const WIN64_CALL: u64 = 11;
const WINDOWS_ABI: u64 = 1 << (u64::BITS - 1);
const X86_CALL_ADDEND: i64 = -(size_of::<u32>() as i64);

pub fn windows_tape(id: usize) -> Vec<u64> {
    let mut words = tape(id);
    words[0] |= WINDOWS_ABI;
    words
}

pub fn split(packet: &[u8]) -> (&[u8], &[u8]) {
    let (size, rest) = packet.split_first_chunk::<WORD>().unwrap();
    rest.split_at(u64::from_le_bytes(*size) as usize)
}

pub struct Prototype {
    image: Rc<Executable>,
    pub cfi: CfiTable,
}

impl Prototype {
    /// Encode all entries, resolve their calls and register the unwind ranges.
    pub fn load() -> Self {
        let declarations = NAMES.map(|name| Declaration {
            symbol: name.into(),
            linkage: if name == NAMES[PARK] {
                Linkage::Import
            } else {
                Linkage::Local
            },
        });
        let mut functions = Vec::new();
        let mut programs = Vec::new();
        for id in ENTRY..NAMES.len() {
            let packet = if cfg!(windows) {
                binding::x86_64_windows_dwarf_function(&windows_tape(id))
            } else if cfg!(target_os = "macos") {
                binding::aarch64_darwin_function(&tape(id))
            } else if ARM {
                binding::aarch64_system_v_function(&tape(id))
            } else {
                binding::x86_64_system_v_function(&tape(id))
            };
            assert!(!packet.is_empty(), "SH7 declined function {id}");
            let (code, rest) = split(&packet);
            let (program, relocation) = split(rest);
            programs.push(program.to_owned());
            let (records, tail) = relocation.as_chunks::<{ WORD * RELOCATION_WORDS }>();
            assert!(tail.is_empty());
            let expected = if matches!(id, NESTED | CLEANUP | PULSE) {
                2
            } else {
                1
            };
            assert_eq!(records.len(), expected);
            let callee = if matches!(id, ENTRY | MID) {
                id + 1
            } else {
                PARK
            };
            let mut relocs = Vec::new();
            for record in records {
                let [offset, kind, target] = *record.as_chunks::<WORD>().0 else {
                    unreachable!()
                };
                assert_eq!(u64::from_le_bytes(target), callee as u64);
                assert_eq!(
                    u64::from_le_bytes(kind),
                    if ARM {
                        ARM64_CALL
                    } else if cfg!(windows) {
                        WIN64_CALL
                    } else {
                        PLT_CALL
                    }
                );
                relocs.push(Relocation {
                    offset: u64::from_le_bytes(offset) as usize,
                    addend: if ARM { 0 } else { X86_CALL_ADDEND },
                    kind: if ARM {
                        Kind::Arm64Call
                    } else if cfg!(windows) {
                        Kind::X86CallPCRel4
                    } else {
                        Kind::X86CallPLTRel4
                    },
                    target: Target::User([FUNCTION_NAMESPACE, callee]),
                });
            }
            functions.push(Function {
                func_id: id,
                alignment: CODE_ALIGNMENT,
                code: code.to_owned(),
                relocs,
            });
        }
        let image = Executable::link_module(&declarations, &functions, &[], &[], |name| {
            (name == NAMES[PARK]).then_some(vesper_fiber_park as *const () as usize)
        })
        .unwrap();
        let mut ranges = Vec::new();
        let mut descriptors = Vec::new();
        let mut data = Vec::new();
        for (function, program) in functions.iter().zip(programs) {
            let start = image.function(function.func_id).unwrap() as u64;
            let len = function.code.len() as u64;
            descriptors.extend([start, len, data.len() as u64, program.len() as u64]);
            data.extend(program);
            ranges.push(CfiFunction {
                name: NAMES[function.func_id].into(),
                start,
                len,
            });
        }
        let frame = if ARM {
            binding::aarch64_eh_frame(&descriptors, &data)
        } else {
            binding::x86_64_eh_frame(&descriptors, &data)
        };

        Self {
            image: Rc::new(image),
            cfi: CfiTable::from_eh_frame(frame, ranges).unwrap(),
        }
    }

    /// Install evidence and allocate the frame required by the chosen entry.
    pub fn spawn(&self, id: usize, arg: u64) -> Fiber {
        let config = FiberConfig {
            data_bytes: if id == ENTRY {
                DATA_BYTES
            } else {
                STANDARD_DATA_BYTES
            },
            ..Default::default()
        };
        self.spawn_with(id, arg, config).unwrap()
    }

    pub fn code_liveness(&self) -> std::rc::Weak<Executable> {
        Rc::downgrade(&self.image)
    }

    /// A fixed-stack image can only be restored at its original address.
    /// The caller can request that placement and handle address collisions.
    pub fn spawn_with(&self, id: usize, arg: u64, config: FiberConfig) -> io::Result<Fiber> {
        assert!(matches!(id, ENTRY | PULSE | NESTED | STALE | CLEANUP));
        let required = if id == ENTRY {
            DATA_BYTES
        } else {
            STANDARD_DATA_BYTES
        };
        if config.data_bytes < required {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "fiber data frame too small",
            ));
        }
        let mut registry = EvidenceRegistry::new();
        let evidence = if id != NESTED {
            let mut calls = Box::new(0u64);
            // SAFETY: The box moves with the evidence vector, and only the
            // installed handler can access its contents during execution.
            let handler = unsafe {
                Installation::direct(
                    EFFECT_CLOCK,
                    clock,
                    std::ptr::from_mut(calls.as_mut()).cast(),
                )
            };
            let mut vector = EvidenceVector::install(
                &mut registry,
                &[
                    handler,
                    Installation::parking(EFFECT_ASYNC),
                    Installation::parking(EFFECT_NET),
                ],
            )
            .unwrap();
            vector.keep_alive(calls);
            vector
        } else {
            EvidenceVector::install(
                &mut registry,
                &[EFFECT_ASK, EFFECT_ASK].map(Installation::parking),
            )
            .unwrap()
        };
        // SAFETY: The linked functions have the runtime's C ABI. Their
        // evidence slots and data words are installed above and the fiber
        // owns the linked image through exit.
        unsafe {
            let entry = std::mem::transmute::<*const u8, EntryFn>(self.image.function(id).unwrap());
            Fiber::new(entry, arg, Rc::new(evidence), self.image.clone(), config)
        }
    }
}
pub const CLOCK_BASE: u64 = 1000;

unsafe extern "C" fn clock(state: *mut u8, op: u32, address: u64) -> u64 {
    if op != OP_NOW {
        return u64::MAX;
    }
    // SAFETY: The state is owned by the evidence vector. The argument
    // points to the caller's live, aligned stack local for this call.
    unsafe {
        let calls = state.cast::<u64>();
        *calls += 1;
        *(address as *mut i64) += 1;
        CLOCK_BASE + *calls
    }
}
