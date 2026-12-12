use super::{
    ACTUAL, FIXUP_OFFSET, SHIM, TABLE, TRAMPOLINE_TABLE_INDEX, UNSUPPORTED, fixups, trampolines,
};
use wasm_encoder::{
    CodeSection, ConstExpr, ElementSection, Elements, EntityType, ExportKind, ExportSection,
    Function, FunctionSection, ImportSection, Instruction, Module, RefType, TableSection,
    TableType, TypeSection,
};
use wasmi::{
    Engine, Func, Instance, Store,
    errors::{ErrorKind, InstantiationError},
};

const SLOTS: u32 = 2;
const FUNCTION_TYPE: u32 = 0;

// Build a real pair of adapters with matching table limits. A maximum of
// SLOTS keeps even the undersized tables growable to the required size.
fn adapters(initial: u32, table_index: Option<u32>) -> (Vec<u8>, Vec<u8>) {
    let mut types = TypeSection::new();
    types.ty().function([], []);
    let mut functions = FunctionSection::new();
    let mut tables = TableSection::new();
    let table = TableType {
        element_type: RefType::FUNCREF,
        table64: false,
        minimum: initial.into(),
        maximum: Some(SLOTS.into()),
        shared: false,
    };
    tables.table(table);
    let mut exports = ExportSection::new();
    let mut code = CodeSection::new();
    let mut imports = ImportSection::new();
    for slot in 0..SLOTS {
        functions.function(FUNCTION_TYPE);
        let mut body = Function::new([]);
        body.instruction(&Instruction::I32Const(slot as i32));
        body.instruction(&Instruction::CallIndirect {
            type_index: FUNCTION_TYPE,
            table_index: TRAMPOLINE_TABLE_INDEX,
        });
        body.instruction(&Instruction::End);
        code.function(&body);
        exports.export(&slot.to_string(), ExportKind::Func, slot);
        imports.import(
            ACTUAL,
            &slot.to_string(),
            EntityType::Function(FUNCTION_TYPE),
        );
    }
    exports.export(TABLE, ExportKind::Table, TRAMPOLINE_TABLE_INDEX);
    imports.import(SHIM, TABLE, EntityType::Table(table));
    let mut elements = ElementSection::new();
    elements.active(
        table_index,
        &ConstExpr::i32_const(FIXUP_OFFSET),
        Elements::Functions((0..SLOTS).collect()),
    );
    let mut shim = Module::new();
    shim.section(&types)
        .section(&functions)
        .section(&tables)
        .section(&exports)
        .section(&code);
    let mut fixup = Module::new();
    fixup.section(&types).section(&imports).section(&elements);
    (shim.finish(), fixup.finish())
}

// Compare the shortcut against actual core-module instantiation. Both
// modules validate even when the active segment will trap.
fn check_bounds(initial: u32, table_index: Option<u32>, fits: bool) {
    let (shim, fixup) = adapters(initial, table_index);
    fixups(&fixup, SLOTS).unwrap();
    let engine = Engine::default();
    let mut store = Store::new(&engine, ());
    let module = wasmi::Module::new(&engine, &shim[..]).unwrap();
    let instance = Instance::new(&mut store, &module, &[]).unwrap();
    let mut imports: Vec<_> = (0..SLOTS)
        .map(|_| Func::wrap(&mut store, || {}).into())
        .collect();
    imports.push(instance.get_table(&store, TABLE).unwrap().into());
    let module = wasmi::Module::new(&engine, &fixup[..]).unwrap();
    let instantiated = Instance::new(&mut store, &module, &imports);
    if fits {
        instantiated.unwrap();
        assert_eq!(trampolines(&shim).unwrap(), SLOTS);
    } else {
        assert!(matches!(
            instantiated.unwrap_err().kind(),
            ErrorKind::Instantiation(InstantiationError::ElementSegmentDoesNotFit {
                len: SLOTS,
                ..
            })
        ));
        assert_eq!(trampolines(&shim).unwrap_err(), UNSUPPORTED);
    }
}

#[test]
fn rejects_empty_and_partially_sized_trampoline_tables() {
    check_bounds(0, None, false);
    check_bounds(SLOTS - 1, Some(TRAMPOLINE_TABLE_INDEX), false);
}

#[test]
fn accepts_a_segment_filling_the_initial_table() {
    check_bounds(SLOTS, None, true);
    check_bounds(SLOTS, Some(TRAMPOLINE_TABLE_INDEX), true);
}
