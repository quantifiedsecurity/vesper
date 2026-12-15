use super::{BUILT, Outcome, Request, backend::Backend, prepare_package, run_prepared};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// Names the cache layout; a change to how the key or the entry is made
/// changes this so entries of the old layout are never found.
const BUILDER: &str = "vesper.stage2.cargo-port.v2";
const INPUT: &str = "input";
const OBJECT: &str = "port.o";
const INTERFACE: &str = "interface.json";
const BINDING: &str = "binding.rs";
/// The prefix of an entry still being written, renamed to its key when whole.
const PENDING_PREFIX: &str = ".pending-";
/// Separates the fields of the key, which no field contains.
const FIELD_END: u8 = 0;
const MISSING: &[u8] = b"-";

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

fn field(hash: &mut blake3::Hasher, bytes: &[u8]) {
    hash.update(&(bytes.len() as u64).to_le_bytes());
    hash.update(bytes);
    hash.update(&[FIELD_END]);
}

/// Adds every file under `dir`, in name order, as its relative path and its
/// content digest: the digest of the staged source tree.
fn tree(hash: &mut blake3::Hasher, base: &Path, dir: &Path) -> io::Result<()> {
    let mut entries = fs::read_dir(dir)?.collect::<io::Result<Vec<_>>>()?;
    entries.sort_by_key(|entry| entry.file_name());
    for entry in entries {
        let path = entry.path();
        if entry.file_type()?.is_dir() {
            tree(hash, base, &path)?;
        } else {
            let relative = path.strip_prefix(base).map_err(io::Error::other)?;
            field(
                hash,
                relative.to_string_lossy().replace('\\', "/").as_bytes(),
            );
            field(
                hash,
                digest(&path)
                    .ok_or_else(|| io::Error::other(path.display().to_string()))?
                    .as_bytes(),
            );
        }
    }
    Ok(())
}

/// The key of one build: everything its outputs depend on. `None` when an
/// input cannot be read, which leaves the build uncached.
fn derivation(r: &Request<'_>, input: &Path, package: &Path, engine: &str) -> Option<String> {
    let mut hash = blake3::Hasher::new();
    field(&mut hash, BUILDER.as_bytes());
    field(&mut hash, digest(r.builder)?.as_bytes());
    field(&mut hash, r.target.as_bytes());
    field(&mut hash, engine.as_bytes());
    field(&mut hash, r.library.as_bytes());
    field(
        &mut hash,
        package.strip_prefix(input).ok()?.to_str()?.as_bytes(),
    );
    field(&mut hash, r.rust_types.map_or(MISSING, str::as_bytes));
    tree(&mut hash, input, input).ok()?;
    Some(hash.finalize().to_hex().to_string())
}

fn outputs<'a>(r: &Request<'a>) -> [(&'static str, &'a Path); 3] {
    [
        (OBJECT, r.object),
        (INTERFACE, r.interface),
        (BINDING, r.binding),
    ]
}

/// Stores the three outputs under `key`. The entry is written beside its
/// final place and renamed into it, so a reader finds all of it or none.
fn publish(cache_dir: &Path, key: &str, r: &Request<'_>) -> Option<()> {
    fs::create_dir_all(cache_dir).ok()?;
    let pending = tempfile::Builder::new()
        .prefix(PENDING_PREFIX)
        .tempdir_in(cache_dir)
        .ok()?;
    for (name, file) in outputs(r) {
        fs::copy(file, pending.path().join(name)).ok()?;
    }
    // A concurrent build may have published the same key first: both are
    // the same bytes, so losing the race is no failure.
    let _ = fs::rename(pending.keep(), cache_dir.join(key));
    Some(())
}

/// The entry of `key`, if all three outputs are there.
fn lookup(cache_dir: &Path, key: &str) -> Option<PathBuf> {
    let entry = cache_dir.join(key);
    outputs_present(&entry).then_some(entry)
}

fn outputs_present(entry: &Path) -> bool {
    [OBJECT, INTERFACE, BINDING]
        .iter()
        .all(|name| entry.join(name).is_file())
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
    let engine_digest = engine.as_deref().and_then(digest);
    let key = if backend == Backend::Sh7 {
        None
    } else {
        engine_digest
            .as_deref()
            .and_then(|engine| derivation(&staged, &input, &package, engine))
    };
    if let Some(key) = &key
        && let Some(entry) = lookup(cache_dir, key)
        && copy_outputs(&entry, r).is_ok()
    {
        return Ok(Outcome {
            export: BUILT,
            object: BUILT,
        });
    }
    let outcome = run_prepared(&staged, false, &package, backend)?;
    if backend.forbids_fallback() {
        outcome.require_built(&staged)?;
    }
    if outcome.built() {
        copy_outputs(&out, r).map_err(|e| e.to_string())?;
        // Publish only if the engine is still the one the key names.
        if let Some(key) = &key
            && digest(staged.wasmtime) == engine_digest
        {
            publish(cache_dir, key, &staged);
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
        let cache = root.join("cas");
        let input = root.join(INPUT);
        let package = prepare_package(&request, &input).unwrap();
        let key = derivation(&request, &input, &package, &digest(&tool).unwrap()).unwrap();
        for (label, path) in outputs(&request) {
            fs::write(path, label).unwrap();
        }
        publish(&cache, &key, &request).unwrap();
        for (_, path) in outputs(&request) {
            fs::remove_file(path).unwrap();
        }
        // The cached outputs exist, but SH7 must check the actual builder.
        let error = build_cached(&request, &cache, Backend::Sh7).unwrap_err();
        assert!(error.contains("raw WebAssembly component"), "{error}");
        assert!(
            build_cached(&request, &cache, Backend::Cranelift)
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
        assert!(build_cached(&other, &cache, Backend::Cranelift).is_err());
        fs::write(&source, "pub fn value() -> u64 { 2 }").unwrap();
        assert!(build_cached(&request, &cache, Backend::Cranelift).is_err());
    }

    #[test]
    fn an_unfinished_entry_is_not_found() {
        let cache = tempfile::tempdir().unwrap();
        let entry = cache.path().join("key");
        fs::create_dir(&entry).unwrap();
        fs::write(entry.join(OBJECT), "object").unwrap();
        fs::write(entry.join(INTERFACE), "interface").unwrap();
        assert_eq!(lookup(cache.path(), "key"), None);
        fs::write(entry.join(BINDING), "binding").unwrap();
        assert_eq!(lookup(cache.path(), "key"), Some(entry));
    }
}
