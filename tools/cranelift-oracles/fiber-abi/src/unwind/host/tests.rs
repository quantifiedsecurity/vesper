//! Exercise both platform formats on every build, including hosts whose ABI
//! has no nonvolatile vectors. The saved slots differ from the live values.
use super::*;

fn cursor(stack: &StackImage) -> Cursor<'_> {
    Cursor {
        stack,
        index: 1,
        sp: stack.saved_sp,
        pc: 0x120,
        regs: Regs::new(),
    }
}

#[test]
fn windows_unwind_restores_both_halves_of_xmm6() {
    let functions = Section {
        address: 0,
        bytes: [0x100u32, 0x180, 0x200]
            .into_iter()
            .flat_map(u32::to_le_bytes)
            .collect(),
    };
    // SAVE_XMM128 xmm6 at rsp+16 and ALLOC_SMALL 32
    let data = Section {
        address: 0x200,
        bytes: vec![1, 8, 3, 0, 8, 0x68, 1, 0, 4, 0x32],
    };
    let table = pe::Tables::new(0, functions, data);
    let saved = 0xfeed_cafe_abcd_0123_ffff_1234_5678_0000_u128;
    let mut stack = StackImage {
        saved_sp: 0x1000,
        top: 0x1028,
        bytes: vec![0; 40],
    };
    stack.bytes[16..32].copy_from_slice(&saved.to_le_bytes());
    stack.bytes[32..].copy_from_slice(&0x300u64.to_le_bytes());
    let mut c = cursor(&stack);
    c.regs.insert(gimli::X86_64::XMM6.0, 1);
    c.regs.insert(gimli::X86_64::XMM7.0, 2);
    let caller = table.step(&c, c.pc - 1).unwrap().unwrap();
    assert_eq!((caller.pc, caller.cfa), (0x300, stack.top));
    assert_eq!(caller.regs[&gimli::X86_64::XMM6.0], saved);
    assert_eq!(caller.regs[&gimli::X86_64::XMM7.0], 2);
    stack.bytes.truncate(31);
    assert!(matches!(
        table.step(&cursor(&stack), 0x110),
        Err(UnwindError::Unreadable { .. })
    ));
}

#[test]
fn windows_v2_epilog_descriptors_and_machine_frame_error_codes() {
    for (opcode, error_word) in [(0x0a, None), (0x1a, Some(5u64))] {
        let table = pe::Tables::new(
            0,
            Section {
                address: 0,
                bytes: [0x100u32, 0x180, 0x200]
                    .into_iter()
                    .flat_map(u32::to_le_bytes)
                    .collect(),
            },
            Section {
                address: 0x200,
                bytes: vec![2, 1, 3, 0, 4, 0x16, 0, 0x06, 1, opcode],
            },
        );
        let mut stack = StackImage {
            saved_sp: 0x1000,
            top: 0x1040,
            bytes: error_word
                .into_iter()
                .chain([0x300, 0, 0, 0x1040, 0])
                .flat_map(u64::to_le_bytes)
                .collect(),
        };
        let caller = table.step(&cursor(&stack), 0x110).unwrap().unwrap();
        assert_eq!((caller.pc, caller.cfa), (0x300, stack.top));
        stack.bytes.truncate(20);
        assert!(matches!(
            table.step(&cursor(&stack), 0x110),
            Err(UnwindError::Unreadable { .. })
        ));
    }
}

#[test]
fn apple_unwind_restores_d_register_pairs_from_either_page_format() {
    let stack = StackImage {
        saved_sp: 0x1000,
        top: 0x1020,
        bytes: [9u64, 8, 0x1050, 0x300]
            .into_iter()
            .flat_map(u64::to_le_bytes)
            .collect(),
    };
    let mut c = cursor(&stack);
    c.regs.insert(gimli::AArch64::X29.0, 0x1010);
    c.regs.insert(gimli::AArch64::V8.0, 1);
    c.regs.insert(gimli::AArch64::V10.0, 10);
    // Header, one common encoding, first-level index and its sentinel.
    let metadata = [
        1u32,
        28,
        1,
        0,
        0,
        32,
        2,
        0x0400_0100,
        0x100,
        56,
        0,
        0x180,
        0,
        0,
    ];
    for page in [[2, 0x0001_0008, 0x100, 0x0400_0100], [3, 0x0001_000c, 0, 0]] {
        let bytes = metadata
            .into_iter()
            .chain(page)
            .flat_map(u32::to_le_bytes)
            .collect::<Vec<_>>();
        let caller = compact::step(&bytes, c.pc - 1, &c).unwrap().unwrap();
        assert_eq!((caller.pc, caller.cfa), (0x300, stack.top));
        assert_eq!(caller.regs[&gimli::AArch64::V8.0], 8);
        assert_eq!(caller.regs[&gimli::AArch64::V9.0], 9);
        assert_eq!(caller.regs[&gimli::AArch64::V10.0], 10);
        assert!(
            compact::step(&bytes[..bytes.len() - 1], c.pc - 1, &c)
                .unwrap()
                .is_none()
        );
    }
}

#[test]
fn dwarf_expressions_can_only_read_the_captured_stack() {
    let stack = StackImage {
        saved_sp: 0x1000,
        top: 0x1010,
        bytes: [0u64, 0x200]
            .into_iter()
            .flat_map(u64::to_le_bytes)
            .collect(),
    };
    let c = cursor(&stack);
    let evaluate = |ops: &[u8], width| {
        let expression = gimli::UnwindExpression {
            offset: 0,
            length: ops.len(),
        };
        let encoding = gimli::Encoding {
            format: gimli::Format::Dwarf32,
            version: 4,
            address_size: WORD_BYTES as u8,
        };
        c.expression(
            &EhFrame::new(ops, LittleEndian),
            encoding,
            expression,
            None,
            width,
        )
    };
    let sp = gimli::DW_OP_breg0.0 + ARCH.sp as u8;
    assert_eq!(evaluate(&[sp, 8], Some(WORD_BYTES)).unwrap(), 0x200);
    assert_eq!(
        evaluate(&[sp, 8, gimli::DW_OP_deref.0], None).unwrap(),
        0x200
    );
    assert!(matches!(
        evaluate(&[sp, 16, gimli::DW_OP_deref.0], None),
        Err(UnwindError::Unreadable { .. })
    ));
}
