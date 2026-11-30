//! Reuse GNU package objects from the exact preprocessed translation unit.
//! The assembler's dependency record determines whether it read other files.
use super::{ARCHIVE_EXTENSION, C_OPTIMIZATION, C_SOURCE_EXTENSION};
use std::{
    env, fs, io,
    path::{Path, PathBuf},
    process::Command,
};
use vesper_loom_cas::{DerivationInputs, Domain, Store, blob_id};

const BUILDER: &str = "vesper.vsys.gnu-object.v1";
const CPP_EXTENSION: &str = "i";
const ASM_EXTENSION: &str = "s";

pub(super) struct ObjectCache {
    store: Store,
    driver: PathBuf,
    toolchain: String,
    target: String,
}

fn field(hash: &mut blake3::Hasher, bytes: &[u8]) {
    hash.update(&(bytes.len() as u64).to_le_bytes());
    hash.update(bytes);
}

fn executable(program: &Path) -> Option<PathBuf> {
    if program.components().count() > 1 {
        return program.canonicalize().ok();
    }
    env::split_paths(&env::var_os("PATH")?)
        .map(|dir| dir.join(program))
        .find(|path| path.is_file())?
        .canonicalize()
        .ok()
}

fn probe(program: &Path, args: &[&str]) -> Option<Vec<u8>> {
    let output = Command::new(program).args(args).output().ok()?;
    output.status.success().then_some(output.stdout)
}

fn file_hash(path: &Path) -> io::Result<blake3::Hash> {
    let mut hash = blake3::Hasher::new();
    if !fs::metadata(path)?.is_file() {
        return Err(io::Error::other("toolchain input is not a regular file"));
    }
    hash.update_reader(fs::File::open(path)?)?;
    Ok(hash.finalize())
}

impl ObjectCache {
    pub(super) fn open(driver: &str) -> Option<Self> {
        if !cfg!(target_os = "linux") || driver != crate::DEFAULT_C_DRIVER {
            return None;
        }
        let root = vesper::native::code_cache_root()?.join("foreign");
        let driver = executable(Path::new(driver))?;
        // Wrappers and custom tool search paths keep their ordinary invocation.
        if !driver.file_name()?.to_str()?.contains("gcc")
            || [
                "GCC_EXEC_PREFIX",
                "COMPILER_PATH",
                "LD_PRELOAD",
                "LD_LIBRARY_PATH",
                "LD_AUDIT",
                "DEPENDENCIES_OUTPUT",
                "SUNPRO_DEPENDENCIES",
                "GCC_COMPARE_DEBUG",
            ]
            .iter()
            .any(|var| env::var_os(var).is_some_and(|v| !v.is_empty()))
        {
            return None;
        }
        let mut hash = blake3::Hasher::new();
        let mut tool_files = std::collections::BTreeSet::new();
        for path in [driver.clone(), tool(&driver, "cc1")?, tool(&driver, "as")?] {
            // Bind the shared code implementing the tools as well as the executables.
            let output = Command::new("ldd")
                .env("LC_ALL", "C")
                .arg(&path)
                .output()
                .ok()?;
            if !output.status.success() {
                return None;
            }
            for line in std::str::from_utf8(&output.stdout).ok()?.lines() {
                let library = line
                    .split_once(" => ")
                    .map_or(line, |(_, resolved)| resolved)
                    .trim();
                let library = library.split_once(" (")?.0;
                if library.starts_with("linux-vdso") || library.starts_with("linux-gate") {
                    continue;
                }
                let library = Path::new(library);
                if !library.is_absolute() {
                    return None;
                }
                tool_files.insert(library.to_owned());
            }
            tool_files.insert(path);
        }
        for path in tool_files {
            field(&mut hash, path.as_os_str().as_encoded_bytes());
            field(&mut hash, file_hash(&path).ok()?.as_bytes());
        }
        field(&mut hash, &probe(&driver, &["-dumpspecs"])?);
        let specs = probe(&driver, &["-print-file-name=specs"])?;
        let specs = Path::new(std::str::from_utf8(&specs).ok()?.trim());
        if specs != Path::new("specs") {
            return None;
        }
        let target = String::from_utf8(probe(&driver, &["-dumpmachine"])?)
            .ok()?
            .trim()
            .to_owned();
        field(
            &mut hash,
            &probe(
                &driver,
                &[
                    "-march=native",
                    "-Q",
                    "--help=target",
                    "-S",
                    "-x",
                    "c",
                    "/dev/null",
                    "-o",
                    "/dev/null",
                ],
            )?,
        );
        field(
            &mut hash,
            env::current_dir().ok()?.as_os_str().as_encoded_bytes(),
        );
        for (name, value) in env::vars_os().collect::<std::collections::BTreeMap<_, _>>() {
            field(&mut hash, name.as_encoded_bytes());
            field(&mut hash, value.as_encoded_bytes());
        }
        Some(Self {
            driver,
            store: Store::open_unsynced(root).ok()?,
            toolchain: hash.finalize().to_hex().to_string(),
            target,
        })
    }

    /// The linker includes every member, preserving constructors and link order.
    pub(super) fn archive(
        &self,
        scratch: &Path,
        first: usize,
        objects: &[PathBuf],
    ) -> Option<PathBuf> {
        if objects.len() <= 1 || objects.iter().any(|p| p.parent() != Some(scratch)) {
            return None;
        }
        let ar = tool(&self.driver, "ar")?;
        let id = file_hash(&ar).ok()?.to_hex().to_string();
        let mut inputs = DerivationInputs::new(Domain::Artifact, "vesper.vsys.archive.v1", &id)
            .with_target(&self.target);
        for (index, path) in objects.iter().enumerate() {
            let member = path.file_name()?.to_str()?;
            let object = self.store.put_file(Domain::Artifact, path).ok()?;
            inputs = inputs.with_input(format!("{index}:{member}"), object.id);
        }
        let archive = scratch.join(format!("package-{first}.{ARCHIVE_EXTENSION}"));
        if let Some(id) = self.store.lookup_derivation(&inputs).ok().flatten()
            && let Ok(bytes) = self.store.read_blob(&id)
        {
            fs::write(&archive, bytes).ok()?;
            return Some(archive);
        }
        // GNU ar's D flag gives each member reproducible metadata.
        let result = Command::new(ar)
            .arg("crsD")
            .arg(&archive)
            .args(objects)
            .output()
            .ok()?;
        if !result.status.success() {
            return None;
        }
        if let Ok(object) = self.store.put_file(Domain::Artifact, &archive) {
            let _ = self.store.publish_derivation(&inputs, object.id);
        }
        Some(archive)
    }

    /// A failed probe or cache operation leaves the direct compiler path available.
    pub(super) fn compile(&self, file: &Path, object: &Path) -> Option<()> {
        let extension = file.extension()?.to_str()?;
        let (language, frozen_extension) = match extension {
            C_SOURCE_EXTENSION => ("cpp-output", CPP_EXTENSION),
            "S" | ASM_EXTENSION => ("assembler", ASM_EXTENSION),
            _ => return None,
        };
        let original = fs::read(file).ok()?;
        let mut hash = blake3::Hasher::new();
        field(&mut hash, file.as_os_str().as_encoded_bytes());
        field(&mut hash, &original);
        // GNU as may name the input's basename in its dependency file even
        // when it came only from a .file directive. Bind a real file of that
        // name in the working directory before accepting that dependency.
        let basename = Path::new(file.file_name()?);
        match file_hash(basename) {
            Ok(id) => field(&mut hash, id.as_bytes()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => field(&mut hash, &[]),
            Err(_) => return None,
        }
        let input = if extension == ASM_EXTENSION {
            original
        } else {
            let mut preprocess = Command::new(&self.driver);
            if extension == C_SOURCE_EXTENSION {
                preprocess.args([C_OPTIMIZATION, "-fpch-preprocess"]);
            }
            let result = preprocess.arg("-E").arg(file).output().ok()?;
            if !result.status.success()
                || result
                    .stdout
                    .split(|b| *b == b'\n')
                    .any(|s| s.starts_with(PCH_MARKER))
            {
                return None;
            }
            result.stdout
        };
        field(&mut hash, &input);
        let descriptor = hash.finalize();
        let key = DerivationInputs::new(Domain::Artifact, BUILDER, &self.toolchain)
            .with_target(&self.target)
            .with_input(
                "translation-unit",
                blob_id(Domain::Source, descriptor.as_bytes()),
            );
        if let Some(id) = self.store.lookup_derivation(&key).ok().flatten()
            && let Ok(bytes) = self.store.read_blob(&id)
        {
            return fs::write(object, bytes).ok();
        }

        let frozen = object.with_extension(format!("input.{frozen_extension}"));
        let depfile = object.with_extension("d");
        // GNU -Wa splits at commas. Leave unusual path quoting to the driver.
        let object_name = plain_path(object)?;
        let dep_name = plain_path(&depfile)?;
        let source_name = plain_path(basename)?;
        fs::write(&frozen, input).ok()?;
        let mut compile = Command::new(&self.driver);
        if extension == C_SOURCE_EXTENSION {
            compile.arg(C_OPTIMIZATION).arg("-save-temps=obj");
        }
        let result = compile
            .arg("-x")
            .arg(language)
            .arg(format!("-Wa,--MD,{dep_name}"))
            .arg("-c")
            .arg(&frozen)
            .arg("-o")
            .arg(object)
            .output()
            .ok()?;
        if !result.status.success() {
            return None;
        }
        let assembly = if extension == C_SOURCE_EXTENSION {
            object.with_extension(ASM_EXTENSION)
        } else {
            frozen
        };
        let deps = fs::read_to_string(depfile).ok()?.replace("\\\n", " ");
        let inputs = deps.strip_prefix(object_name)?.strip_prefix(':')?;
        let assembly = plain_path(&assembly)?;
        let mut assembled = false;
        let closed = inputs.split_whitespace().all(|name| {
            assembled |= name == assembly;
            name == assembly || name == source_name
        });
        if !closed || !assembled {
            return None;
        }
        if self
            .store
            .put_blob(Domain::Source, descriptor.as_bytes())
            .is_ok()
            && let Ok(artifact) = self.store.put_file(Domain::Artifact, object)
        {
            let _ = self.store.publish_derivation(&key, artifact.id);
        }
        Some(())
    }
}

const PCH_MARKER: &[u8] = b"#pragma GCC pch_preprocess";

fn tool(driver: &Path, name: &str) -> Option<PathBuf> {
    let output = probe(driver, &[&format!("-print-prog-name={name}")])?;
    executable(Path::new(std::str::from_utf8(&output).ok()?.trim()))
}

fn plain_path(path: &Path) -> Option<&str> {
    let name = path.to_str()?;
    name.bytes()
        .all(|b| b.is_ascii_alphanumeric() || b"/._-".contains(&b))
        .then_some(name)
}
