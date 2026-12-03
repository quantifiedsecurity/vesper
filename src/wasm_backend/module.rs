//! Core module assembly: type, function, table, memory, tag, global, export,
//! element and code sections in the order the binary format requires.
use std::{borrow::Cow, collections::BTreeMap};
use wasm_encoder::{
    ConstExpr, ContType, ElementSection, Elements, Encode, EntityType, ExportKind, ExportSection,
    Function, FunctionSection, GlobalSection, GlobalType, ImportSection, MemoryType, Module,
    RefType, SectionId, TableSection, TableType, TagKind, TagSection, TagType, TypeSection,
    ValType,
};

/// First byte of static data (string literals); the heap follows it.
pub(crate) const DATA_START: u64 = 16;
/// Alignment of the heap, in bytes (one value slot).
const DATA_ALIGN: usize = 8;
/// Bytes of one Wasm linear-memory page.
const PAGE_BYTES: u64 = 65536;
/// The cell stack: static memory between the data and the heap that holds
/// the cells of `inout` call arguments. Each call pushes its cells and pops
/// them after the write-back, so a heap reset in the callee never frees a
/// cell the caller still reads (#4633). 4 MiB is 524,288 eight-byte cells.
pub(crate) const CELL_STACK_BYTES: u64 = 4_194_304;
/// A small memory gives the cell stack at most this fraction of its bytes,
/// so the reservation never decides whether a program fits `max_pages`.
const CELL_STACK_SHARE: u64 = 16;
/// The cell stack pointer and limit globals follow the heap global.
pub(crate) const CELL_SP_AFTER_HEAP: u32 = 1;
pub(crate) const CELL_LIMIT_AFTER_HEAP: u32 = 2;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum TypeDef {
    Func(Vec<ValType>, Vec<ValType>),
    Cont(u32),
}

struct FuncDef {
    ty: u32,
    body: Option<Function>,
}

/// An append-only builder: every index it returns stays valid.
#[derive(Default)]
pub(crate) struct Builder {
    /// Imported functions `(module, name, type)`; they take the first
    /// function indices.
    imports: Vec<(String, String, u32)>,
    data: Vec<u8>,
    /// The global initialised to the first heap address.
    heap_global: Option<u32>,
    types: Vec<TypeDef>,
    type_index: BTreeMap<TypeDef, u32>,
    funcs: Vec<FuncDef>,
    pub(crate) func_names: Vec<String>,
    globals: Vec<(ValType, i64)>,
    table: Vec<u32>,
    declared: Vec<u32>,
    tags: Vec<u32>,
    exports: Vec<(String, ExportKind, u32)>,
}

impl Builder {
    fn intern(&mut self, def: TypeDef) -> u32 {
        if let Some(i) = self.type_index.get(&def) {
            return *i;
        }
        let i = self.types.len() as u32;
        self.types.push(def.clone());
        self.type_index.insert(def, i);
        i
    }
    pub(crate) fn func_type(&mut self, params: &[ValType], results: &[ValType]) -> u32 {
        self.intern(TypeDef::Func(params.to_vec(), results.to_vec()))
    }
    pub(crate) fn cont_type(&mut self, func: u32) -> u32 {
        self.intern(TypeDef::Cont(func))
    }
    pub(crate) fn declare(&mut self, name: &str, params: &[ValType], results: &[ValType]) -> u32 {
        let ty = self.func_type(params, results);
        self.declare_typed(name, ty)
    }
    pub(crate) fn declare_typed(&mut self, name: &str, ty: u32) -> u32 {
        self.funcs.push(FuncDef { ty, body: None });
        self.func_names.push(name.to_owned());
        (self.imports.len() + self.funcs.len() - 1) as u32
    }
    /// Import a function; all imports precede every declared function.
    pub(crate) fn import(
        &mut self,
        module: &str,
        name: &str,
        params: &[ValType],
        results: &[ValType],
    ) -> Result<u32, String> {
        if !self.funcs.is_empty() {
            return Err("imports must be declared before functions".into());
        }
        let ty = self.func_type(params, results);
        self.imports.push((module.to_owned(), name.to_owned(), ty));
        Ok((self.imports.len() - 1) as u32)
    }
    pub(crate) fn define(&mut self, index: u32, body: Function) {
        let i = index as usize - self.imports.len();
        self.funcs[i].body = Some(body);
    }
    pub(crate) fn function_count(&self) -> usize {
        self.imports.len() + self.funcs.len()
    }
    /// Append packed static string bytes; returns their address.
    pub(crate) fn packed_data(&mut self, bytes: &[u8]) -> u64 {
        let at = DATA_START + self.data.len() as u64;
        self.data.extend_from_slice(bytes);
        at
    }
    /// Append an aligned block of immutable aggregate slots.
    pub(crate) fn word_data(&mut self, words: &[u64]) -> u64 {
        if words.is_empty() {
            return 0;
        }
        self.data
            .resize(self.data.len().next_multiple_of(DATA_ALIGN), 0);
        let at = DATA_START + self.data.len() as u64;
        self.data.extend(words.iter().flat_map(|w| w.to_le_bytes()));
        at
    }
    /// Mark `global` as the heap pointer (initialised past the data).
    pub(crate) fn set_heap_global(&mut self, global: u32) {
        self.heap_global = Some(global);
    }
    /// The end of the data: the cell stack's base.
    fn data_end(&self) -> u64 {
        DATA_START + self.data.len().next_multiple_of(DATA_ALIGN) as u64
    }
    /// The cell stack's bytes under a memory of `max_pages` pages: all of
    /// [`CELL_STACK_BYTES`] unless that is over a [`CELL_STACK_SHARE`]th of it.
    fn cell_stack_bytes(max_pages: u32) -> u64 {
        let share = u64::from(max_pages) * PAGE_BYTES / CELL_STACK_SHARE;
        share.min(CELL_STACK_BYTES) / DATA_ALIGN as u64 * DATA_ALIGN as u64
    }
    pub(crate) fn heap_start(&self, max_pages: u32) -> u64 {
        if self.heap_global.is_none() {
            return self.data_end();
        }
        self.data_end() + Self::cell_stack_bytes(max_pages)
    }
    /// A mutable `i64` global with the given initial value.
    pub(crate) fn global(&mut self, init: i64) -> u32 {
        self.globals.push((ValType::I64, init));
        (self.globals.len() - 1) as u32
    }
    /// A mutable `i32` global with the given initial value.
    pub(crate) fn global_i32(&mut self, init: i32) -> u32 {
        self.globals.push((ValType::I32, i64::from(init)));
        (self.globals.len() - 1) as u32
    }
    /// Place `func` in the function table and return its slot.
    pub(crate) fn table_slot(&mut self, func: u32) -> u32 {
        self.table.push(func);
        (self.table.len() - 1) as u32
    }
    /// Declare `func` as a `ref.func` target.
    pub(crate) fn declare_ref(&mut self, func: u32) {
        if !self.declared.contains(&func) {
            self.declared.push(func);
        }
    }
    pub(crate) fn tag(&mut self, func_type: u32) -> u32 {
        self.tags.push(func_type);
        (self.tags.len() - 1) as u32
    }
    pub(crate) fn export_func(&mut self, name: &str, func: u32) {
        self.exports.push((name.to_owned(), ExportKind::Func, func));
    }

    pub(crate) fn finish(self, max_pages: u32) -> Result<Vec<u8>, String> {
        let mut module = Module::new();
        let mut types = TypeSection::new();
        for def in &self.types {
            match def {
                TypeDef::Func(params, results) => {
                    types
                        .ty()
                        .function(params.iter().copied(), results.iter().copied());
                }
                TypeDef::Cont(func) => {
                    types.ty().cont(&ContType(*func));
                }
            }
        }
        module.section(&types);
        if !self.imports.is_empty() {
            let mut imports = ImportSection::new();
            for (m, n, ty) in &self.imports {
                imports.import(m, n, EntityType::Function(*ty));
            }
            module.section(&imports);
        }
        let mut functions = FunctionSection::new();
        for f in &self.funcs {
            functions.function(f.ty);
        }
        module.section(&functions);
        let mut tables = TableSection::new();
        tables.table(TableType {
            element_type: RefType::FUNCREF,
            table64: false,
            minimum: self.table.len() as u64,
            maximum: Some(self.table.len() as u64),
            shared: false,
        });
        module.section(&tables);
        let heap_start = self.heap_start(max_pages);
        let min_pages = heap_start.div_ceil(PAGE_BYTES).max(1);
        if min_pages > u64::from(max_pages) {
            return Err("static data exceeds max_memory_pages".into());
        }
        let mut memories = wasm_encoder::MemorySection::new();
        memories.memory(MemoryType {
            minimum: min_pages,
            maximum: Some(u64::from(max_pages)),
            memory64: false,
            shared: false,
            page_size_log2: None,
        });
        module.section(&memories);
        if !self.tags.is_empty() {
            let mut tags = TagSection::new();
            for t in &self.tags {
                tags.tag(TagType {
                    kind: TagKind::Exception,
                    func_type_idx: *t,
                });
            }
            module.section(&tags);
        }
        let mut globals = GlobalSection::new();
        for (i, &(val_type, init)) in self.globals.iter().enumerate() {
            let init = if self.heap_global == Some(i as u32) {
                heap_start as i64
            } else if self.heap_global.map(|h| h + CELL_SP_AFTER_HEAP) == Some(i as u32) {
                self.data_end() as i64
            } else if self.heap_global.map(|h| h + CELL_LIMIT_AFTER_HEAP) == Some(i as u32) {
                heap_start as i64
            } else {
                init
            };
            let expr = if val_type == ValType::I32 {
                ConstExpr::i32_const(init as i32)
            } else {
                ConstExpr::i64_const(init)
            };
            globals.global(
                GlobalType {
                    val_type,
                    mutable: true,
                    shared: false,
                },
                &expr,
            );
        }
        module.section(&globals);
        let mut exports = ExportSection::new();
        exports.export("memory", ExportKind::Memory, 0);
        for (name, kind, index) in &self.exports {
            exports.export(name, *kind, *index);
        }
        module.section(&exports);
        let mut elements = ElementSection::new();
        if !self.table.is_empty() {
            elements.active(
                Some(0),
                &ConstExpr::i32_const(0),
                Elements::Functions(Cow::Borrowed(&self.table)),
            );
        }
        if !self.declared.is_empty() {
            elements.declared(Elements::Functions(Cow::Borrowed(&self.declared)));
        }
        if !elements.is_empty() {
            module.section(&elements);
        }
        // Size the code section from metadata, then encode each owned body
        // straight into the final module and release it.
        let mut bytes = module.finish();
        let mut prefix = Vec::new();
        self.funcs.len().encode(&mut prefix);
        let mut code_len = prefix.len();
        for (i, f) in self.funcs.iter().enumerate() {
            let body = f.body.as_ref().ok_or_else(|| {
                format!(
                    "function {} was declared but not defined",
                    self.func_names[i]
                )
            })?;
            prefix.clear();
            body.byte_len().encode(&mut prefix);
            code_len += prefix.len() + body.byte_len();
        }
        bytes.push(SectionId::Code.into());
        code_len.encode(&mut bytes);
        bytes.reserve(code_len);
        self.funcs.len().encode(&mut bytes);
        for body in self.funcs.into_iter().filter_map(|func| func.body) {
            body.encode(&mut bytes);
        }
        if !self.data.is_empty() {
            const ACTIVE_DEFAULT_MEMORY: u8 = 0;
            prefix.clear();
            1u32.encode(&mut prefix);
            prefix.push(ACTIVE_DEFAULT_MEMORY);
            ConstExpr::i32_const(DATA_START as i32).encode(&mut prefix);
            self.data.len().encode(&mut prefix);
            bytes.push(SectionId::Data.into());
            (prefix.len() + self.data.len()).encode(&mut bytes);
            bytes.extend_from_slice(&prefix);
            bytes.extend_from_slice(&self.data);
        }
        Ok(bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packs_static_bytes_before_an_aligned_heap() {
        let mut builder = Builder::default();
        assert_eq!(builder.packed_data(b"abc"), DATA_START);
        assert_eq!(builder.packed_data(b"def"), DATA_START + 3);
        assert_eq!(builder.data, b"abcdef");
        assert_eq!(builder.heap_start(1), DATA_START + DATA_ALIGN as u64);
    }
}
