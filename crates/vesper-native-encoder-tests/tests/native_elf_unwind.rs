//! Check unwind rows against the actual encoder and relocate both ELF
//! targets in memory. These tests do not need to run Arm code on the host.

use gimli::{
    BaseAddresses, CfaRule, EhFrame, LittleEndian, Register, RegisterRule, UnwindContext,
    UnwindSection,
};
use object::{Object, ObjectSection, ObjectSymbol, RelocationFlags, RelocationTarget, SymbolKind};
use vesper_native_encoder_tests::binding;

const WORD: usize = size_of::<u64>();
const INSTRUCTION: usize = size_of::<u32>();
const CALL_VOID: u64 = 40;
const RETURN_PAIR: u64 = 37;
const BRANCH_ZERO: u64 = 28;
const EARLY_RETURN: u64 = 29;
const STACK_SLOT: u64 = 30;
const STACK_LOAD: u64 = 32;
const STACK_STORE_QWORD: u64 = 36;
const STACK_ALIGNMENT: u64 = 16;
const SP: Register = Register(31);
const LR: Register = Register(30);
const X19: Register = Register(19);
const X20: Register = Register(20);
const RSP: Register = Register(7);
const RIP: Register = Register(16);
const TEXT_BASE: u64 = 0x1000;
const EH_FRAME_BASE: u64 = 0x4000;

fn split(packet: &[u8]) -> (&[u8], &[u8]) {
    let (length, payload) = packet.split_first_chunk::<WORD>().unwrap();
    payload.split_at(u64::from_le_bytes(*length) as usize)
}

#[test]
fn arm_frame_describes_the_link_register_and_paired_stores() {
    // The two inputs must survive both calls in callee-saved registers.
    const STORE_PAIR: u32 = 0xa900_53f3;
    const FRAME_BYTES: i64 = 160;
    const LINK_SLOT: i64 = 16;
    let tape = [
        2,
        0,
        CALL_VOID,
        17,
        0,
        0,
        CALL_VOID,
        17,
        0,
        0,
        RETURN_PAIR,
        1,
        0,
        0,
    ];
    let packet = binding::aarch64_system_v_function(&tape);
    let (code, rest) = split(&packet);
    let (program, relocs) = split(rest);
    let plain = binding::aarch64_relocatable_block(&tape);
    assert_eq!(split(&plain), (code, relocs));
    let pair_at = code
        .as_chunks::<INSTRUCTION>()
        .0
        .iter()
        .position(|word| *word == STORE_PAIR.to_le_bytes())
        .unwrap()
        * INSTRUCTION;
    let bytes = binding::aarch64_eh_frame(
        &[TEXT_BASE, code.len() as u64, 0, program.len() as u64],
        program,
    );
    let section = EhFrame::new(&bytes, LittleEndian);
    let bases = BaseAddresses::default();
    let fde = section
        .fde_for_address(&bases, TEXT_BASE, EhFrame::cie_from_offset)
        .unwrap();
    assert_eq!(fde.cie().return_address_register(), LR);
    let mut ctx = UnwindContext::new();
    for (at, offset, link_saved, pair_saved) in [
        (0, 0, false, false),
        (INSTRUCTION, FRAME_BYTES, false, false),
        (pair_at, FRAME_BYTES, true, false),
        (pair_at + INSTRUCTION, FRAME_BYTES, true, true),
        (code.len() - INSTRUCTION, 0, false, false),
    ] {
        let row = fde
            .unwind_info_for_address(&section, &bases, &mut ctx, TEXT_BASE + at as u64)
            .unwrap();
        assert_eq!(
            row.cfa(),
            &CfaRule::RegisterAndOffset {
                register: SP,
                offset
            }
        );
        assert_eq!(
            row.register(LR),
            if link_saved {
                RegisterRule::Offset(LINK_SLOT - FRAME_BYTES)
            } else {
                RegisterRule::SameValue
            }
        );
        for (reg, slot) in [(X19, 0), (X20, WORD as i64)] {
            assert_eq!(
                row.register(reg),
                if pair_saved {
                    RegisterRule::Offset(slot - FRAME_BYTES)
                } else {
                    RegisterRule::Undefined
                }
            );
        }
    }
}

#[test]
fn arm_early_return_restores_the_frame_at_the_following_block() {
    const RETURN: u32 = 0xd65f_03c0;
    let tape = [
        2,
        1,
        STACK_SLOT,
        STACK_ALIGNMENT,
        STACK_ALIGNMENT,
        0,
        BRANCH_ZERO,
        0,
        0,
        0,
        STACK_STORE_QWORD,
        1,
        0,
        WORD as u64,
        STACK_LOAD,
        0,
        WORD as u64,
        u64::BITS as u64,
        EARLY_RETURN,
        5,
        0,
        3,
    ];
    let packet = binding::aarch64_system_v_function(&tape);
    let (code, rest) = split(&packet);
    let (program, _) = split(rest);
    let bytes = binding::aarch64_eh_frame(
        &[TEXT_BASE, code.len() as u64, 0, program.len() as u64],
        program,
    );
    let section = EhFrame::new(&bytes, LittleEndian);
    let bases = BaseAddresses::default();
    let mut ctx = UnwindContext::new();
    let mut returns = 0;
    for (i, instruction) in code.as_chunks::<INSTRUCTION>().0.iter().enumerate() {
        let at = TEXT_BASE + (i * INSTRUCTION) as u64;
        let row = section
            .unwind_info_for_address(&bases, &mut ctx, at, EhFrame::cie_from_offset)
            .unwrap();
        let ret = *instruction == RETURN.to_le_bytes();
        returns += usize::from(ret);
        let offset = if i == 0 || ret {
            0
        } else {
            STACK_ALIGNMENT as i64
        };
        assert_eq!(
            row.cfa(),
            &CfaRule::RegisterAndOffset {
                register: SP,
                offset
            }
        );
    }
    assert_eq!(returns, 2);
}

#[test]
fn elf_fdes_relocate_against_the_local_text_section() {
    // Give two leaf functions distinct addresses, including a nonzero
    // relocation addend. Neither function has its own CFI program.
    for arm in [false, true] {
        let packet = if arm {
            binding::aarch64_system_v_function(&[1, 0])
        } else {
            binding::x86_64_system_v_function(&[1, 0])
        };
        let (code, rest) = split(&packet);
        assert_eq!(split(rest), (&[][..], &[][..]));
        let text = [code, code].concat();
        let len = code.len() as u64;
        // No named symbols, only .text among the five payload sections.
        let words = [
            0,
            text.len() as u64,
            STACK_ALIGNMENT,
            0,
            0,
            0,
            0,
            0,
            0,
            0,
            0,
        ];
        let functions = [0, len, 0, 0, len, len, 0, 0];
        let bytes = binding::elf_object_with_unwind(&words, &text, arm, &functions, &[]);
        let file = object::File::parse(&*bytes).unwrap();
        let code_index = file.section_by_name(".text").unwrap().index();
        let frame = file.section_by_name(".eh_frame").unwrap();
        let mut data = frame.data().unwrap().to_owned();
        let mut starts = vec![];
        for (field, relocation) in frame.relocations() {
            let RelocationTarget::Symbol(index) = relocation.target() else {
                panic!("expected the local section symbol");
            };
            let symbol = file.symbol_by_index(index).unwrap();
            assert_eq!(symbol.kind(), SymbolKind::Section);
            assert!(symbol.is_local());
            assert_eq!(symbol.section_index(), Some(code_index));
            let expected = if arm {
                object::elf::R_AARCH64_PREL32
            } else {
                object::elf::R_X86_64_PC32
            };
            assert_eq!(
                relocation.flags(),
                RelocationFlags::Elf { r_type: expected }
            );
            starts.push(relocation.addend());
            let target = TEXT_BASE.wrapping_add_signed(relocation.addend());
            let distance = i32::try_from(target as i64 - (EH_FRAME_BASE + field) as i64).unwrap();
            let at = field as usize;
            data[at..at + size_of::<i32>()].copy_from_slice(&distance.to_le_bytes());
        }
        assert_eq!(starts, [0, len as i64]);
        let section = EhFrame::new(&data, LittleEndian);
        let bases = BaseAddresses::default().set_eh_frame(EH_FRAME_BASE);
        for pc in [TEXT_BASE, TEXT_BASE + len] {
            let fde = section
                .fde_for_address(&bases, pc, EhFrame::cie_from_offset)
                .unwrap();
            assert_eq!((fde.initial_address(), fde.len()), (pc, len));
            let mut ctx = UnwindContext::new();
            let row = fde
                .unwind_info_for_address(&section, &bases, &mut ctx, pc)
                .unwrap();
            let (register, offset, ra) = if arm {
                (SP, 0, LR)
            } else {
                (RSP, WORD as i64, RIP)
            };
            assert_eq!(row.cfa(), &CfaRule::RegisterAndOffset { register, offset });
            assert_eq!(fde.cie().return_address_register(), ra);
        }
        let outside_text = [len, len + 1, 0, 0];
        assert!(binding::elf_object_with_unwind(&words, &text, arm, &outside_text, &[]).is_empty());
    }
}

#[test]
fn split_text_frames_follow_their_own_section_symbols() {
    const HAS_TEXT_SUBSECTIONS: u64 = 1 << 63;
    const SUBSECTIONS: u64 = 2;
    const FRAME_WORDS: usize = 4;
    const RET: u8 = 0xc3;
    const NOP: u8 = 0x90;
    let text = [RET, NOP, RET];
    let words = [
        HAS_TEXT_SUBSECTIONS,
        0,
        STACK_ALIGNMENT,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        SUBSECTIONS,
        1,
        STACK_ALIGNMENT,
        2,
        STACK_ALIGNMENT,
    ];
    let frames = [0, 1, 0, 0, 0, 2, 0, 0];
    let bytes = binding::elf_object_with_unwind(&words, &text, false, &frames, &[]);
    let file = object::File::parse(&*bytes).unwrap();
    let frame = file.section_by_name(".eh_frame").unwrap();
    let mut sizes = Vec::new();
    for (_, relocation) in frame.relocations() {
        let RelocationTarget::Symbol(index) = relocation.target() else {
            panic!("expected the local section symbol");
        };
        let symbol = file.symbol_by_index(index).unwrap();
        let target = file
            .section_by_index(symbol.section_index().unwrap())
            .unwrap();
        assert_eq!(target.name(), Ok(".text.subsection"));
        assert_eq!(relocation.addend(), 0);
        sizes.push(target.size());
    }
    assert_eq!(sizes, [1, 2]);
    // Partial coverage and ranges spanning sections must both fail.
    for invalid in [&frames[..FRAME_WORDS], &[0, 2, 0, 0, 0, 1, 0, 0]] {
        assert!(binding::elf_object_with_unwind(&words, &text, false, invalid, &[]).is_empty());
    }
}

#[test]
fn malformed_program_ranges_decline_before_copying() {
    for invalid in [
        &[0, 1, 0][..],
        &[0, 1, u64::MAX, 1],
        &[0, 1, 1, u64::MAX],
        &[u64::MAX, 1, 0, 0],
    ] {
        assert!(binding::x86_64_eh_frame(invalid, &[0]).is_empty());
        assert!(binding::aarch64_eh_frame(invalid, &[0]).is_empty());
    }
}
