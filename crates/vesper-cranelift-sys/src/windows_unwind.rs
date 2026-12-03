//! Windows x64 COFF unwind records for compiled native functions.
use cranelift_codegen::{
    CodegenError, Context,
    isa::{TargetIsa, unwind::UnwindInfo},
};
use cranelift_module::FuncId;
use cranelift_object::{
    ObjectProduct,
    object::{
        self, SectionKind,
        write::{Relocation, SymbolSection},
    },
};

/// A defined function and its Windows x64 prologue description.
pub struct Unwound {
    pub id: FuncId,
    pub name: String,
    pub info: Option<Vec<u8>>,
}

impl Unwound {
    /// Read the code generator's prologue description before clearing the context.
    pub fn from_context(
        id: FuncId,
        name: String,
        ctx: &Context,
        isa: &dyn TargetIsa,
    ) -> Result<Self, CodegenError> {
        let compiled = ctx.compiled_code().ok_or_else(|| {
            CodegenError::Unsupported(format!("{name}: no compiled code after definition"))
        })?;
        let info = match compiled.create_unwind_info(isa)? {
            Some(UnwindInfo::WindowsX64(info)) => {
                let mut bytes = vec![0; info.emit_size()];
                info.emit(&mut bytes);
                Some(bytes)
            }
            None => None,
            Some(_) => {
                return Err(CodegenError::Unsupported(format!(
                    "{name}: Cranelift produced non-Windows unwind information"
                )));
            }
        };
        Ok(Self { id, name, info })
    }
}

#[derive(Debug)]
pub struct UnwindTableError {
    pub function: String,
    pub reason: String,
}

const RVA_BYTES: usize = std::mem::size_of::<u32>();
const UNWIND_ALIGNMENT: u64 = RVA_BYTES as u64;
const END_ADDRESS_OFFSET: u64 = RVA_BYTES as u64;
const UNWIND_DATA_OFFSET: u64 = END_ADDRESS_OFFSET + RVA_BYTES as u64;
/// Size in bytes of one `RUNTIME_FUNCTION` (`BeginAddress`, `EndAddress`,
/// `UnwindData`, each an image-relative `u32`).
pub const RUNTIME_FUNCTION_SIZE: usize = UNWIND_DATA_OFFSET as usize + RVA_BYTES;

/// Write `.xdata` (one `UNWIND_INFO` per function) and `.pdata` (one
/// `RUNTIME_FUNCTION` per function, sorted by address) into `product`.
pub fn write_unwind_tables(
    product: &mut ObjectProduct,
    functions: &[Unwound],
) -> Result<usize, UnwindTableError> {
    let mut rows = Vec::new();
    for f in functions {
        let Some((symbol, true)) = product.functions[f.id] else {
            return Err(UnwindTableError {
                function: f.name.clone(),
                reason: "function symbol is not defined in the object".into(),
            });
        };
        let sym = product.object.symbol(symbol);
        let SymbolSection::Section(section) = sym.section else {
            return Err(UnwindTableError {
                function: f.name.clone(),
                reason: "function symbol has no section".into(),
            });
        };
        let (start, size) = (sym.value, sym.size);
        if size == 0 || size > u64::from(u32::MAX) {
            return Err(UnwindTableError {
                function: f.name.clone(),
                reason: format!("invalid code size {size}"),
            });
        }
        match &f.info {
            Some(info) => rows.push((section, start, symbol, size, info, f.name.as_str())),
            // Cranelift only omits unwind information for frameless leaf
            // functions, which Windows unwinds without a table entry.
            None => continue,
        }
    }
    if rows.is_empty() {
        return Ok(0);
    }
    rows.sort_by_key(|r| (r.0, r.1));
    let obj = &mut product.object;
    let xdata = obj.add_section(Vec::new(), b".xdata".to_vec(), SectionKind::ReadOnlyData);
    let pdata = obj.add_section(Vec::new(), b".pdata".to_vec(), SectionKind::ReadOnlyData);
    let xdata_symbol = obj.section_symbol(xdata);
    let addr32nb = object::RelocationFlags::Coff {
        typ: object::pe::IMAGE_REL_AMD64_ADDR32NB,
    };
    for (_, _, symbol, size, info, name) in &rows {
        let unwind_offset = obj.append_section_data(xdata, info, UNWIND_ALIGNMENT);
        let row = obj.append_section_data(pdata, &[0; RUNTIME_FUNCTION_SIZE], UNWIND_ALIGNMENT);
        let relocations = [
            (row, *symbol, 0),
            (row + END_ADDRESS_OFFSET, *symbol, *size as i64),
            (row + UNWIND_DATA_OFFSET, xdata_symbol, unwind_offset as i64),
        ];
        for (offset, symbol, addend) in relocations {
            obj.add_relocation(
                pdata,
                Relocation {
                    offset,
                    symbol,
                    addend,
                    flags: addr32nb,
                },
            )
            .map_err(|e| UnwindTableError {
                function: (*name).to_string(),
                reason: e.to_string(),
            })?;
        }
    }
    Ok(rows.len())
}
