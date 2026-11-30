// SH7 native machine encoders and ELF serializer.

use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

#[rustfmt::skip]
#[allow(clippy::all)]
#[path = "../../port/native_backend.rs"]
mod binding;

use super::{Registry, Swap, must, on, pass};
use vesper::native::{elf, machine};
use vesper_cranelift_sys::{ObjectWriter, cranelift_module::Module};

struct NativeElf(elf::ObjectModule);

impl ObjectWriter for NativeElf {
    fn module(&self) -> &dyn Module {
        &self.0
    }

    fn module_mut(&mut self) -> &mut dyn Module {
        &mut self.0
    }

    fn emit(self: Box<Self>) -> Result<Vec<u8>, String> {
        self.0.emit().map_err(|error| error.to_string())
    }
}

static ENCODED: AtomicU64 = AtomicU64::new(0);
static AARCH64_BLOCKS: AtomicU64 = AtomicU64::new(0);
static ELF_OBJECTS: AtomicU64 = AtomicU64::new(0);
static AARCH64_ELF_OBJECTS: AtomicU64 = AtomicU64::new(0);

pub(super) const SWAPS: &[Swap] = &[
    pass("native_backend", "native-backend", "#3607"),
    pass("native_elf", "native-elf", "#3607"),
];

pub(super) fn register(_r: &mut Registry) {
    if on("native_backend")
        && std::env::var_os("VESPER_HYBRID_NATIVE_BACKEND").is_none_or(|value| value != "0")
    {
        must(machine::install_integer_encoder(|words| {
            let bytes = binding::x86_64_integer_block(words);
            if bytes.is_empty() {
                return None;
            }
            ENCODED.fetch_add(1, Relaxed);
            Some(bytes)
        }));
        must(machine::install_relocation_encoder(|words| {
            let packet = binding::x86_64_relocatable_block(words);
            if packet.is_empty() {
                return None;
            }
            ENCODED.fetch_add(1, Relaxed);
            Some(packet)
        }));
        must(machine::install_windows_encoder(|words| {
            let packet = binding::x86_64_windows_function(words);
            if packet.is_empty() {
                return None;
            }
            ENCODED.fetch_add(1, Relaxed);
            Some(packet)
        }));
        must(machine::install_aarch64_encoder(|words| {
            let bytes = binding::aarch64_relocatable_block(words);
            if bytes.is_empty() {
                return None;
            }
            AARCH64_BLOCKS.fetch_add(1, Relaxed);
            Some(bytes)
        }));
        must(vesper_cranelift_sys::install_object_definition(
            machine::define_object_if_supported,
        ));
    }
    if on("native_elf")
        && std::env::var_os("VESPER_HYBRID_NATIVE_ELF").is_none_or(|value| value != "0")
    {
        must(elf::install_object_encoder(|words, data| {
            let bytes = binding::x86_64_elf_object(words, data);
            if bytes.is_empty() {
                return None;
            }
            ELF_OBJECTS.fetch_add(1, Relaxed);
            Some(bytes)
        }));
        must(elf::install_aarch64_object_encoder(|words, data| {
            let bytes = binding::aarch64_elf_object(words, data);
            if bytes.is_empty() {
                return None;
            }
            AARCH64_ELF_OBJECTS.fetch_add(1, Relaxed);
            Some(bytes)
        }));
        must(vesper_cranelift_sys::install_object_writer(
            |isa, name, split| {
                elf::ObjectModule::for_host(isa, name, split).map(|module| {
                    module.map(|module| Box::new(NativeElf(module)) as Box<dyn ObjectWriter>)
                })
            },
        ));
    }
}

pub(super) fn report() {
    eprintln!(
        "vesper-hybrid: native_backend emitted {} x86-64 integer blocks",
        ENCODED.load(Relaxed),
    );
    eprintln!(
        "vesper-hybrid: native_backend emitted {} AArch64 integer blocks",
        AARCH64_BLOCKS.load(Relaxed),
    );
    eprintln!(
        "vesper-hybrid: native_elf wrote {} x86-64 ELF objects",
        ELF_OBJECTS.load(Relaxed),
    );
    if AARCH64_ELF_OBJECTS.load(Relaxed) != 0 {
        eprintln!(
            "vesper-hybrid: native_elf wrote {} AArch64 ELF objects",
            AARCH64_ELF_OBJECTS.load(Relaxed)
        );
    }
}
