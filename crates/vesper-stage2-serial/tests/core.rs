use vesper_stage2_serial::{RUN_EXPORT, WasiHost, run, run_with_limit};
use wasm_encoder::{
    CodeSection, Component, ComponentSectionId, EntityType, ExportKind, ExportSection, Function,
    FunctionSection, ImportSection, Instruction, MemorySection, MemoryType, Module, RawSection,
    TypeSection, ValType,
};

const VCL: &str = "vesper:cranelift/vcl@0.1.0";
const VCL_DATA_NEW: &str = "vcl-data-new";
const MONOTONIC_CLOCK: &str = "wasi:clocks/monotonic-clock@0.2.0";
const NOW: &str = "now";
const PAGES: u64 = 3;
const HEAP: u32 = 1;

fn host() -> WasiHost {
    WasiHost::new(vec![], vec![], None, vec![])
}

// The large-heap Stage 2 ABI has a 32-bit import window beside a memory64
// heap. Exercise a real WASI import and return a value computed by the guest.
fn program(vcl: bool, shared: bool) -> Vec<u8> {
    let mut module = Module::new();
    let mut types = TypeSection::new();
    types.ty().function([], [ValType::I32]);
    types.ty().function([], [ValType::I64]);
    let mut imports = ImportSection::new();
    imports.import(
        "wasi:cli/stdout@0.2.0",
        "get-stdout",
        EntityType::Function(0),
    );
    if vcl {
        imports.import(VCL, VCL_DATA_NEW, EntityType::Function(1));
    }
    let mut functions = FunctionSection::new();
    functions.function(0);
    let mut memories = MemorySection::new();
    for memory64 in [false, true] {
        memories.memory(MemoryType {
            minimum: PAGES,
            maximum: Some(PAGES),
            memory64,
            shared: shared && memory64,
            page_size_log2: None,
        });
    }
    let mut exports = ExportSection::new();
    exports.export(RUN_EXPORT, ExportKind::Func, imports.len());
    let mut body = Function::new([]);
    body.instruction(&Instruction::Call(0));
    body.instruction(&Instruction::I32Eqz);
    body.instruction(&Instruction::MemorySize(HEAP));
    body.instruction(&Instruction::I32WrapI64);
    body.instruction(&Instruction::I32Add);
    body.instruction(&Instruction::End);
    let mut code = CodeSection::new();
    code.function(&body);
    module.section(&types).section(&imports).section(&functions);
    module.section(&memories).section(&exports).section(&code);
    module.finish()
}

#[test]
fn runs_serial_wasi_with_a_memory64_heap() {
    assert_eq!(run(&program(false, false), host()).unwrap(), PAGES as i32);
}

fn clock_program(interface: &str, member: &str, result: ValType) -> Vec<u8> {
    const CLOCK_TYPE: u32 = 0;
    const RUN_TYPE: u32 = 1;
    const CLOCK_IMPORT: u32 = 0;
    let mut types = TypeSection::new();
    types.ty().function([], [result]);
    types.ty().function([], [ValType::I32]);
    let mut imports = ImportSection::new();
    imports.import(interface, member, EntityType::Function(CLOCK_TYPE));
    let mut functions = FunctionSection::new();
    functions.function(RUN_TYPE);
    let mut exports = ExportSection::new();
    exports.export(RUN_EXPORT, ExportKind::Func, imports.len());
    let mut body = Function::new([]);
    body.instruction(&Instruction::Call(CLOCK_IMPORT));
    body.instruction(&Instruction::Call(CLOCK_IMPORT));
    body.instruction(&match result {
        ValType::I64 => Instruction::I64LeU,
        ValType::I32 => Instruction::I32LeU,
        _ => unreachable!(),
    });
    body.instruction(&Instruction::End);
    let mut code = CodeSection::new();
    code.function(&body);
    let mut module = Module::new();
    module
        .section(&types)
        .section(&imports)
        .section(&functions)
        .section(&exports)
        .section(&code);
    module.finish()
}

#[test]
fn monotonic_clock_returns_nondecreasing_unsigned_instants() {
    let module = clock_program(MONOTONIC_CLOCK, NOW, ValType::I64);
    assert_eq!(run(&module, host()).unwrap(), 1);
}

#[test]
fn rejects_unimplemented_clock_imports_and_incorrect_now_signature() {
    const WALL_CLOCK: &str = "wasi:clocks/wall-clock@0.2.0";
    const RESOLUTION: &str = "resolution";
    for (interface, member) in [(MONOTONIC_CLOCK, RESOLUTION), (WALL_CLOCK, NOW)] {
        let module = clock_program(interface, member, ValType::I64);
        let error = run(&module, host()).unwrap_err();
        assert_eq!(error, format!("unsupported import {interface}#{member}"));
    }
    // This module validates, but the host import has a 64-bit return type.
    let module = clock_program(MONOTONIC_CLOCK, NOW, ValType::I32);
    let error = run(&module, host()).unwrap_err();
    assert!(error.starts_with("instantiate:"), "{error}");
}

#[test]
fn rejects_a_general_component_even_when_its_first_module_is_runnable() {
    let module = program(false, false);
    assert_eq!(run(&module, host()).unwrap(), PAGES as i32);
    let mut component = Component::new();
    for data in [&module, &Module::new().finish()] {
        component.section(&RawSection {
            id: ComponentSectionId::CoreModule.into(),
            data,
        });
    }
    let error = run(&component.finish(), host()).unwrap_err();
    assert!(error.contains("unsupported composition"), "{error}");
}

#[test]
fn enforces_the_bootstrap_linear_memory_limit() {
    const PAGE_BYTES: usize = 65536;
    let bytes = program(false, false);
    let minimum = PAGES as usize * PAGE_BYTES;
    assert!(run_with_limit(&bytes, host(), Some(minimum - 1)).is_err());
    assert_eq!(
        run_with_limit(&bytes, host(), Some(minimum)).unwrap(),
        PAGES as i32
    );
}

#[test]
fn allows_large_stage2_frames_while_bounding_the_value_stack() {
    // Keep the call depth below Wasmi's recursion limit. Generated Stage 2
    // functions reserve a large frame even for a shallow recursive walk.
    const LOCALS: u32 = 4096;
    const ENTRY: u32 = 0;
    const WALK: u32 = 1;
    const DEPTH_ARG: u32 = 0;
    fn walk(depth: i32) -> Vec<u8> {
        let mut types = TypeSection::new();
        types.ty().function([], [ValType::I32]);
        types.ty().function([ValType::I32], [ValType::I32]);
        let mut functions = FunctionSection::new();
        functions.function(ENTRY).function(WALK);
        let mut exports = ExportSection::new();
        exports.export(RUN_EXPORT, ExportKind::Func, ENTRY);
        let mut code = CodeSection::new();
        let mut entry = Function::new([]);
        entry.instruction(&Instruction::I32Const(depth));
        entry.instruction(&Instruction::Call(WALK));
        entry.instruction(&Instruction::End);
        code.function(&entry);
        let mut step = Function::new([(LOCALS, ValType::I64)]);
        step.instruction(&Instruction::LocalGet(DEPTH_ARG));
        step.instruction(&Instruction::If(wasm_encoder::BlockType::Result(
            ValType::I32,
        )));
        step.instruction(&Instruction::LocalGet(DEPTH_ARG));
        step.instruction(&Instruction::I32Const(1));
        step.instruction(&Instruction::I32Sub);
        step.instruction(&Instruction::Call(WALK));
        step.instruction(&Instruction::I32Const(1));
        step.instruction(&Instruction::I32Add);
        step.instruction(&Instruction::Else);
        step.instruction(&Instruction::LocalGet(LOCALS));
        step.instruction(&Instruction::I32WrapI64);
        step.instruction(&Instruction::End);
        step.instruction(&Instruction::End);
        code.function(&step);
        let mut module = Module::new();
        module
            .section(&types)
            .section(&functions)
            .section(&exports)
            .section(&code);
        module.finish()
    }
    const SHALLOW: i32 = 64;
    const DEEP: i32 = 768;
    assert_eq!(run(&walk(SHALLOW), host()).unwrap(), SHALLOW);
    let error = run(&walk(DEEP), host()).unwrap_err();
    assert!(error.contains("call stack exhausted"), "{error}");
}

#[test]
fn rejects_even_an_unused_vcl_import() {
    let error = run(&program(true, false), host()).unwrap_err();
    assert!(
        error.contains(VCL) && error.contains(VCL_DATA_NEW),
        "{error}"
    );
}

#[test]
fn rejects_shared_memory_without_invoking_a_threaded_engine() {
    let error = run(&program(false, true), host()).unwrap_err();
    assert!(
        error.contains("shared") || error.contains("threads"),
        "{error}"
    );
}
