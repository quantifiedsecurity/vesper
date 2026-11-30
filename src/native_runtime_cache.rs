//! Reuse Cranelift's compiled function stencils for generated AOT runtime
//! helpers. Applying the stencil to the current CLIF restores this object's
//! external names and source locations before its relocations are written.
use cranelift_codegen::{Context, control::ControlPlane, incremental_cache::CacheKvStore};
use cranelift_module::{FuncId, FunctionDeclaration, Linkage, Module, ModuleReloc, ModuleResult};
use cranelift_object::ObjectModule;
use std::{borrow::Cow, path::PathBuf, sync::OnceLock};
use vesper_loom_cas::{DerivationInputs, Domain, Store, blob_id};

const CACHE_ENV: &str = "VESPER_NATIVE_RUNTIME_CACHE";
const CACHE_DIR: &str = "native-runtime-cache";
const BUILDER: &str = "vesper.native.cranelift-runtime.v1";
const STENCIL_KEY: &str = "stencil-and-isa";
const HELPER_PREFIXES: &[&str] = &[
    "vesper_seq_",
    "vesper_region_",
    "vesper_tiled_",
    "vesper_box_",
];
const STRING_RELEASE: &str = "vesper_str_release";

fn open_store() -> Option<Store> {
    // An empty override disables caching. Without an absolute user cache,
    // ordinary compilation also serves read-only and sandboxed callers.
    let root = match std::env::var_os(CACHE_ENV) {
        Some(path) => PathBuf::from(path),
        None => crate::anvil_hash::default_store_path().with_file_name(CACHE_DIR),
    };
    if !root.is_absolute() {
        return None;
    }
    Store::open_unsynced(root).ok()
}

struct Stencils<'a>(&'a Store);

fn inputs(key: &[u8]) -> DerivationInputs {
    DerivationInputs::new(Domain::Artifact, BUILDER, cranelift_codegen::VERSION)
        .with_input(STENCIL_KEY, blob_id(Domain::Source, key))
}

impl CacheKvStore for Stencils<'_> {
    fn get(&self, key: &[u8]) -> Option<Cow<'_, [u8]>> {
        let artifact = self.0.lookup_derivation(&inputs(key)).ok()??;
        self.0.read_blob(&artifact).ok().map(Cow::Owned)
    }

    fn insert(&mut self, key: &[u8], value: Vec<u8>) {
        // A cache write is optional. The caller already has the compiled body.
        if self.0.put_blob(Domain::Source, key).is_ok()
            && let Ok(artifact) = self.0.put_blob(Domain::Artifact, &value)
        {
            let _ = self.0.publish_derivation(&inputs(key), artifact.id);
        }
    }
}

#[derive(Default)]
pub(super) struct RuntimeCache(OnceLock<Option<Store>>);

impl RuntimeCache {
    fn for_function(&self, decl: &FunctionDeclaration) -> Option<Stencils<'_>> {
        let helper = decl.linkage == Linkage::Local
            && decl.name.as_deref().is_some_and(|name| {
                name == STRING_RELEASE
                    || HELPER_PREFIXES
                        .iter()
                        .any(|prefix| name.starts_with(prefix))
            });
        if !helper {
            return None;
        }
        self.0.get_or_init(open_store).as_ref().map(Stencils)
    }

    #[expect(
        clippy::result_large_err,
        reason = "the Module implementations propagate Cranelift's typed errors"
    )]
    pub(super) fn define(
        &self,
        module: &mut ObjectModule,
        id: FuncId,
        ctx: &mut Context,
        ctrl: &mut ControlPlane,
    ) -> ModuleResult<()> {
        let Some(mut cache) = self.for_function(module.declarations().get_function_decl(id)) else {
            return module.define_function_with_control_plane(id, ctx, ctrl);
        };
        ctx.compile_with_cache(module.isa(), &mut cache, ctrl)?;
        let buffer = &ctx
            .compiled_code()
            .expect("runtime helper was compiled")
            .buffer;
        let relocs = buffer
            .relocs()
            .iter()
            .map(|r| ModuleReloc::from_mach_reloc(r, &ctx.func, id))
            .collect::<Vec<_>>();
        module.define_function_bytes(id, u64::from(buffer.alignment), buffer.data(), &relocs)
    }
}
