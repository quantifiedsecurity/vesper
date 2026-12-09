//! ELF serializer swap for Linux x86-64 and AArch64 code and data.
use super::machine::{DATA_NAMESPACE, FUNCTION_NAMESPACE};
use cranelift_codegen::{
    Context,
    binemit::Reloc,
    control::ControlPlane,
    ir,
    isa::{OwnedTargetIsa, TargetIsa},
};
use cranelift_module::{
    DataDescription, DataId, FuncId, Init, Linkage, Module, ModuleDeclarations, ModuleReloc,
    ModuleRelocTarget, ModuleResult,
};
use cranelift_object::{ObjectBuilder, ObjectModule as CraneliftObject, ObjectProduct};
use object::{
    FileFlags, SymbolFlags, SymbolKind, SymbolScope,
    write::{SectionId, SymbolSection},
};
use std::{collections::HashMap, sync::OnceLock};

use super::function_cache::FunctionCache;

type Encoder = fn(&[u64], &[u8]) -> Option<Vec<u8>>;
static ENCODER: OnceLock<Encoder> = OnceLock::new();
static AARCH64_ENCODER: OnceLock<Encoder> = OnceLock::new();

pub(super) const MODULE_NAME: &str = "vesper";

/// Installs the opt-in ELF encoder. Declined objects use the existing writer.
pub fn install_object_encoder(encode: Encoder) -> Result<(), Encoder> {
    ENCODER.set(encode)
}

pub fn install_aarch64_object_encoder(encode: Encoder) -> Result<(), Encoder> {
    AARCH64_ENCODER.set(encode)
}

pub(super) fn enabled(triple: &target_lexicon::Triple) -> bool {
    use target_lexicon::{Aarch64Architecture, Architecture};
    let installed = match triple.architecture {
        Architecture::X86_64 => ENCODER.get(),
        Architecture::Aarch64(Aarch64Architecture::Aarch64) => AARCH64_ENCODER.get(),
        _ => None,
    };
    installed.is_some()
        && triple.operating_system == target_lexicon::OperatingSystem::Linux
        && triple.binary_format == target_lexicon::BinaryFormat::Elf
}

// The request tags are shared with packages/vesper-native-backend/src/elf.ves.
#[repr(u64)]
enum SymbolType {
    Local = 0,
    Export = 1,
    Undefined = 2,
    Hidden = 3,
    File = 4,
    WeakDefined = 5,
    WeakUndefined = 6,
}

#[repr(usize)]
#[derive(Clone, Copy, PartialEq, Eq)]
enum Section {
    Text = 0,
    ReadOnly = 1,
    Relro = 2,
    Data = 3,
    Bss = 4,
}

impl Section {
    const ALL: [Self; 5] = [
        Self::Text,
        Self::ReadOnly,
        Self::Relro,
        Self::Data,
        Self::Bss,
    ];

    fn name(self) -> &'static str {
        match self {
            Self::Text => ".text",
            Self::ReadOnly => ".rodata",
            Self::Relro => ".data.rel.ro",
            Self::Data => ".data",
            Self::Bss => ".bss",
        }
    }
}

#[repr(u64)]
#[derive(Clone, Copy)]
enum RelocationType {
    Absolute64 = 1,
    Relative32 = 2,
    PltRelative32 = 3,
    GotRelative32 = 4,
    ArmCall = object::elf::R_AARCH64_CALL26 as u64,
    ArmPage = object::elf::R_AARCH64_ADR_PREL_PG_HI21 as u64,
    ArmAdd = object::elf::R_AARCH64_ADD_ABS_LO12_NC as u64,
    ArmGotPage = object::elf::R_AARCH64_ADR_GOT_PAGE as u64,
    ArmGotLoad = object::elf::R_AARCH64_LD64_GOT_LO12_NC as u64,
}

impl RelocationType {
    fn field_bytes(&self) -> u64 {
        match self {
            Self::Absolute64 => size_of::<u64>() as u64,
            _ => size_of::<u32>() as u64,
        }
    }
}

const SYMBOL_COUNT_WORD: usize = 0;
const HAS_TEXT_SUBSECTIONS: u64 = 1 << 63;
const TEXT_SUBSECTION: &str = ".text.subsection";
const NO_SECTION: u64 = u64::MAX;

#[derive(Clone, Copy)]
enum Target {
    Function(FuncId),
    Data(DataId),
    LibCall(ir::LibCall),
}

struct Relocation {
    from: Target,
    target: Target,
    offset: u32,
    kind: RelocationType,
    addend: i64,
}

struct ElfObject {
    module_name: String,
    alignments: [u64; Section::ALL.len()],
    function_alignments: HashMap<FuncId, u64>,
    relocations: Vec<Relocation>,
}

impl Target {
    fn symbol(self, product: &ObjectProduct) -> Option<(object::write::SymbolId, bool)> {
        match self {
            Self::Function(id) => product.functions[id],
            Self::Data(id) => product.data_objects[id],
            Self::LibCall(_) => None,
        }
    }

    fn from_relocation(name: ModuleRelocTarget) -> Option<Self> {
        match name {
            ModuleRelocTarget::User {
                namespace: FUNCTION_NAMESPACE,
                index,
            } => Some(Self::Function(FuncId::from_u32(index))),
            ModuleRelocTarget::User {
                namespace: DATA_NAMESPACE,
                index,
            } => Some(Self::Data(DataId::from_u32(index))),
            ModuleRelocTarget::LibCall(call) => Some(Self::LibCall(call)),
            _ => None,
        }
    }
}

impl ElfObject {
    fn request(&self, product: &ObjectProduct) -> Option<(Vec<u64>, Vec<u8>)> {
        if product.object.flags != FileFlags::None {
            return None;
        }
        let mut ids: Vec<Option<SectionId>> = vec![None; Section::ALL.len()];
        let mut sizes = vec![0; Section::ALL.len()];
        let mut alignments = self.alignments.to_vec();
        let mut section_indices = HashMap::new();
        let mut symbol_ids = HashMap::new();
        let targets = product
            .functions
            .iter()
            .filter_map(|(id, symbol)| symbol.map(|_| Target::Function(id)))
            .chain(
                product
                    .data_objects
                    .iter()
                    .filter_map(|(id, symbol)| symbol.map(|_| Target::Data(id))),
            );
        let mut symbols = Vec::new();
        for target in targets {
            let (id, defined) = target.symbol(product)?;
            let symbol = product.object.symbol(id);
            let text = matches!(target, Target::Function(_));
            let expected_kind = if text {
                SymbolKind::Text
            } else {
                SymbolKind::Data
            };
            if symbol.kind != expected_kind || symbol.flags != SymbolFlags::None {
                return None;
            }
            let (kind, section) = match (defined, symbol.section, symbol.scope) {
                (false, SymbolSection::Undefined, SymbolScope::Dynamic) if symbol.weak => {
                    (SymbolType::WeakUndefined, NO_SECTION)
                }
                (false, SymbolSection::Undefined, SymbolScope::Unknown) if !symbol.weak => {
                    (SymbolType::Undefined, NO_SECTION)
                }
                (true, SymbolSection::Section(id), scope) => {
                    let name = product.object.section(id).name()?;
                    let index = if name == TEXT_SUBSECTION {
                        let Target::Function(function) = target else {
                            return None;
                        };
                        if section_indices.contains_key(&id) {
                            return None;
                        }
                        ids.push(None);
                        sizes.push(0);
                        alignments.push(*self.function_alignments.get(&function)?);
                        ids.len() - 1
                    } else {
                        Section::ALL
                            .into_iter()
                            .find(|section| section.name() == name)?
                            as usize
                    };
                    if text != (index == Section::Text as usize || index >= Section::ALL.len())
                        || ids[index].is_some_and(|current| current != id)
                        || alignments[index] == 0
                    {
                        return None;
                    }
                    ids[index] = Some(id);
                    section_indices.insert(id, index);
                    sizes[index] = sizes[index].max(symbol.value.checked_add(symbol.size)?);
                    let kind = match (scope, symbol.weak) {
                        (SymbolScope::Compilation, false) => SymbolType::Local,
                        (SymbolScope::Dynamic, false) => SymbolType::Export,
                        (SymbolScope::Dynamic, true) => SymbolType::WeakDefined,
                        (SymbolScope::Linkage, false) => SymbolType::Hidden,
                        _ => return None,
                    };
                    (kind, index as u64)
                }
                _ => return None,
            };
            // The first wire symbol is the compilation-unit name.
            symbol_ids.insert(id, symbols.len() as u64 + 1);
            symbols.push((symbol, kind, section));
        }
        let mut libcalls = HashMap::new();
        let libcall_name = cranelift_module::default_libcall_names();
        for reloc in &self.relocations {
            if let Target::LibCall(call) = reloc.target
                && let std::collections::hash_map::Entry::Vacant(entry) = libcalls.entry(call)
            {
                let name = libcall_name(call);
                let id = product.object.symbol_id(name.as_bytes())?;
                let index = if let Some(&index) = symbol_ids.get(&id) {
                    index
                } else {
                    let symbol = product.object.symbol(id);
                    if symbol.kind != SymbolKind::Text
                        || symbol.scope != SymbolScope::Unknown
                        || symbol.section != SymbolSection::Undefined
                        || symbol.weak
                        || symbol.flags != SymbolFlags::None
                    {
                        return None;
                    }
                    let index = symbols.len() as u64 + 1;
                    symbols.push((symbol, SymbolType::Undefined, NO_SECTION));
                    symbol_ids.insert(id, index);
                    index
                };
                entry.insert(index);
            }
        }

        let subsections = ids.len() - Section::ALL.len();
        let mut words = vec![if subsections == 0 {
            0
        } else {
            HAS_TEXT_SUBSECTIONS
        }];
        let mut bytes = Vec::new();
        for (index, &id) in ids.iter().enumerate() {
            if index == Section::ALL.len() {
                words.push(subsections as u64);
            }
            let Some(id) = id else {
                words.extend([0, u64::from(index == Section::Text as usize)]);
                continue;
            };
            if index != Section::Bss as usize {
                let data = product.object.section(id).data();
                sizes[index] = data.len() as u64;
                bytes.extend_from_slice(data);
            }
            words.extend([sizes[index], alignments[index]]);
        }
        append_symbol(
            &mut words,
            &mut bytes,
            self.module_name.as_bytes(),
            0,
            0,
            SymbolType::File,
            NO_SECTION,
        );
        for (symbol, kind, section) in symbols {
            append_symbol(
                &mut words,
                &mut bytes,
                &symbol.name,
                symbol.value,
                symbol.size,
                kind,
                section,
            );
        }
        let mut relocations = Vec::with_capacity(self.relocations.len());
        for reloc in &self.relocations {
            let (source, true) = reloc.from.symbol(product)? else {
                return None;
            };
            let source = product.object.symbol(source);
            let section = source.section.id()?;
            let section = *section_indices.get(&section)?;
            let offset = u64::from(reloc.offset);
            if section == Section::Bss as usize
                || offset.checked_add(reloc.kind.field_bytes())? > source.size
            {
                return None;
            }
            let at = source.value.checked_add(offset)?;
            let target = match reloc.target {
                Target::LibCall(call) => *libcalls.get(&call)?,
                target => *symbol_ids.get(&target.symbol(product)?.0)?,
            };
            let kind = match (product.object.architecture(), reloc.kind) {
                (object::Architecture::Aarch64, RelocationType::Absolute64) => {
                    u64::from(object::elf::R_AARCH64_ABS64)
                }
                (_, kind) => kind as u64,
            };
            relocations.push([section as u64, at, target, kind, reloc.addend as u64]);
        }
        if subsections != 0 {
            relocations.sort_by_key(|record| record[0]);
        }
        words.extend(relocations.into_iter().flatten());
        Some((words, bytes))
    }

    fn record(
        &mut self,
        from: Target,
        relocs: impl IntoIterator<Item = ModuleReloc>,
    ) -> Option<()> {
        for reloc in relocs {
            let target = Target::from_relocation(reloc.name)?;
            let kind = match reloc.kind {
                Reloc::Abs8 => RelocationType::Absolute64,
                Reloc::X86PCRel4 => RelocationType::Relative32,
                Reloc::X86CallPCRel4 | Reloc::X86CallPLTRel4 => RelocationType::PltRelative32,
                Reloc::X86GOTPCRel4 => RelocationType::GotRelative32,
                Reloc::Arm64Call => RelocationType::ArmCall,
                Reloc::Aarch64AdrPrelPgHi21 => RelocationType::ArmPage,
                Reloc::Aarch64AddAbsLo12Nc => RelocationType::ArmAdd,
                Reloc::Aarch64AdrGotPage21 => RelocationType::ArmGotPage,
                Reloc::Aarch64Ld64GotLo12Nc => RelocationType::ArmGotLoad,
                _ => return None,
            };
            self.relocations.push(Relocation {
                from,
                target,
                offset: reloc.offset,
                kind,
                addend: reloc.addend,
            });
        }
        Some(())
    }
}

fn append_symbol(
    words: &mut Vec<u64>,
    bytes: &mut Vec<u8>,
    name: &[u8],
    value: u64,
    size: u64,
    kind: SymbolType,
    section: u64,
) {
    words.extend([
        bytes.len() as u64,
        name.len() as u64,
        value,
        size,
        kind as u64,
        section,
    ]);
    words[SYMBOL_COUNT_WORD] += 1;
    bytes.extend_from_slice(name);
}

/// Retains the metadata the Vesper serializer needs alongside the regular
/// module. The regular artifact is available intact if the writer declines.
pub struct ObjectModule {
    inner: CraneliftObject,
    function_cache: FunctionCache,
    capture: Option<ElfObject>,
    machine_code: Option<MachineCode>,
}

pub(super) type MachineCode = HashMap<FuncId, (Vec<u8>, Vec<cranelift_codegen::MachTrap>)>;

impl ObjectModule {
    /// Open a host-supplied ELF writer when this target has an encoder.
    pub fn for_host(isa: &OwnedTargetIsa, name: &str, split: bool) -> Option<Result<Self, String>> {
        enabled(isa.triple()).then(|| Self::new(isa.clone(), name, true, split))
    }

    pub(super) fn for_emission(
        isa: OwnedTargetIsa,
        name: &str,
        function_sections: bool,
    ) -> Result<Self, String> {
        let capture = enabled(isa.triple());
        Self::new(isa, name, capture, function_sections)
    }

    pub(super) fn new(
        isa: OwnedTargetIsa,
        name: &str,
        capture: bool,
        function_sections: bool,
    ) -> Result<Self, String> {
        let mut builder = ObjectBuilder::new(isa, name, cranelift_module::default_libcall_names())
            .map_err(|error| error.to_string())?;
        builder.per_function_section(function_sections);
        Ok(Self {
            inner: CraneliftObject::new(builder),
            function_cache: FunctionCache::default(),
            machine_code: None,
            capture: capture.then(|| ElfObject {
                module_name: name.to_owned(),
                alignments: [0; Section::ALL.len()],
                function_alignments: HashMap::new(),
                relocations: Vec::new(),
            }),
        })
    }

    pub(super) fn capture_machine_code(&mut self) {
        self.machine_code = Some(HashMap::new());
    }

    pub(super) fn take_machine_code(&mut self) -> MachineCode {
        self.machine_code.take().unwrap_or_default()
    }

    fn record(
        &mut self,
        from: FuncId,
        alignment: u64,
        relocs: impl IntoIterator<Item = ModuleReloc>,
    ) {
        if let Some(capture) = &mut self.capture {
            let text = &mut capture.alignments[Section::Text as usize];
            let alignment = alignment.max(self.inner.isa().symbol_alignment());
            *text = (*text).max(alignment);
            capture.function_alignments.insert(from, alignment);
            if capture.record(Target::Function(from), relocs).is_none() {
                self.capture = None;
            }
        }
    }

    pub fn emit(self) -> Result<Vec<u8>, object::write::Error> {
        let product = self.inner.finish();
        let encoder = match product.object.architecture() {
            object::Architecture::X86_64 => ENCODER.get(),
            object::Architecture::Aarch64 => AARCH64_ENCODER.get(),
            _ => None,
        };
        if let (Some(capture), Some(encode)) = (self.capture, encoder)
            && let Some((words, bytes)) = capture.request(&product)
            && let Some(object) = encode(&words, &bytes)
        {
            return Ok(object);
        }
        product.emit()
    }
}

impl Module for ObjectModule {
    fn isa(&self) -> &dyn TargetIsa {
        self.inner.isa()
    }

    fn declarations(&self) -> &ModuleDeclarations {
        self.inner.declarations()
    }

    fn declare_function(
        &mut self,
        name: &str,
        linkage: Linkage,
        signature: &ir::Signature,
    ) -> ModuleResult<FuncId> {
        self.inner.declare_function(name, linkage, signature)
    }

    fn declare_anonymous_function(&mut self, signature: &ir::Signature) -> ModuleResult<FuncId> {
        self.inner.declare_anonymous_function(signature)
    }

    fn declare_data(
        &mut self,
        name: &str,
        linkage: Linkage,
        writable: bool,
        tls: bool,
    ) -> ModuleResult<DataId> {
        if tls {
            self.capture = None;
        }
        self.inner.declare_data(name, linkage, writable, tls)
    }

    fn declare_anonymous_data(&mut self, writable: bool, tls: bool) -> ModuleResult<DataId> {
        if tls {
            self.capture = None;
        }
        self.inner.declare_anonymous_data(writable, tls)
    }

    fn define_data(&mut self, id: DataId, data: &DataDescription) -> ModuleResult<()> {
        self.inner.define_data(id, data)?;
        if let Some(capture) = &mut self.capture {
            let declaration = self.inner.declarations().get_data_decl(id);
            let relocs = !data.function_relocs.is_empty() || !data.data_relocs.is_empty();
            if data.custom_segment_section.is_some()
                || data.used
                || (relocs && matches!(data.init, Init::Zeros { .. }))
            {
                self.capture = None;
                return Ok(());
            }
            let section = match data.init {
                Init::Zeros { .. } => Section::Bss,
                _ if declaration.writable => Section::Data,
                _ if relocs => Section::Relro,
                _ => Section::ReadOnly,
            };
            let alignment = &mut capture.alignments[section as usize];
            *alignment = (*alignment)
                .max(data.align.unwrap_or(1))
                .max(self.inner.isa().symbol_alignment());
            if capture
                .record(Target::Data(id), data.all_relocs(Reloc::Abs8))
                .is_none()
            {
                self.capture = None;
            }
        }
        Ok(())
    }

    fn define_function_with_control_plane(
        &mut self,
        id: FuncId,
        context: &mut Context,
        ctrl_plane: &mut ControlPlane,
    ) -> ModuleResult<()> {
        self.function_cache
            .define(&mut self.inner, id, context, ctrl_plane)?;
        let compiled = context.compiled_code().expect("function was compiled");
        if let Some(code) = &mut self.machine_code {
            code.insert(
                id,
                (
                    compiled.code_buffer().to_vec(),
                    compiled.buffer.traps().to_vec(),
                ),
            );
        }
        if self.capture.is_some() {
            let buffer = &compiled.buffer;
            let relocations = buffer
                .relocs()
                .iter()
                .map(|r| ModuleReloc::from_mach_reloc(r, &context.func, id));
            self.record(id, u64::from(buffer.alignment), relocations);
        }
        Ok(())
    }

    fn define_function_bytes(
        &mut self,
        id: FuncId,
        alignment: u64,
        bytes: &[u8],
        relocations: &[ModuleReloc],
    ) -> ModuleResult<()> {
        self.inner
            .define_function_bytes(id, alignment, bytes, relocations)?;
        self.record(id, alignment, relocations.iter().cloned());
        Ok(())
    }
}

#[cfg(all(test, target_os = "linux", target_arch = "x86_64"))]
mod tests {
    use super::*;
    use cranelift_codegen::settings;

    #[test]
    fn thread_local_data_uses_the_original_artifact() {
        let isa = cranelift_native::builder()
            .unwrap()
            .finish(settings::Flags::new(settings::builder()))
            .unwrap();
        let object = |capture| {
            let mut module = ObjectModule::new(isa.clone(), MODULE_NAME, capture, false).unwrap();
            let signature = module.make_signature();
            let entry = module
                .declare_function("sh7_entry", Linkage::Export, &signature)
                .unwrap();
            module
                .define_function_bytes(entry, 1, &[0xc3], &[])
                .unwrap();
            let data = module
                .declare_data("sh7_tls", Linkage::Local, true, true)
                .unwrap();
            let mut description = DataDescription::new();
            description.define(vec![31].into_boxed_slice());
            module.define_data(data, &description).unwrap();
            assert!(module.capture.is_none());
            module.emit().unwrap()
        };
        assert_eq!(object(true), object(false));
    }
}
