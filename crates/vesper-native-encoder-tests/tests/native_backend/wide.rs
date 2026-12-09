use super::{binding, integer_block_words};
use cranelift_codegen::{
    ir::{
        AbiParam, BlockArg, InstBuilder, MemFlags, StackSlotData, StackSlotKind, condcodes::IntCC,
        types,
    },
    settings::{self, Configurable},
};
use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext};
use cranelift_module::{Linkage, Module};
use vesper_cranelift_sys::host_jit::Jit;

#[derive(Clone, Copy, Debug)]
enum Case {
    Add,
    Subtract,
    Multiply,
    Negate,
    Shift(i64),
    ShiftRegister,
    HighHalf,
    ByteSwap,
    SignedExtend,
    UnsignedExtend,
    Compare(IntCC),
    Loop,
}

#[test]
fn stack_aligned_wide_argument_survives_an_indirect_call() {
    extern "C" fn receive(
        _: u64,
        _: u64,
        _: u64,
        _: u64,
        _: u64,
        _: u64,
        last: u64,
        wide: u128,
    ) -> u64 {
        last ^ (wide as u64).rotate_left(3) ^ ((wide >> u64::BITS) as u64)
    }
    type Entry = extern "C" fn(u64, u64, u64, u64, u64, u64, u64, u128) -> u64;
    let mut flags = settings::builder();
    flags.set("enable_llvm_abi_extensions", "true").unwrap();
    let isa = cranelift_native::builder()
        .unwrap()
        .finish(settings::Flags::new(flags))
        .unwrap();
    let mut module = Jit::new(isa, Default::default());
    let mut ctx = module.make_context();
    ctx.func.signature.params = vec![AbiParam::new(types::I64); 7];
    ctx.func.signature.params.push(AbiParam::new(types::I128));
    ctx.func.signature.returns.push(AbiParam::new(types::I64));
    let signature = ctx.func.signature.clone();
    let sig = ctx.func.import_signature(signature);
    let mut frontend = FunctionBuilderContext::new();
    let mut b = FunctionBuilder::new(&mut ctx.func, &mut frontend);
    let entry = b.create_block();
    b.append_block_params_for_function_params(entry);
    b.switch_to_block(entry);
    let args = b.block_params(entry).to_vec();
    let address = b.ins().iconst(types::I64, receive as Entry as usize as i64);
    let call = b.ins().call_indirect(sig, address, &args);
    let result = b.inst_results(call)[0];
    b.ins().return_(&[result]);
    b.seal_all_blocks();
    b.finalize();
    let words = integer_block_words(&ctx.func).unwrap();
    let bytes = binding::x86_64_integer_block(&words);
    assert!(!bytes.is_empty());
    let candidate = module
        .declare_anonymous_function(&ctx.func.signature)
        .unwrap();
    let alignment = u64::from(module.isa().function_alignment().minimum);
    module
        .define_function_bytes(candidate, alignment, &bytes, &[])
        .unwrap();
    module.finalize().unwrap();
    let run =
        unsafe { std::mem::transmute::<*const u8, Entry>(module.function(candidate).unwrap()) };
    let wide = 0xbadcafe_deadbeef_12345678_87654321;
    assert_eq!(
        run(1, 2, 3, 4, 5, 6, 7, wide),
        receive(1, 2, 3, 4, 5, 6, 7, wide)
    );
    drop(module);
}

#[test]
fn wide_load_store_preserves_both_halves_at_displacement_limits() {
    let mut module = crate::host_jit::new();
    for offset in [i32::MIN, -1, 0, i32::MAX] {
        let mut ctx = module.make_context();
        ctx.func.signature.params = vec![AbiParam::new(types::I64); 2];
        let mut frontend = FunctionBuilderContext::new();
        let mut b = FunctionBuilder::new(&mut ctx.func, &mut frontend);
        let entry = b.create_block();
        b.append_block_params_for_function_params(entry);
        b.switch_to_block(entry);
        let [src, dst] = *b.block_params(entry) else {
            unreachable!()
        };
        let flags = MemFlags::new().with_notrap();
        let value = b.ins().load(types::I128, flags, src, offset);
        let slot = b.create_sized_stack_slot(StackSlotData::new(
            StackSlotKind::ExplicitSlot,
            types::I128.bytes(),
            0,
        ));
        b.ins().stack_store(value, slot, 0);
        let result = b.ins().stack_load(types::I128, slot, 0);
        b.ins().store(flags, result, dst, offset);
        b.ins().return_(&[]);
        b.seal_all_blocks();
        b.finalize();
        let words = integer_block_words(&ctx.func).unwrap();
        let code = binding::x86_64_integer_block(&words);
        assert!(!code.is_empty());
        let id = module
            .declare_anonymous_function(&ctx.func.signature)
            .unwrap();
        let alignment = u64::from(module.isa().function_alignment().minimum);
        module
            .define_function_bytes(id, alignment, &code, &[])
            .unwrap();
        module.finalize().unwrap();
        let run = unsafe {
            std::mem::transmute::<*const u8, extern "C" fn(usize, usize)>(
                module.function(id).unwrap(),
            )
        };
        let src = [u64::MAX, 0x12345678_87654321];
        let mut dst = [0u64; 2];
        run(
            (src.as_ptr() as usize).wrapping_sub_signed(offset as isize),
            (dst.as_mut_ptr() as usize).wrapping_sub_signed(offset as isize),
        );
        assert_eq!(dst, src);
    }
    drop(module);
}

#[test]
fn wide_values_match_cranelift_across_registers_and_block_edges() {
    let mut flags = settings::builder();
    flags.set("enable_llvm_abi_extensions", "true").unwrap();
    let isa = cranelift_native::builder()
        .unwrap()
        .finish(settings::Flags::new(flags))
        .unwrap();
    let mut module = Jit::new(isa, Default::default());
    let mut signature = module.make_signature();
    let scalar = AbiParam::new(types::I64);
    let wide = AbiParam::new(types::I128);
    signature.params.extend([scalar, wide, wide, scalar]);
    signature.returns.push(wide);
    let cases = [
        Case::Add,
        Case::Subtract,
        Case::Multiply,
        Case::Negate,
        Case::ShiftRegister,
        Case::HighHalf,
        Case::ByteSwap,
        Case::SignedExtend,
        Case::UnsignedExtend,
        Case::Loop,
    ];
    for (index, case) in cases
        .into_iter()
        .chain([0, 1, 63, 64, 65, 127].map(Case::Shift))
        .chain(IntCC::all().iter().copied().map(Case::Compare))
        .enumerate()
    {
        let mut context = module.make_context();
        let mut builder_context = FunctionBuilderContext::new();
        context.func.signature = signature.clone();
        let mut builder = FunctionBuilder::new(&mut context.func, &mut builder_context);
        let entry = builder.create_block();
        builder.append_block_params_for_function_params(entry);
        builder.switch_to_block(entry);
        let [repetitions, left, right, tail] = *builder.block_params(entry) else {
            unreachable!();
        };
        let result = match case {
            Case::Add => builder.ins().iadd(left, right),
            Case::Subtract => builder.ins().isub(left, right),
            Case::Multiply => builder.ins().imul(left, right),
            Case::Negate => builder.ins().ineg(left),
            Case::ShiftRegister => {
                let a = builder.ins().ishl(left, tail);
                let b = builder.ins().sshr(right, tail);
                let c = builder.ins().ushr(left, tail);
                let mixed = builder.ins().bxor(a, b);
                builder.ins().bxor(mixed, c)
            }
            Case::Shift(amount) => {
                let a = builder.ins().ishl_imm(left, amount);
                let b = builder.ins().sshr_imm(right, amount);
                let c = builder.ins().ushr_imm(left, amount);
                let mixed = builder.ins().bxor(a, b);
                builder.ins().bxor(mixed, c)
            }
            Case::HighHalf => {
                let sum = builder.ins().iadd(left, right);
                let (_, high) = builder.ins().isplit(sum);
                builder.ins().iconcat(tail, high)
            }
            Case::ByteSwap => builder.ins().bswap(left),
            Case::SignedExtend | Case::UnsignedExtend => {
                let small = builder.ins().ireduce(types::I16, left);
                if matches!(case, Case::SignedExtend) {
                    builder.ins().sextend(types::I128, small)
                } else {
                    builder.ins().uextend(types::I128, small)
                }
            }
            Case::Compare(cc) => {
                let pick_left = builder.ins().icmp(cc, left, right);
                let inverted = builder.ins().bnot(right);
                builder.ins().select(pick_left, left, inverted)
            }
            Case::Loop => {
                let header = builder.create_block();
                let body = builder.create_block();
                let exit = builder.create_block();
                let count = builder.append_block_param(header, types::I64);
                let accumulator = builder.append_block_param(header, types::I128);
                let result = builder.append_block_param(exit, types::I128);
                let limit = builder.ins().band_imm(repetitions, 3);
                builder
                    .ins()
                    .jump(header, &[BlockArg::Value(limit), BlockArg::Value(left)]);
                builder.switch_to_block(header);
                builder
                    .ins()
                    .brif(count, body, &[], exit, &[BlockArg::Value(accumulator)]);
                builder.switch_to_block(body);
                let next = builder.ins().iadd(accumulator, right);
                let left = builder.ins().iadd_imm(count, -1);
                builder
                    .ins()
                    .jump(header, &[BlockArg::Value(left), BlockArg::Value(next)]);
                builder.switch_to_block(exit);
                result
            }
        };
        builder.ins().return_(&[result]);
        builder.seal_all_blocks();
        builder.finalize();

        let request = integer_block_words(&context.func).unwrap_or_else(|| panic!("{case:?}"));
        let code = binding::x86_64_integer_block(&request);
        assert!(!code.is_empty(), "{case:?}");
        let baseline = module
            .declare_function(&format!("baseline_{index}"), Linkage::Local, &signature)
            .unwrap();
        let candidate = module
            .declare_function(&format!("candidate_{index}"), Linkage::Local, &signature)
            .unwrap();
        module.define_function(baseline, &mut context).unwrap();
        let alignment = u64::from(module.isa().function_alignment().minimum);
        module
            .define_function_bytes(candidate, alignment, &code, &[])
            .unwrap();
        module.finalize().unwrap();

        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        #[repr(C)]
        struct Pair(u64, u64);
        type Entry = unsafe extern "C" fn(u64, u64, u64, u64, u64, u64) -> Pair;
        // The wide arguments use consecutive GP registers, and the wide result
        // uses RAX and RDX. The module owns both pointers through the calls.
        let entry =
            |id| unsafe { std::mem::transmute::<*const u8, Entry>(module.function(id).unwrap()) };
        let reference = entry(baseline);
        let vesper = entry(candidate);
        for [count, al, ah, bl, bh, tail] in [
            [0, 0, 0, 0, 0, 1],
            [3, u64::MAX, 0, 1, 0, 13],
            [1, 0, 0, 1, 0, 13],
            [2, u64::MAX, u64::MAX, u64::MAX, u64::MAX, 17],
            [3, 0x8000, 0, 0x8000, u64::MAX, 31],
            [0, 0, i64::MIN as u64, u64::MAX, 0, 13],
            [1, 3, 5, 7, u64::MAX, 0],
            [1, 3, 5, 7, u64::MAX, 63],
            [1, 3, 5, 7, u64::MAX, 64],
            [1, 3, 5, 7, u64::MAX, 65],
            [1, 3, 5, 7, u64::MAX, 127],
            [1, 3, 5, 7, u64::MAX, 128],
        ] {
            assert_eq!(
                unsafe { vesper(count, al, ah, bl, bh, tail) },
                unsafe { reference(count, al, ah, bl, bh, tail) },
                "{case:?}"
            );
        }
    }
    drop(module);
}
