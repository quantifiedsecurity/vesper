//! DWARF call-frame information for System V x86-64 functions from the
//! Vesper native backend (#6854).
//!
//! Each function calls a probe from its body. The probe runs the generated
//! `.eh_frame` for the call site and checks what a real unwinder would
//! recover: the CFA, the return address into the caller, and every
//! callee-saved register the function saved, against the values the caller
//! held before the call.
#![cfg(all(target_arch = "x86_64", target_os = "linux"))]

use vesper_native_encoder_tests::binding;

use gimli::{
    BaseAddresses, CfaRule, EhFrame, EndianSlice, LittleEndian, Register, RegisterRule,
    UnwindContext, UnwindSection,
};
use std::cell::RefCell;
use vesper_native_link::{Declaration, Executable, Function, Kind, Linkage, Relocation, Target};

const WORD_BYTES: usize = size_of::<u64>();
const RELOCATION_WORDS: usize = 3;
const CALL_DISPLACEMENT_ADDEND: i64 = -(size_of::<u32>() as i64);
const CODE_ALIGNMENT: usize = 16;
const PROBE_RESULT: u64 = 7;
const PROBE_SYMBOL: usize = 0;
const FUNCTION_SYMBOL: usize = 1;
const NAMESPACE_FUNCTIONS: usize = 0;

// Block-program records: (op, left, right, extra), after the two header words
// (argument count, result value).
const OP_ADD: u64 = 1;
const OP_CALL: u64 = 38;
const OP_ADD_IMMEDIATE: u64 = 52;
const OP_BRANCH_ZERO: u64 = 28;
const OP_EARLY_RETURN: u64 = 29;
const OP_STACK_SLOT: u64 = 30;
const OP_STACK_LOAD: u64 = 32;
const OP_STACK_STORE: u64 = 36;
const STACK_ALIGNMENT: u64 = 16;
const PROBE_INTERVAL: u64 = 4096;
const WIDTH: u64 = 64;

// DWARF numbers of the registers the backend may save, with the value the
// caller gives each before the call (rbx is read from the machine, since the
// compiler reserves it).
const DWARF_RSP: u16 = 7;
const SAVED: [(u16, &str, Option<u64>); 5] = [
    (3, "rbx", None),
    (12, "r12", Some(0x1212_1212_1212_1212)),
    (13, "r13", Some(0x1313_1313_1313_1313)),
    (14, "r14", Some(0x1414_1414_1414_1414)),
    (15, "r15", Some(0x1515_1515_1515_1515)),
];

struct Probe {
    eh_frame: Vec<u8>,
    start: u64,
    len: u64,
    rbx: *const u64,
    resume: *const u64,
    hits: u32,
    saved: Vec<&'static str>,
    cfa_offsets: Vec<i64>,
}

thread_local!(static PROBE: RefCell<Option<Probe>> = const { RefCell::new(None) });

// The function's call lands here with the return address on top of the
// stack: pass it and the caller's stack pointer to `probe`.
std::arch::global_asm!(
    ".globl vesper_unwind_probe_stub",
    "vesper_unwind_probe_stub:",
    "mov rdi, [rsp]",
    "lea rsi, [rsp + 8]",
    "jmp {probe}",
    probe = sym probe,
);

unsafe extern "C" {
    fn vesper_unwind_probe_stub();
}

extern "C" fn probe(return_address: u64, stack_pointer: u64) -> u64 {
    PROBE.with(|cell| {
        let mut cell = cell.borrow_mut();
        let state = cell.as_mut().unwrap();
        state.hits += 1;
        // A return address is one past the call instruction.
        let pc = return_address - 1;
        assert!(pc >= state.start && pc < state.start + state.len);
        let section = EhFrame::new(&state.eh_frame, LittleEndian);
        let bases = BaseAddresses::default().set_eh_frame(0);
        let mut context = UnwindContext::new();
        let row = section
            .unwind_info_for_address(
                &bases,
                &mut context,
                pc,
                EhFrame::<EndianSlice<LittleEndian>>::cie_from_offset,
            )
            .unwrap();
        let CfaRule::RegisterAndOffset { register, offset } = row.cfa().clone() else {
            panic!("the CFA is a register and an offset");
        };
        assert_eq!(register, Register(DWARF_RSP));
        let cfa = stack_pointer.wrapping_add_signed(offset);
        // SAFETY: the CFA lies in the live frame of the function that called us.
        let caller = unsafe { *((cfa - WORD_BYTES as u64) as *const u64) };
        // SAFETY: `resume` points at the caller's local, alive for the call.
        assert_eq!(caller, unsafe { *state.resume }, "return address");
        for (dwarf, name, value) in SAVED {
            if let RegisterRule::Offset(at) = row.register(Register(dwarf)) {
                // SAFETY: a saved register's slot is in the function's frame.
                let saved = unsafe { *(cfa.wrapping_add_signed(at) as *const u64) };
                // SAFETY: as above for the caller's rbx.
                let expected = value.unwrap_or_else(|| unsafe { *state.rbx });
                assert_eq!(saved, expected, "{name} saved at CFA{at:+}");
                state.saved.push(name);
            }
        }
        state.cfa_offsets.push(offset);
        PROBE_RESULT
    })
}

struct Outcome {
    result: u64,
    hits: u32,
    saved: Vec<&'static str>,
    cfa_offsets: Vec<i64>,
}

fn word(bytes: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(bytes[at..at + WORD_BYTES].try_into().unwrap())
}

fn run(tape: &[u64], argument: u64) -> Outcome {
    let packet = binding::x86_64_system_v_function(tape);
    assert!(!packet.is_empty(), "the encoder declined {tape:?}");
    let code_len = word(&packet, 0) as usize;
    let code = packet[WORD_BYTES..WORD_BYTES + code_len].to_vec();
    let program_at = WORD_BYTES + code_len;
    let program_len = word(&packet, program_at) as usize;
    let program = &packet[program_at + WORD_BYTES..program_at + WORD_BYTES + program_len];
    let relocations = &packet[program_at + WORD_BYTES + program_len..];
    let relocs = relocations
        .chunks(RELOCATION_WORDS * WORD_BYTES)
        .map(|record| Relocation {
            offset: word(record, 0) as usize,
            addend: CALL_DISPLACEMENT_ADDEND,
            kind: Kind::X86CallPLTRel4,
            target: Target::User([NAMESPACE_FUNCTIONS, PROBE_SYMBOL]),
        })
        .collect();
    let declarations = [
        Declaration {
            symbol: "vesper_unwind_probe".into(),
            linkage: Linkage::Import,
        },
        Declaration {
            symbol: "vesper_unwind_function".into(),
            linkage: Linkage::Export,
        },
    ];
    let functions = [Function {
        func_id: FUNCTION_SYMBOL,
        alignment: CODE_ALIGNMENT,
        code,
        relocs,
    }];
    let stub = vesper_unwind_probe_stub as *const () as usize;
    let executable = Executable::link_module(&declarations, &functions, &[], &[], |name| {
        (name == "vesper_unwind_probe").then_some(stub)
    })
    .unwrap();
    let entry = executable.function(FUNCTION_SYMBOL).unwrap() as u64;
    let eh_frame =
        binding::x86_64_eh_frame(&[entry, code_len as u64, 0, program_len as u64], program);
    assert!(!eh_frame.is_empty());

    let mut rbx = 0u64;
    let mut resume = 0u64;
    PROBE.with(|cell| {
        *cell.borrow_mut() = Some(Probe {
            eh_frame,
            start: entry,
            len: code_len as u64,
            rbx: &raw const rbx,
            resume: &raw const resume,
            hits: 0,
            saved: Vec::new(),
            cfa_offsets: Vec::new(),
        });
    });
    let result: u64;
    // SAFETY: `entry` is the linked function with the C ABI taking one
    // integer argument. The assembly records the caller's rbx and the
    // address the call returns to, loads recognizable values into the
    // other callee-saved registers, and the clobber list covers the rest.
    unsafe {
        std::arch::asm!(
            "mov [r8], rbx",
            "lea r11, [rip + 2f]",
            "mov [r9], r11",
            "mov r12, {r12}",
            "mov r13, {r13}",
            "mov r14, {r14}",
            "mov r15, {r15}",
            "call r10",
            "2:",
            r12 = const 0x1212_1212_1212_1212u64,
            r13 = const 0x1313_1313_1313_1313u64,
            r14 = const 0x1414_1414_1414_1414u64,
            r15 = const 0x1515_1515_1515_1515u64,
            in("r8") &raw mut rbx,
            in("r9") &raw mut resume,
            in("r10") entry,
            in("rdi") argument,
            lateout("rax") result,
            out("r12") _,
            out("r13") _,
            out("r14") _,
            out("r15") _,
            clobber_abi("C"),
        );
    }
    let state = PROBE.with(|cell| cell.borrow_mut().take().unwrap());
    drop(executable);
    Outcome {
        result,
        hits: state.hits,
        saved: state.saved,
        cfa_offsets: state.cfa_offsets,
    }
}

#[test]
fn a_frame_with_a_spill_is_described_across_the_call() {
    // f(x) = x + probe()
    let tape = [1, 2, OP_CALL, 0, 0, 0, OP_ADD, 0, 1, WIDTH];
    let outcome = run(&tape, 100);
    assert_eq!(outcome.result, 100 + PROBE_RESULT);
    assert_eq!(outcome.hits, 1);
    assert!(outcome.saved.is_empty());
    assert!(outcome.cfa_offsets[0] > size_of::<u64>() as i64);
}

// Keep one value at the high end of a large frame. The call tests stack
// alignment, CFI recovery and register preservation with all probes live.
fn frame_tape(size: u64) -> Vec<u64> {
    let offset = size - WORD_BYTES as u64;
    let mut tape = vec![1, 5];
    tape.extend([OP_STACK_SLOT, size, STACK_ALIGNMENT, 0]);
    tape.extend([OP_STACK_STORE, 0, 0, offset]);
    tape.extend([OP_CALL, PROBE_SYMBOL as u64, 0, 0]);
    tape.extend([OP_STACK_LOAD, 0, offset, WIDTH]);
    tape.extend([OP_ADD, 3, 4, WIDTH]);
    tape
}

/// `sub rsp, imm32`: the opcode bytes before the frame's allocation.
const SUB_RSP: [u8; 3] = [0x48, 0x81, 0xec];

fn probed_allocation(code: &[u8], pages: u64) -> (usize, u32) {
    const STORE_RAX_BELOW_RSP: [u8; 4] = [0x48, 0x89, 0x84, 0x24];
    let mut rest = code;
    for page in 1..=pages {
        rest = rest.strip_prefix(&STORE_RAX_BELOW_RSP).unwrap();
        let (disp, next) = rest.split_first_chunk().unwrap();
        assert_eq!(i32::from_le_bytes(*disp), -((page * PROBE_INTERVAL) as i32));
        rest = next;
    }
    rest = rest.strip_prefix(&SUB_RSP).unwrap();
    let (allocation, body) = rest.split_first_chunk().unwrap();
    (code.len() - body.len(), u32::from_le_bytes(*allocation))
}

// A frame of more pages than this probes with a loop (STACK_PROBE_UNROLL_LIMIT
// in packages/vesper-native-backend/src/x86_64.ves); up to it, one store per page.
const UNROLLED_PROBE_LIMIT: u64 = 8;

/// The allocation of a frame probed by a loop: the immediate of the `sub rsp`
/// that follows the loop.
fn looped_allocation(code: &[u8]) -> u32 {
    let at = code
        .windows(SUB_RSP.len())
        .position(|w| w == SUB_RSP)
        .unwrap();
    let (allocation, _) = code[at + SUB_RSP.len()..].split_first_chunk().unwrap();
    u32::from_le_bytes(*allocation)
}

#[test]
fn large_stack_probes_precede_the_cfa_change_and_preserve_arguments() {
    // Eight unrolled stores are 64 bytes, which needs the extended advance.
    const EXTENDED_ADVANCE_PAGES: u64 = UNROLLED_PROBE_LIMIT;
    const LOOP_PAGES: [u64; 2] = [UNROLLED_PROBE_LIMIT + 1, 2 * UNROLLED_PROBE_LIMIT];
    for pages in [1, 2, EXTENDED_ADVANCE_PAGES].into_iter().chain(LOOP_PAGES) {
        let tape = frame_tape(pages * PROBE_INTERVAL);
        let packet = binding::x86_64_system_v_function(&tape);
        let code = &packet[WORD_BYTES..][..word(&packet, 0) as usize];
        let allocation = if pages <= UNROLLED_PROBE_LIMIT {
            probed_allocation(code, pages).1
        } else {
            looped_allocation(code)
        };
        let outcome = run(&tape, 431);
        assert_eq!(outcome.result, 431 + PROBE_RESULT);
        assert_eq!(outcome.hits, 1);
        assert_eq!(
            outcome.cfa_offsets,
            [i64::from(allocation) + WORD_BYTES as i64]
        );
    }
    let invalid = frame_tape(i32::MAX as u64);
    assert!(binding::x86_64_system_v_function(&invalid).is_empty());
}

#[test]
fn win64_large_allocation_unwind_points_past_the_probes() {
    const WINDOWS_ABI: u64 = 1 << (u64::BITS - 1);
    const PAGES: u64 = 2;
    const PROLOGUE_SIZE: usize = 1;
    const CODE_COUNT: usize = 2;
    const HEADER_SIZE: usize = 4;
    const CODE_BYTES: usize = 2;
    const ALLOC_LARGE_CODES: usize = 2;
    const ALLOC_LARGE: u8 = 1;
    let mut tape = frame_tape(PAGES * PROBE_INTERVAL);
    tape[0] |= WINDOWS_ABI;
    let packet = binding::x86_64_windows_function(&tape);
    let length = word(&packet, 0) as usize;
    let (code, rest) = packet[WORD_BYTES..].split_at(length);
    let (committed, allocation) = probed_allocation(code, PAGES);
    let info = &rest[WORD_BYTES..][..word(rest, 0) as usize];
    assert!(info[PROLOGUE_SIZE] as usize >= committed);
    let alloc_at = HEADER_SIZE + (info[CODE_COUNT] as usize - ALLOC_LARGE_CODES) * CODE_BYTES;
    let (op, size) = info[alloc_at..].split_at(CODE_BYTES);
    assert_eq!(op, [committed as u8, ALLOC_LARGE]);
    let slots = u16::from_le_bytes(*size.first_chunk().unwrap());
    assert_eq!(u32::from(slots) * WORD_BYTES as u32, allocation);
}

#[test]
fn callee_saved_registers_are_recovered_from_their_slots() {
    const VALUES: u64 = 10;
    // Ten values stay live across the call, so the allocator uses the
    // callee-saved registers and saves them in the prologue.
    let mut tape = vec![1, VALUES * 2 + 1];
    for addend in 1..=VALUES {
        tape.extend([OP_ADD_IMMEDIATE, 0, addend, WIDTH]);
    }
    let call = VALUES + 1;
    tape.extend([OP_CALL, 0, 0, 0]);
    tape.extend([OP_ADD, 1, 2, WIDTH]);
    for next in 3..=VALUES {
        tape.extend([OP_ADD, call + next - 2, next, WIDTH]);
    }
    tape.extend([OP_ADD, VALUES * 2, call, WIDTH]);
    let outcome = run(&tape, 100);
    let expected: u64 = (1..=VALUES).map(|addend| 100 + addend).sum::<u64>() + PROBE_RESULT;
    assert_eq!(outcome.result, expected);
    assert_eq!(outcome.hits, 1);
    assert!(outcome.saved.contains(&"r12"), "{:?}", outcome.saved);
}

#[test]
fn an_early_return_epilogue_does_not_leak_into_the_rest_of_the_body() {
    // if x != 0 { return probe() } ; return x + probe()
    let tape = [
        1,
        5,
        OP_BRANCH_ZERO,
        0,
        0,
        0,
        OP_CALL,
        0,
        0,
        0,
        OP_EARLY_RETURN,
        2,
        0,
        1,
        OP_CALL,
        0,
        0,
        0,
        OP_ADD,
        0,
        4,
        WIDTH,
    ];
    let taken = run(&tape, 9);
    assert_eq!((taken.result, taken.hits), (PROBE_RESULT, 1));
    let skipped = run(&tape, 0);
    assert_eq!((skipped.result, skipped.hits), (PROBE_RESULT, 1));
    // The probe after the epilogue sees the full frame again.
    assert_eq!(taken.cfa_offsets, skipped.cfa_offsets);
}

#[test]
fn the_cie_and_fde_parse_with_absolute_addresses() {
    const START: u64 = 0x1000;
    const LENGTH: u64 = 32;
    // Two functions, one without a frame.
    let program = [0x44, 0x0e, 0x10];
    let eh_frame = binding::x86_64_eh_frame(
        &[
            START,
            LENGTH,
            0,
            program.len() as u64,
            START + LENGTH,
            LENGTH,
            0,
            0,
        ],
        &program,
    );
    let section = EhFrame::new(&eh_frame, LittleEndian);
    let bases = BaseAddresses::default().set_eh_frame(0);
    let mut context = UnwindContext::new();
    for (pc, cfa) in [(START, 8), (START + 4, 16), (START + LENGTH + 1, 8)] {
        let row = section
            .unwind_info_for_address(
                &bases,
                &mut context,
                pc,
                EhFrame::<EndianSlice<LittleEndian>>::cie_from_offset,
            )
            .unwrap();
        assert_eq!(
            row.cfa(),
            &CfaRule::RegisterAndOffset {
                register: Register(DWARF_RSP),
                offset: cfa
            }
        );
    }
    // A range with no code is malformed.
    assert!(binding::x86_64_eh_frame(&[START, 0, 0, 0], &[]).is_empty());
}
