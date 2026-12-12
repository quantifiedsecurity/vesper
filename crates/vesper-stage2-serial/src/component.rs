//! Check the serial ABI before extracting a core module. A general component
//! may run other code during instantiation or lift an entirely different
//! entry point. Never bypass that code by running its first module.

use crate::{MONOTONIC_CLOCK, NOW, RUN_EXPORT, wasi};
use wasmparser::{
    CanonicalFunction, CanonicalOption, ComponentAlias, ComponentExternalKind as Kind,
    ComponentInstance, ComponentTypeRef, ExternalKind, Instance, Operator, Parser, Payload,
    TypeRef, Validator,
};

const RUN: &str = "wasi:cli/run@0.2.0";
const ENTRY: &str = "vesper:program/entry@0.1.0";
const MAIN_EXPORT: &str = "vesper:program/entry@0.1.0#main";
const IO_ERROR: &str = "wasi:io/error@0.2.0";
const WALL_CLOCK: &str = "wasi:clocks/wall-clock@0.2.0";
const TABLE: &str = "$imports";
const TRAMPOLINE_TABLE_INDEX: u32 = 0;
const ACTUAL: &str = "actual";
const SHIM: &str = "shim";
const UNSUPPORTED: &str = "unsupported composition: expected a serial Stage 2 WASI command";

fn is_wasi(name: &str) -> bool {
    matches!(
        name,
        wasi::ENVIRONMENT
            | wasi::PREOPENS
            | wasi::TYPES
            | wasi::STDOUT
            | wasi::STDERR
            | wasi::STREAMS
            | MONOTONIC_CLOCK
    )
}

pub(super) fn is_wasi_function(interface: &str, name: &str) -> bool {
    is_wasi(interface) && (interface != MONOTONIC_CLOCK || name == NOW)
}

fn require(valid: bool) -> Result<(), String> {
    valid.then_some(()).ok_or_else(|| UNSUPPORTED.to_owned())
}

// @vesper/wit-component emits the program, an indirect call table for
// imports needing the guest's memory, then a module populating that table.
const PROGRAM: u32 = 0;
const TRAMPOLINES: u32 = 1;
const FIXUPS: u32 = 2;
const FIXUP_ARGS: usize = 2;
const FIXUP_OFFSET: i32 = 0;
const DROP_PREFIX: &str = "[resource-drop]";

// A component can bind same-signature imports to different functions. Trace
// each through the generated table so the direct linker cannot silently
// change the command (for example by interchanging stderr and stdout).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Binding<'a> {
    Program(&'a str),
    Slot(u32),
    Wasi(&'a str, &'a str),
    ResourceDrop(&'a str, &'a str),
}

#[derive(Default)]
struct Wiring<'a> {
    modules: Vec<&'a [u8]>,
    instances: Vec<Instance<'a>>,
    aliases: Vec<Binding<'a>>,
    lifted: Vec<Binding<'a>>,
    types: Vec<Option<(&'a str, &'a str)>>,
    interfaces: Vec<&'a str>,
    exports: Vec<&'a str>,
    program: Option<u32>,
    table: Option<u32>,
    actual: Option<u32>,
}

impl<'a> Wiring<'a> {
    fn instance(&mut self, item: Instance<'a>) -> Result<(), String> {
        let index = self.instances.len() as u32;
        if let Instance::Instantiate { module_index, args } = &item {
            match *module_index {
                TRAMPOLINES if self.table.is_none() && args.is_empty() => self.table = Some(index),
                PROGRAM if self.program.is_none() => {
                    for arg in args {
                        require(is_wasi(arg.name))?;
                        require(matches!(
                            self.instances.get(arg.index as usize),
                            Some(Instance::FromExports(_))
                        ))?;
                    }
                    self.program = Some(index);
                }
                FIXUPS if self.actual.is_none() && args.len() == FIXUP_ARGS => {
                    require(
                        args.iter()
                            .any(|a| a.name == SHIM && Some(a.index) == self.table),
                    )?;
                    self.actual = Some(
                        args.iter()
                            .find(|a| a.name == ACTUAL)
                            .ok_or(UNSUPPORTED)?
                            .index,
                    );
                }
                _ => return Err(UNSUPPORTED.into()),
            }
        }
        self.instances.push(item);
        Ok(())
    }

    fn imports(&self, slots: u32) -> Result<(), String> {
        let Some(Instance::Instantiate { args, .. }) = self
            .instances
            .get(self.program.ok_or(UNSUPPORTED)? as usize)
        else {
            return Err(UNSUPPORTED.into());
        };
        let Some(Instance::FromExports(entries)) =
            self.instances.get(self.actual.ok_or(UNSUPPORTED)? as usize)
        else {
            return Err(UNSUPPORTED.into());
        };
        require(entries.len() == slots as usize)?;
        for arg in args {
            let Some(Instance::FromExports(exports)) = self.instances.get(arg.index as usize)
            else {
                return Err(UNSUPPORTED.into());
            };
            for export in exports {
                require(export.kind == ExternalKind::Func)?;
                let mut source = *self.aliases.get(export.index as usize).ok_or(UNSUPPORTED)?;
                if let Binding::Slot(slot) = source {
                    let entry = entries.get(slot as usize).ok_or(UNSUPPORTED)?;
                    require(entry.kind == ExternalKind::Func && entry.name.parse() == Ok(slot))?;
                    source = *self.aliases.get(entry.index as usize).ok_or(UNSUPPORTED)?;
                }
                let expected = match export.name.strip_prefix(DROP_PREFIX) {
                    Some(resource) => Binding::ResourceDrop(arg.name, resource),
                    None => Binding::Wasi(arg.name, export.name),
                };
                require(source == expected)?;
            }
        }
        Ok(())
    }

    fn alias(&mut self, alias: ComponentAlias<'a>) -> Result<(), String> {
        match alias {
            ComponentAlias::CoreInstanceExport {
                kind,
                instance_index,
                name,
            } => {
                if Some(instance_index) == self.program {
                    match kind {
                        ExternalKind::Memory if name == wasi::MEMORY_EXPORT => (),
                        ExternalKind::Func
                            if matches!(name, RUN_EXPORT | MAIN_EXPORT | wasi::REALLOC_EXPORT) =>
                        {
                            self.aliases.push(Binding::Program(name))
                        }
                        _ => return Err(UNSUPPORTED.into()),
                    }
                } else {
                    require(Some(instance_index) == self.table && kind == ExternalKind::Func)?;
                    self.aliases
                        .push(Binding::Slot(name.parse().map_err(|_| UNSUPPORTED)?));
                }
            }
            ComponentAlias::InstanceExport {
                kind: Kind::Func,
                instance_index,
                name,
            } => {
                let interface = self
                    .interfaces
                    .get(instance_index as usize)
                    .ok_or(UNSUPPORTED)?;
                require(is_wasi_function(interface, name))?;
                self.lifted.push(Binding::Wasi(interface, name));
            }
            ComponentAlias::InstanceExport {
                kind: Kind::Type,
                instance_index,
                name,
            } => {
                let interface = self
                    .interfaces
                    .get(instance_index as usize)
                    .ok_or(UNSUPPORTED)?;
                self.types.push(Some((interface, name)));
            }
            _ => return Err(UNSUPPORTED.into()),
        }
        Ok(())
    }

    fn canonical(&mut self, item: CanonicalFunction) -> Result<(), String> {
        match item {
            CanonicalFunction::Lower {
                func_index,
                options,
            } => {
                for option in options {
                    match option {
                        CanonicalOption::Memory(0) | CanonicalOption::UTF8 => (),
                        CanonicalOption::Realloc(index) => require(
                            self.aliases.get(index as usize)
                                == Some(&Binding::Program(wasi::REALLOC_EXPORT)),
                        )?,
                        _ => return Err(UNSUPPORTED.into()),
                    }
                }
                self.aliases
                    .push(*self.lifted.get(func_index as usize).ok_or(UNSUPPORTED)?);
            }
            CanonicalFunction::ResourceDrop { resource } => {
                let (interface, name) = self
                    .types
                    .get(resource as usize)
                    .copied()
                    .flatten()
                    .ok_or(UNSUPPORTED)?;
                self.aliases.push(Binding::ResourceDrop(interface, name));
            }
            CanonicalFunction::Lift {
                core_func_index,
                options,
                ..
            } if options.is_empty() => {
                let name = *self
                    .aliases
                    .get(core_func_index as usize)
                    .ok_or(UNSUPPORTED)?;
                require(matches!(name, Binding::Program(RUN_EXPORT | MAIN_EXPORT)))?;
                self.lifted.push(name);
            }
            _ => return Err(UNSUPPORTED.into()),
        }
        Ok(())
    }
}

/// A wrapper component must only re-export the specified lifted function.
fn export_adapter(bytes: &[u8]) -> Result<(&str, &str), String> {
    let mut parameter = None;
    let mut export = None;
    for item in Parser::new(0).parse_all(bytes) {
        match item.map_err(|e| e.to_string())? {
            Payload::Version { .. }
            | Payload::End(_)
            | Payload::CustomSection(_)
            | Payload::ComponentTypeSection(_) => (),
            Payload::ComponentImportSection(imports) => {
                for item in imports {
                    let import = item.map_err(|e| e.to_string())?;
                    require(parameter.is_none() && matches!(import.ty, ComponentTypeRef::Func(_)))?;
                    parameter = Some(import.name.name);
                }
            }
            Payload::ComponentExportSection(exports) => {
                for item in exports {
                    let item = item.map_err(|e| e.to_string())?;
                    require(export.is_none() && item.kind == Kind::Func && item.index == 0)?;
                    export = Some(item.name.name);
                }
            }
            _ => return Err(UNSUPPORTED.into()),
        }
    }
    Ok((parameter.ok_or(UNSUPPORTED)?, export.ok_or(UNSUPPORTED)?))
}

// Adapter functions can only forward their own parameters through the
// corresponding table slot. No direct calls, stores, or start functions.
fn trampolines(bytes: &[u8]) -> Result<u32, String> {
    let mut slots = 0;
    let mut table_exported = false;
    let mut initial_table_size = 0;
    for item in Parser::new(0).parse_all(bytes) {
        match item.map_err(|e| e.to_string())? {
            Payload::Version { .. }
            | Payload::End(_)
            | Payload::CustomSection(_)
            | Payload::TypeSection(_)
            | Payload::FunctionSection(_)
            | Payload::CodeSectionStart { .. } => (),
            Payload::TableSection(tables) => {
                require(tables.count() == 1)?;
                for table in tables {
                    initial_table_size = table.map_err(|e| e.to_string())?.ty.initial;
                }
            }
            Payload::ExportSection(exports) => {
                for item in exports {
                    let item = item.map_err(|e| e.to_string())?;
                    match item.kind {
                        ExternalKind::Func => require(item.name.parse() == Ok(item.index))?,
                        ExternalKind::Table
                            if item.name == TABLE && item.index == TRAMPOLINE_TABLE_INDEX =>
                        {
                            table_exported = true
                        }
                        _ => return Err(UNSUPPORTED.into()),
                    }
                }
            }
            Payload::CodeSectionEntry(body) => {
                let mut ops = body
                    .get_operators_reader()
                    .map_err(|e| e.to_string())?
                    .into_iter();
                let mut parameters = 0;
                loop {
                    match ops.next() {
                        Some(Ok(Operator::LocalGet { local_index }))
                            if local_index == parameters =>
                        {
                            parameters += 1
                        }
                        Some(Ok(Operator::I32Const { value })) if value == slots as i32 => break,
                        _ => return Err(UNSUPPORTED.into()),
                    }
                }
                require(matches!(
                    ops.next(),
                    Some(Ok(Operator::CallIndirect {
                        table_index: TRAMPOLINE_TABLE_INDEX,
                        ..
                    }))
                ))?;
                require(matches!(ops.next(), Some(Ok(Operator::End))) && ops.next().is_none())?;
                slots += 1;
            }
            _ => return Err(UNSUPPORTED.into()),
        }
    }
    // fixups() requires one active segment at offset zero with exactly
    // `slots` entries. Component validation permits an out-of-bounds segment
    // that would trap at instantiation, before any table growth is possible.
    require(table_exported && slots > 0 && u64::from(slots) <= initial_table_size)?;
    Ok(slots)
}

fn fixups(bytes: &[u8], slots: u32) -> Result<(), String> {
    let mut functions = 0;
    let mut table = false;
    let mut initialized = false;
    for item in Parser::new(0).parse_all(bytes) {
        match item.map_err(|e| e.to_string())? {
            Payload::Version { .. }
            | Payload::End(_)
            | Payload::CustomSection(_)
            | Payload::TypeSection(_) => (),
            Payload::ImportSection(imports) => {
                for item in imports.into_imports() {
                    let item = item.map_err(|e| e.to_string())?;
                    match item.ty {
                        TypeRef::Func(_)
                            if item.module == ACTUAL && item.name.parse() == Ok(functions) =>
                        {
                            functions += 1
                        }
                        TypeRef::Table(_)
                            if item.module == SHIM && item.name == TABLE && !table =>
                        {
                            table = true
                        }
                        _ => return Err(UNSUPPORTED.into()),
                    }
                }
            }
            Payload::ElementSection(elements) => {
                for item in elements {
                    let element = item.map_err(|e| e.to_string())?;
                    let wasmparser::ElementKind::Active {
                        table_index,
                        offset_expr,
                    } = element.kind
                    else {
                        return Err(UNSUPPORTED.into());
                    };
                    require(
                        !initialized && matches!(table_index, None | Some(TRAMPOLINE_TABLE_INDEX)),
                    )?;
                    let mut offset = offset_expr.get_operators_reader().into_iter();
                    require(
                        matches!(
                            offset.next(),
                            Some(Ok(Operator::I32Const {
                                value: FIXUP_OFFSET
                            }))
                        ) && matches!(offset.next(), Some(Ok(Operator::End))),
                    )?;
                    let wasmparser::ElementItems::Functions(rows) = element.items else {
                        return Err(UNSUPPORTED.into());
                    };
                    require(
                        rows.count() == slots
                            && rows
                                .into_iter()
                                .zip(0..)
                                .all(|(item, index)| item.ok() == Some(index)),
                    )?;
                    initialized = true;
                }
            }
            _ => return Err(UNSUPPORTED.into()),
        }
    }
    require(table && initialized && functions == slots)
}

fn section(bytes: &[u8], range: std::ops::Range<u64>) -> Result<&[u8], String> {
    let start = usize::try_from(range.start).map_err(|_| UNSUPPORTED)?;
    let end = usize::try_from(range.end).map_err(|_| UNSUPPORTED)?;
    bytes.get(start..end).ok_or_else(|| UNSUPPORTED.to_owned())
}

pub(super) fn command_module(bytes: &[u8]) -> Result<&[u8], String> {
    if Parser::is_core_wasm(bytes) {
        // Wasmi validates bare modules and resolves every import.
        return Ok(bytes);
    }
    Validator::new()
        .validate_all(bytes)
        .map_err(|e| format!("invalid component: {e}"))?;
    let mut wiring = Wiring::default();
    let mut adapters = Vec::new();
    let mut depth = 0;
    for item in Parser::new(0).parse_all(bytes) {
        let item = item.map_err(|e| e.to_string())?;
        if depth != 0 {
            match item {
                Payload::End(_) => depth -= 1,
                Payload::ModuleSection { .. }
                | Payload::ComponentSection { .. }
                | Payload::StartSection { .. }
                | Payload::ComponentStartSection { .. } => return Err(UNSUPPORTED.into()),
                _ => (),
            }
            continue;
        }
        match item {
            Payload::Version { .. } | Payload::End(_) | Payload::CustomSection(_) => (),
            Payload::ComponentTypeSection(types) => {
                wiring.types.extend((0..types.count()).map(|_| None));
            }
            Payload::ModuleSection {
                unchecked_range, ..
            } => {
                wiring.modules.push(section(bytes, unchecked_range)?);
                depth += 1;
            }
            Payload::ComponentSection {
                unchecked_range, ..
            } => {
                adapters.push(export_adapter(section(bytes, unchecked_range)?)?);
                depth += 1;
            }
            Payload::ComponentImportSection(imports) => {
                for item in imports {
                    let item = item.map_err(|e| e.to_string())?;
                    let name = item.name.name;
                    require(matches!(item.ty, ComponentTypeRef::Instance(_)))?;
                    require(is_wasi(name) || matches!(name, IO_ERROR | WALL_CLOCK))?;
                    wiring.interfaces.push(name);
                }
            }
            Payload::InstanceSection(instances) => {
                for item in instances {
                    wiring.instance(item.map_err(|e| e.to_string())?)?;
                }
            }
            Payload::ComponentAliasSection(aliases) => {
                for item in aliases {
                    wiring.alias(item.map_err(|e| e.to_string())?)?;
                }
            }
            Payload::ComponentCanonicalSection(functions) => {
                for item in functions {
                    wiring.canonical(item.map_err(|e| e.to_string())?)?;
                }
            }
            Payload::ComponentInstanceSection(instances) => {
                for item in instances {
                    let ComponentInstance::Instantiate {
                        component_index,
                        args,
                    } = item.map_err(|e| e.to_string())?
                    else {
                        return Err(UNSUPPORTED.into());
                    };
                    let (parameter, export) =
                        *adapters.get(component_index as usize).ok_or(UNSUPPORTED)?;
                    let [argument] = args.as_ref() else {
                        return Err(UNSUPPORTED.into());
                    };
                    require(argument.name == parameter && argument.kind == Kind::Func)?;
                    let function = *wiring
                        .lifted
                        .get(argument.index as usize)
                        .ok_or(UNSUPPORTED)?;
                    let interface = match (export, function) {
                        ("run", Binding::Program(RUN_EXPORT)) => RUN,
                        ("main", Binding::Program(MAIN_EXPORT)) => ENTRY,
                        _ => return Err(UNSUPPORTED.into()),
                    };
                    wiring.interfaces.push(interface);
                }
            }
            Payload::ComponentExportSection(exports) => {
                for item in exports {
                    let item = item.map_err(|e| e.to_string())?;
                    let name = item.name.name;
                    require(item.kind == Kind::Instance && matches!(name, RUN | ENTRY))?;
                    require(wiring.interfaces.get(item.index as usize) == Some(&name))?;
                    wiring.exports.push(name);
                    wiring.interfaces.push(name);
                }
            }
            _ => return Err(UNSUPPORTED.into()),
        }
    }
    let [program, trampoline, fixup] = wiring.modules.as_slice() else {
        return Err(UNSUPPORTED.into());
    };
    require(wiring.table.is_some())?;
    require(
        adapters.len() == wiring.exports.len()
            && wiring.exports.contains(&RUN)
            && wiring.exports.contains(&ENTRY),
    )?;
    let slots = trampolines(trampoline)?;
    fixups(fixup, slots)?;
    wiring.imports(slots)?;
    Ok(program)
}

#[cfg(test)]
mod tests;
