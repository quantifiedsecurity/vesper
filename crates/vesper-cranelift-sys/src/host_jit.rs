//! Collect native function and data definitions and link them into the host process.
use cranelift_codegen::binemit::Reloc;
use cranelift_codegen::ir;
use cranelift_module::ModuleDeclarations;
use cranelift_module::ModuleRelocTarget;
use cranelift_module::{FuncId, Linkage, Module};
use std::collections::HashMap;
use vesper_native_link as host;

pub fn host_declaration((symbol, linkage): (String, Linkage)) -> host::Declaration {
    let linkage = match linkage {
        Linkage::Import => host::Linkage::Import,
        Linkage::Local => host::Linkage::Local,
        Linkage::Preemptible => host::Linkage::Preemptible,
        Linkage::Hidden => host::Linkage::Hidden,
        Linkage::Export => host::Linkage::Export,
    };
    host::Declaration { symbol, linkage }
}

fn host_relocation(reloc: cranelift_module::ModuleReloc) -> Result<host::Relocation, String> {
    let kind = match reloc.kind {
        Reloc::Abs4 => host::Kind::Abs4,
        Reloc::Abs8 => host::Kind::Abs8,
        Reloc::X86PCRel4 => host::Kind::X86PCRel4,
        Reloc::X86CallPCRel4 => host::Kind::X86CallPCRel4,
        Reloc::X86CallPLTRel4 => host::Kind::X86CallPLTRel4,
        Reloc::X86GOTPCRel4 => host::Kind::X86GOTPCRel4,
        Reloc::Arm64Call => host::Kind::Arm64Call,
        Reloc::Aarch64AdrPrelPgHi21 => host::Kind::Aarch64AdrPrelPgHi21,
        Reloc::Aarch64AddAbsLo12Nc => host::Kind::Aarch64AddAbsLo12Nc,
        Reloc::Aarch64AdrGotPage21 => host::Kind::Aarch64AdrGotPage21,
        Reloc::Aarch64Ld64GotLo12Nc => host::Kind::Aarch64Ld64GotLo12Nc,
        Reloc::RiscvCallPlt => host::Kind::RiscvCallPlt,
        Reloc::S390xPCRel32Dbl => host::Kind::S390xPCRel32Dbl,
        Reloc::S390xPLTRel32Dbl => host::Kind::S390xPLTRel32Dbl,
        other => return Err(format!("unsupported native batch relocation {other:?}")),
    };
    let target = match reloc.name {
        ModuleRelocTarget::User { namespace, index } => {
            host::Target::User([namespace as usize, index as usize])
        }
        ModuleRelocTarget::FunctionOffset(id, offset) => {
            host::Target::FunctionOffset([id.as_u32() as usize, offset as usize])
        }
        ModuleRelocTarget::LibCall(name) => host::Target::Libcall(name.to_string()),
        ModuleRelocTarget::KnownSymbol(name) => {
            return Err(format!("unsupported native batch symbol {name:?}"));
        }
    };
    Ok(host::Relocation {
        kind,
        target,
        offset: reloc.offset as usize,
        addend: reloc.addend,
    })
}

pub fn host_function(function: BatchFunction) -> Result<host::Function, String> {
    let relocs = function
        .relocs
        .into_iter()
        .map(host_relocation)
        .collect::<Result<_, _>>()?;
    Ok(host::Function {
        func_id: function.func_id as usize,
        alignment: usize::try_from(function.alignment)
            .map_err(|_| "native batch function alignment")?,
        code: function.code,
        relocs,
    })
}

/// Captures host code before resolving forward references and sealing the image.
pub struct HostModule {
    isa: cranelift_codegen::isa::OwnedTargetIsa,
    declarations: cranelift_module::ModuleDeclarations,
    pub functions: Vec<BatchFunction>,
    data: Vec<(cranelift_module::DataId, cranelift_module::DataDescription)>,
    defined_functions: std::collections::HashSet<FuncId>,
    defined_data: std::collections::HashSet<cranelift_module::DataId>,
}
impl Module for HostModule {
    fn isa(&self) -> &dyn cranelift_codegen::isa::TargetIsa {
        self.isa.as_ref()
    }
    fn declarations(&self) -> &cranelift_module::ModuleDeclarations {
        &self.declarations
    }
    fn declare_function(
        &mut self,
        name: &str,
        linkage: Linkage,
        signature: &ir::Signature,
    ) -> cranelift_module::ModuleResult<FuncId> {
        self.declarations
            .declare_function(name, linkage, signature)
            .map(|(id, _)| id)
    }
    fn declare_anonymous_function(
        &mut self,
        signature: &ir::Signature,
    ) -> cranelift_module::ModuleResult<FuncId> {
        self.declarations.declare_anonymous_function(signature)
    }
    fn declare_data(
        &mut self,
        name: &str,
        linkage: Linkage,
        writable: bool,
        tls: bool,
    ) -> cranelift_module::ModuleResult<cranelift_module::DataId> {
        self.declarations
            .declare_data(name, linkage, writable, tls)
            .map(|(id, _)| id)
    }
    fn declare_anonymous_data(
        &mut self,
        writable: bool,
        tls: bool,
    ) -> cranelift_module::ModuleResult<cranelift_module::DataId> {
        self.declarations.declare_anonymous_data(writable, tls)
    }
    fn define_function_with_control_plane(
        &mut self,
        func: FuncId,
        ctx: &mut cranelift_codegen::Context,
        ctrl_plane: &mut cranelift_codegen::control::ControlPlane,
    ) -> cranelift_module::ModuleResult<()> {
        ctx.compile(self.isa(), ctrl_plane)
            .map_err(|e| cranelift_module::ModuleError::Compilation(e.inner))?;
        let compiled = ctx.compiled_code().expect("compiled just now");
        let relocs = compiled
            .buffer
            .relocs()
            .iter()
            .map(|reloc| cranelift_module::ModuleReloc::from_mach_reloc(reloc, &ctx.func, func))
            .collect();
        self.mark_function(func)?;
        self.functions.push(BatchFunction {
            func_id: func.as_u32(),
            alignment: self.function_alignment(u64::from(compiled.buffer.alignment)),
            code: compiled.code_buffer().to_vec(),
            relocs,
        });
        Ok(())
    }
    fn define_function_bytes(
        &mut self,
        func_id: FuncId,
        alignment: u64,
        bytes: &[u8],
        relocs: &[cranelift_module::ModuleReloc],
    ) -> cranelift_module::ModuleResult<()> {
        self.mark_function(func_id)?;
        self.functions.push(BatchFunction {
            func_id: func_id.as_u32(),
            alignment: self.function_alignment(alignment),
            code: bytes.to_vec(),
            relocs: relocs.to_vec(),
        });
        Ok(())
    }
    fn define_data(
        &mut self,
        id: cranelift_module::DataId,
        data: &cranelift_module::DataDescription,
    ) -> cranelift_module::ModuleResult<()> {
        let decl = self.declarations.get_data_decl(id);
        if decl.linkage == Linkage::Import {
            return Err(cranelift_module::ModuleError::InvalidImportDefinition(
                decl.linkage_name(id).into_owned(),
            ));
        }
        if !self.defined_data.insert(id) {
            return Err(cranelift_module::ModuleError::DuplicateDefinition(
                decl.linkage_name(id).into_owned(),
            ));
        }
        self.data.push((id, data.clone()));
        Ok(())
    }
}

impl HostModule {
    // Return the same typed errors as the Module definition methods.
    #[allow(clippy::result_large_err)]
    fn mark_function(&mut self, id: FuncId) -> cranelift_module::ModuleResult<()> {
        let decl = self.declarations.get_function_decl(id);
        if decl.linkage == Linkage::Import {
            return Err(cranelift_module::ModuleError::InvalidImportDefinition(
                decl.linkage_name(id).into_owned(),
            ));
        }
        if !self.defined_functions.insert(id) {
            return Err(cranelift_module::ModuleError::DuplicateDefinition(
                decl.linkage_name(id).into_owned(),
            ));
        }
        Ok(())
    }
    fn function_alignment(&self, requested: u64) -> u64 {
        requested
            .max(self.isa.symbol_alignment())
            .max(u64::from(self.isa.function_alignment().minimum))
    }

    pub fn new(isa: cranelift_codegen::isa::OwnedTargetIsa) -> Self {
        Self {
            isa,
            declarations: Default::default(),
            functions: Vec::new(),
            data: Vec::new(),
            defined_functions: Default::default(),
            defined_data: Default::default(),
        }
    }

    /// Extract relocatable definitions for a host that provides its own memory layout.
    pub fn into_definitions(self) -> Result<(Vec<host::Function>, Vec<host::Data>), String> {
        definitions(&self.declarations, self.functions, self.data)
    }

    pub fn has_data(&self) -> bool {
        !self.data.is_empty()
    }

    pub fn link(
        self,
        imports: &std::collections::HashMap<String, *const u8>,
    ) -> Result<host::Executable, String> {
        link_parts(
            &self.declarations,
            self.functions,
            self.data,
            imports,
            &HashMap::new(),
            host::process_symbol,
        )
    }
}

/// Owns previously published images. Finalizing a second set of definitions
/// preserves pointers already returned to callers, including mutable data.
#[derive(Default)]
struct Published {
    images: Vec<host::Executable>,
    symbols: HashMap<String, (*const u8, usize)>,
    functions: HashMap<FuncId, *const u8>,
    explicit_imports_only: bool,
}

/// A module that can publish further definitions while previously returned
/// addresses remain callable.
pub struct Jit {
    pub module: HostModule,
    published: Published,
    imports: HashMap<String, *const u8>,
}

impl Jit {
    pub fn new(
        isa: cranelift_codegen::isa::OwnedTargetIsa,
        imports: HashMap<String, *const u8>,
    ) -> Self {
        Self {
            module: HostModule::new(isa),
            published: Published::default(),
            imports,
        }
    }
    pub fn finalize(&mut self) -> Result<(), String> {
        self.published.finalize(&mut self.module, &self.imports)
    }
    pub(crate) fn require_explicit_imports(&mut self) {
        self.published.explicit_imports_only = true;
    }
    pub fn function(&self, id: FuncId) -> Result<*const u8, String> {
        self.published
            .function(id)
            .ok_or_else(|| "function is not finalized".into())
    }
}
impl std::ops::Deref for Jit {
    type Target = HostModule;
    fn deref(&self) -> &HostModule {
        &self.module
    }
}
impl std::ops::DerefMut for Jit {
    fn deref_mut(&mut self) -> &mut HostModule {
        &mut self.module
    }
}

impl Published {
    pub fn finalize(
        &mut self,
        module: &mut HostModule,
        imports: &HashMap<String, *const u8>,
    ) -> Result<(), String> {
        if module.functions.is_empty() && module.data.is_empty() {
            return Ok(());
        }
        let image = link_parts(
            &module.declarations,
            module.functions.clone(),
            module.data.clone(),
            imports,
            &self.symbols,
            if self.explicit_imports_only {
                |_| None
            } else {
                host::process_symbol
            },
        )?;
        let mut symbols = Vec::new();
        let mut functions = Vec::new();
        for f in &module.functions {
            let id = FuncId::from_u32(f.func_id);
            let address = image.function(f.func_id as usize)?;
            symbols.push((
                module
                    .declarations
                    .get_function_decl(id)
                    .linkage_name(id)
                    .into_owned(),
                (address, f.code.len()),
            ));
            functions.push((id, address));
        }
        for (id, _) in &module.data {
            symbols.push((
                module
                    .declarations
                    .get_data_decl(*id)
                    .linkage_name(*id)
                    .into_owned(),
                (image.data(id.as_u32() as usize)?, 0),
            ));
        }
        self.images.push(image);
        self.functions.extend(functions);
        self.symbols.extend(symbols);
        module.functions.clear();
        module.data.clear();
        Ok(())
    }

    pub fn function(&self, id: FuncId) -> Option<*const u8> {
        self.functions.get(&id).copied()
    }
}

fn link_parts(
    all: &ModuleDeclarations,
    functions: Vec<BatchFunction>,
    data: Vec<(cranelift_module::DataId, cranelift_module::DataDescription)>,
    imports: &HashMap<String, *const u8>,
    published: &HashMap<String, (*const u8, usize)>,
    process_symbol: fn(&str) -> Option<usize>,
) -> Result<host::Executable, String> {
    let declare = |name: String, linkage| {
        host_declaration((
            name.clone(),
            if published.contains_key(&name) {
                Linkage::Import
            } else {
                linkage
            },
        ))
    };
    let declarations = all
        .get_functions()
        .map(|(id, d)| declare(d.linkage_name(id).into_owned(), d.linkage))
        .collect::<Vec<_>>();
    let data_declarations = all
        .get_data_objects()
        .map(|(id, d)| declare(d.linkage_name(id).into_owned(), d.linkage))
        .collect::<Vec<_>>();
    let (functions, data) = definitions(all, functions, data)?;
    host::Executable::link_with_sizes(
        &declarations,
        &functions,
        &data_declarations,
        &data,
        |name| {
            published
                .get(name)
                .map(|&(ptr, size)| (ptr as usize, size))
                .or_else(|| imports.get(name).map(|ptr| (*ptr as usize, 0)))
                .or_else(|| process_symbol(name).map(|address| (address, 0)))
        },
    )
}
fn definitions(
    all: &ModuleDeclarations,
    functions: Vec<BatchFunction>,
    data: Vec<(cranelift_module::DataId, cranelift_module::DataDescription)>,
) -> Result<(Vec<host::Function>, Vec<host::Data>), String> {
    let functions = functions
        .into_iter()
        .map(host_function)
        .collect::<Result<Vec<_>, _>>()?;
    let pointer_bytes = size_of::<usize>();
    let pointer_reloc = if pointer_bytes == size_of::<u64>() {
        Reloc::Abs8
    } else {
        Reloc::Abs4
    };
    let data = data
        .into_iter()
        .map(|(id, description)| {
            let declaration = all.get_data_decl(id);
            if declaration.tls {
                return Err("thread-local data requires a TLS runtime".to_owned());
            }
            let relocs = description
                .all_relocs(pointer_reloc)
                .map(host_relocation)
                .collect::<Result<_, _>>()?;
            let bytes = match description.init {
                cranelift_module::Init::Bytes { contents } => contents.into_vec(),
                cranelift_module::Init::Zeros { size } => vec![0; size],
                cranelift_module::Init::Uninitialized => {
                    return Err("uninitialized native data definition".to_owned());
                }
            };
            let alignment = usize::try_from(description.align.unwrap_or(pointer_bytes as u64))
                .map_err(|_| "native data alignment")?;
            Ok(host::Data {
                id: id.as_u32() as usize,
                alignment,
                writable: declaration.writable,
                relocs,
                bytes,
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    Ok((functions, data))
}

/// One function of a batch, compiled to host machine code but not loaded:
/// its bytes, its relocations and how it is declared.
#[derive(Clone)]
pub struct BatchFunction {
    /// The module's function id (`u0:<index>` in its relocations).
    pub func_id: u32,
    pub alignment: u64,
    pub code: Vec<u8>,
    pub relocs: Vec<cranelift_module::ModuleReloc>,
}

#[cfg(all(test, target_arch = "x86_64"))]
mod tests {
    use super::*;
    use cranelift_codegen::{isa, settings};
    use cranelift_module::{DataDescription, ModuleReloc};

    #[test]
    fn later_publications_reuse_live_data_and_keep_function_addresses() {
        let isa = isa::lookup("x86_64-unknown-linux-gnu".parse().unwrap())
            .unwrap()
            .finish(settings::Flags::new(settings::builder()))
            .unwrap();
        let mut module = HostModule::new(isa);
        let cell = module
            .declare_data("cell", Linkage::Local, true, false)
            .unwrap();
        let mut description = DataDescription::new();
        description.define(17u64.to_le_bytes().to_vec().into_boxed_slice());
        module.define_data(cell, &description).unwrap();
        let mut published = Published::default();
        published.finalize(&mut module, &HashMap::new()).unwrap();
        assert!(module.define_data(cell, &description).is_err());

        let mut sig = module.make_signature();
        sig.returns.push(ir::AbiParam::new(ir::types::I64));
        let addr = module
            .declare_function("addr", Linkage::Local, &sig)
            .unwrap();
        // nop; movabs rax, cell; ret
        let mut code = vec![0x90, 0x48, 0xb8];
        code.extend(0u64.to_le_bytes());
        code.push(0xc3);
        let relocation = ModuleReloc {
            offset: 3,
            kind: Reloc::Abs8,
            name: cell.into(),
            addend: 0,
        };
        module
            .define_function_bytes(addr, 1, &code, &[relocation])
            .unwrap();
        published.finalize(&mut module, &HashMap::new()).unwrap();
        let address = published.function(addr).unwrap();
        // SAFETY: the generated leaf returns the address of the live writable word.
        let call: extern "C" fn() -> *mut u64 = unsafe { std::mem::transmute(address) };
        unsafe {
            *call() = 42;
        }

        let again = module
            .declare_function("again", Linkage::Local, &sig)
            .unwrap();
        // Skip the nop in the body from a previous publication.
        let relocation = ModuleReloc {
            offset: 1,
            kind: Reloc::X86CallPCRel4,
            name: ModuleRelocTarget::FunctionOffset(addr, 1),
            addend: -4,
        };
        module
            .define_function_bytes(again, 1, &[0xe9, 0, 0, 0, 0], &[relocation])
            .unwrap();
        published.finalize(&mut module, &HashMap::new()).unwrap();
        assert_eq!(published.function(addr), Some(address));
        // SAFETY: the tail branch forwards to the same leaf with the same ABI.
        let second: extern "C" fn() -> *mut u64 =
            unsafe { std::mem::transmute(published.function(again).unwrap()) };
        assert_eq!(second(), call());
        assert_eq!(unsafe { *second() }, 42);
        let invalid = module
            .declare_function("invalid", Linkage::Local, &sig)
            .unwrap();
        let outside = ModuleReloc {
            offset: 1,
            kind: Reloc::X86CallPCRel4,
            name: ModuleRelocTarget::FunctionOffset(addr, code.len() as u32 + 1),
            addend: -4,
        };
        module
            .define_function_bytes(invalid, 1, &[0xe9, 0, 0, 0, 0], &[outside])
            .unwrap();
        assert!(published.finalize(&mut module, &HashMap::new()).is_err());
        assert_eq!(unsafe { *second() }, 42);
    }
}
