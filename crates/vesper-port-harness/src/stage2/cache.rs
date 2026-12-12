use super::{BUILT, Outcome, Request, backend::Backend, prepare_package, run_prepared};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use vesper_loom_cas::{DerivationInputs, Domain, Store, Tree};

const BUILDER: &str = "vesper.stage2.cargo-port.v1";
const INPUT: &str = "input";
const OBJECT: &str = "port.o";
const INTERFACE: &str = "interface.json";
const BINDING: &str = "binding.rs";
const ENGINE: &str = "engine";

fn engine_path(engine: &Path) -> Option<PathBuf> {
    if engine.components().count() > 1 || engine.is_absolute() {
        return Some(engine.to_owned());
    }
    let path = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path) {
        let executable = dir.join(engine);
        if let Ok(metadata) = executable.metadata()
            && metadata.is_file()
        {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                const EXECUTE_BITS: u32 = 0o111;
                if metadata.permissions().mode() & EXECUTE_BITS == 0 {
                    continue;
                }
            }
            return Some(executable);
        }
        #[cfg(windows)]
        if executable.extension().is_none() && executable.with_extension("exe").is_file() {
            return Some(executable.with_extension("exe"));
        }
    }
    None
}

fn digest(path: &Path) -> Option<String> {
    let mut hash = blake3::Hasher::new();
    hash.update_reader(fs::File::open(path).ok()?).ok()?;
    Some(hash.finalize().to_hex().to_string())
}

fn derivation(
    store: &Store,
    r: &Request<'_>,
    input: &Path,
    package: &Path,
    engine: &Path,
) -> Option<DerivationInputs> {
    let mut key = DerivationInputs::new(Domain::Artifact, BUILDER, digest(r.builder)?)
        .with_target(r.target)
        .with_option(ENGINE, digest(engine)?)
        .with_option("library", r.library)
        .with_option("package", package.strip_prefix(input).ok()?.to_str()?)
        .with_input("source", store.ingest_dir(Domain::Source, input).ok()?.id);
    if let Some(types) = r.rust_types {
        key = key.with_option("rust-types", types);
    }
    Some(key)
}

fn outputs<'a>(r: &Request<'a>) -> [(&'static str, &'a Path); 3] {
    [
        (OBJECT, r.object),
        (INTERFACE, r.interface),
        (BINDING, r.binding),
    ]
}

fn publish(store: &Store, key: &DerivationInputs, r: &Request<'_>) -> Option<()> {
    let mut tree = Tree::new(Domain::Artifact);
    for (name, file) in outputs(r) {
        let blob = store.put_file(Domain::Artifact, file).ok()?;
        tree.insert_file(name, blob.id, blob.size, false).ok()?;
    }
    store
        .publish_derivation(key, store.put_tree(&tree).ok()?.id)
        .ok()?;
    Some(())
}

fn copy_outputs(from: &Path, r: &Request<'_>) -> io::Result<()> {
    for (name, dest) in outputs(r) {
        let parent = dest.parent().unwrap_or_else(|| Path::new("."));
        fs::create_dir_all(parent)?;
        let mut file = tempfile::NamedTempFile::new_in(parent)?;
        io::copy(&mut fs::File::open(from.join(name))?, file.as_file_mut())?;
        file.persist(dest)?;
    }
    Ok(())
}

/// Cargo calls this after applying any divergent source edits. The guest sees
/// only a fresh copy of the closure and its output directory. A cache failure
/// leaves the ordinary compilation path available.
pub(crate) fn build_cached(
    r: &Request<'_>,
    cache_dir: &Path,
    backend: Backend,
) -> Result<Outcome, String> {
    fs::create_dir_all(r.scratch).map_err(|e| e.to_string())?;
    let stage = tempfile::tempdir_in(r.scratch).map_err(|e| e.to_string())?;
    let root = fs::canonicalize(stage.path())
        .map_err(|e| e.to_string())?
        .join("guest");
    let input = root.join(INPUT);
    let package = prepare_package(r, &input)?;
    let engine = engine_path(r.wasmtime);
    // A concurrent rebuild can replace the configured builder. Hash and run
    // one snapshot of it, kept outside the directory visible to the guest.
    let builder = stage.path().join("builder.wasm");
    fs::copy(r.builder, &builder).map_err(|e| format!("{}: {e}", r.builder.display()))?;
    backend.verify_builder(&builder)?;
    let out = root.join("output");
    let staged = Request {
        builder: &builder,
        wasmtime: engine.as_deref().unwrap_or(r.wasmtime),
        object: &out.join(OBJECT),
        interface: &out.join(INTERFACE),
        binding: &out.join(BINDING),
        scratch: &root,
        ..r.clone()
    };
    // Qualification must run the backend, even if the same derivation
    // was previously built in another mode.
    let cache = if backend == Backend::Sh7 {
        None
    } else {
        Store::open(cache_dir).ok().and_then(|store| {
            derivation(&store, &staged, &input, &package, engine.as_deref()?)
                .map(|key| (store, key))
        })
    };
    if let Some((store, key)) = &cache
        && let Ok(Some(tree)) = store.lookup_derivation(key)
    {
        let restored = root.join("restored");
        if store
            .materialize(&tree, &restored, Default::default())
            .is_ok()
            && copy_outputs(&restored, r).is_ok()
        {
            return Ok(Outcome {
                export: BUILT,
                object: BUILT,
            });
        }
    }
    let outcome = run_prepared(&staged, false, &package, backend)?;
    if backend.forbids_fallback() {
        outcome.require_built(&staged)?;
    }
    if outcome.built() {
        copy_outputs(&out, r).map_err(|e| e.to_string())?;
        if let Some((store, key)) = &cache
            && digest(staged.wasmtime).as_ref() == key.options.get(ENGINE)
        {
            publish(store, key, &staged);
        }
    }
    Ok(outcome)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restores_the_complete_port_only_for_its_staged_inputs() {
        let workspace = tempfile::tempdir().unwrap();
        // `build_cached` stages under a canonical root and `prepare_package`
        // returns a canonical package path, so the fixture paths must be
        // canonical too (macOS `/var` is `/private/var`, Windows has `\\?\` paths
        // and 8.3 names).
        let root = &fs::canonicalize(workspace.path()).unwrap();
        let source = root.join("source.ves");
        fs::write(&source, "pub fn value() -> u64 { 1 }").unwrap();
        let tool = root.join("tool-identity");
        fs::write(&tool, b"fixture identity").unwrap();
        let request = Request {
            builder: &tool,
            wasmtime: &tool,
            package: &source,
            library: "sample",
            target: "x86_64-unknown-linux-gnu",
            object: &root.join(OBJECT),
            interface: &root.join(INTERFACE),
            binding: &root.join(BINDING),
            rust_types: None,
            scratch: &root.join("scratch"),
        };
        let store = Store::open(root.join("cas")).unwrap();
        let input = root.join(INPUT);
        let package = prepare_package(&request, &input).unwrap();
        let key = derivation(&store, &request, &input, &package, &tool).unwrap();
        for (label, path) in outputs(&request) {
            fs::write(path, label).unwrap();
        }
        publish(&store, &key, &request).unwrap();
        for (_, path) in outputs(&request) {
            fs::remove_file(path).unwrap();
        }
        // The cached outputs exist, but SH7 must check the actual builder.
        let error = build_cached(&request, store.root(), Backend::Sh7).unwrap_err();
        assert!(error.contains("raw WebAssembly component"), "{error}");
        assert!(
            build_cached(&request, store.root(), Backend::Cranelift)
                .unwrap()
                .built()
        );
        for (label, path) in outputs(&request) {
            assert_eq!(fs::read_to_string(path).unwrap(), label);
        }
        // The fixture tool cannot run. A different binding request or source
        // must miss and reach the compiler.
        let other = Request {
            rust_types: Some("crate"),
            ..request.clone()
        };
        assert!(build_cached(&other, store.root(), Backend::Cranelift).is_err());
        fs::write(&source, "pub fn value() -> u64 { 2 }").unwrap();
        assert!(build_cached(&request, store.root(), Backend::Cranelift).is_err());
    }
}
