//! Reuse Cranelift's compiled function stencils in hosted AOT objects.
//! Applying the stencil to the current CLIF restores this object's
//! external names and source locations before its relocations are written.
use cranelift_codegen::{
    Context, control::ControlPlane, incremental_cache::CacheKvStore, isa::TargetIsa,
};
use cranelift_module::{FuncId, Module, ModuleReloc, ModuleResult};
use cranelift_object::ObjectModule;
use std::{borrow::Cow, path::PathBuf, sync::OnceLock};
use vesper_loom_cas::{DerivationInputs, Domain, Store, blob_id};

const CACHE_ENV: &str = "VESPER_NATIVE_CODE_CACHE";
const LEGACY_CACHE_ENV: &str = "VESPER_NATIVE_RUNTIME_CACHE";
const CACHE_DIR: &str = "native-runtime-cache";
const BUILDER: &str = "vesper.native.cranelift-runtime.v1";
const STENCIL_KEY: &str = "stencil-and-isa";

/// Absolute user cache location for hosted native code, when enabled.
pub fn code_cache_root() -> Option<PathBuf> {
    // An empty override disables caching. Without an absolute user cache,
    // ordinary compilation also serves read-only and sandboxed callers.
    let root = match std::env::var_os(CACHE_ENV).or_else(|| std::env::var_os(LEGACY_CACHE_ENV)) {
        Some(path) => PathBuf::from(path),
        None => crate::anvil_hash::default_store_path().with_file_name(CACHE_DIR),
    };
    root.is_absolute().then_some(root)
}

fn open_store() -> Option<Store> {
    Store::open_unsynced(code_cache_root()?).ok()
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
pub(super) struct FunctionCache(OnceLock<Option<Store>>);

impl FunctionCache {
    #[expect(
        clippy::result_large_err,
        reason = "propagate Cranelift's typed compilation errors"
    )]
    pub(super) fn compile(
        &self,
        isa: &dyn TargetIsa,
        ctx: &mut Context,
        ctrl: &mut ControlPlane,
    ) -> ModuleResult<bool> {
        match self.0.get_or_init(open_store) {
            Some(store) => {
                let (_, hit) = ctx.compile_with_cache(isa, &mut Stencils(store), ctrl)?;
                Ok(hit)
            }
            None => {
                ctx.compile(isa, ctrl)?;
                Ok(false)
            }
        }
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
        let cache_hit = self.compile(module.isa(), ctx, ctrl)?;
        let buffer = &ctx
            .compiled_code()
            .expect("runtime helper was compiled")
            .buffer;
        let relocs = buffer
            .relocs()
            .iter()
            .map(|r| ModuleReloc::from_mach_reloc(r, &ctx.func, id))
            .collect::<Vec<_>>();
        module.define_function_bytes(id, u64::from(buffer.alignment), buffer.data(), &relocs)?;
        super::parallel::record_serial_function(cache_hit);
        Ok(())
    }
}
