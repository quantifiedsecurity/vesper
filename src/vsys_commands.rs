//! `check`, `jit`, `run` and `build` of a package graph whose packages carry
//! `.vsys` libraries in their manifests (`[package] vsys`, manuscript §16.3;
//! self-hosting SH1 lane 7, #1150). Such a program checks only through the
//! Bridge lowering (`vesper::ffi_lowering`), which resolves its `Lib::f`
//! calls and `Ffi[Lib]` rows against the imports.
//!
//! * `check` reports the Bridge lowering's diagnostics at their files.
//! * `jit`, `run` and `test` bind each foreign symbol to a host function
//!   (`run` and `test` through the evaluator's host, `ffi_lowering::EvalHost`)
//!   from the shared library its link name names (runtime glue gap G5,
//!   [`host_libraries`]); the standard I/O packages import libc or kernel32
//!   themselves (SH6 lane 13, #1408). A library that cannot be loaded, or that lacks a
//!   symbol, is refused before any code runs.
//! * `build` emits the executable's object with the foreign calls lowered
//!   and links it with each library the object calls (`-l<name>`, found on
//!   the `--link-search` directories).
mod object_cache;

use std::{
    fs,
    path::{Path, PathBuf},
    process, thread,
};
use vesper::ffi_lowering::{self, Imports};
use vesper::packages::{Assembled, PackageObject};

const ARCHIVE_EXTENSION: &str = "a";
const C_SOURCE_EXTENSION: &str = "c";
const C_OPTIMIZATION: &str = "-O2";
const UNIX_OBJECT_EXTENSION: &str = "o";
const WINDOWS_OBJECT_EXTENSION: &str = "obj";

/// One CLI invocation.
pub struct Command<'a> {
    pub command: &'a str,
    pub format: &'a str,
    pub package: &'a Assembled,
    pub module: &'a vesper::ast::Module,
    pub entry: &'a str,
    pub output: Option<PathBuf>,
    pub target: Option<&'a str>,
    pub optimize: bool,
    pub linker: &'a str,
    pub link_search: &'a [PathBuf],
    pub json: bool,
    pub ui: &'a crate::build_viz::BuildUi,
    /// `--verify`, `--verify-policy`, `--tee` or `--codegen` was given.
    pub exclusive: bool,
}

/// The retired Rust host of the standard I/O libraries. Only the WASI
/// views of `StdFs` and `StdEnv` (lowered by the wasm backend, never linked)
/// still carry this link name.
pub const STD_HOST: &str = "vesper_std_host";

pub fn run(c: Command<'_>) -> Result<(), String> {
    if c.exclusive {
        return Err(
            "--verify, --verify-policy, --tee and --codegen do not apply to packages with .vsys imports yet"
                .into(),
        );
    }
    // A wasm component reaches the standard I/O libraries through WASI
    // (the wasm backend's port, packages/vesper-wasm-backend/src/host.ves),
    // so its foreign calls are checked against the host's `.vsys` view.
    let wasm = c.command == "build" && c.target == Some(vesper::wasm_backend::TARGET);
    let object_target = match c.command {
        "build" if !wasm => c.target,
        _ => None,
    };
    let imports = c.package.imports(object_target)?;
    if wasm
        && imports
            .libraries()
            .any(|(_, h)| h == ffi_lowering::Handler::IsolatedMpk)
    {
        return Err("isolated(mpk) requires a native Linux build".into());
    }
    let checked = match ffi_lowering::check_module(c.module, &imports) {
        Ok(checked) => checked,
        Err(error) => {
            let mut ds = error.diagnostics.clone();
            if let Some(span) = &error.span {
                ds.push(vesper::ast::Diagnostic::new(
                    "bridge",
                    format!("{:?}: {}", error.kind, error.message),
                    span.clone(),
                ));
            }
            if ds.is_empty() {
                return Err(error.to_string());
            }
            let localized: Vec<_> = ds.iter().map(|d| c.package.sources.localize(d)).collect();
            crate::package_diagnostics(c.package, &localized, c.json, c.ui.diagnostic_dawn());
            return Err(format!("{} semantic error(s)", localized.len()));
        }
    };
    match c.command {
        "check" => {
            if c.json {
                println!("[]");
            } else {
                println!("checked {}", c.package.package);
            }
            Ok(())
        }
        "jit" => {
            let symbols = host_symbols(
                &imports.for_host_calls(checked.calls()),
                "jit",
                c.link_search,
            )?;
            let symbols: Vec<(&str, *const u8)> =
                symbols.iter().map(|(n, a)| (n.as_str(), *a)).collect();
            let value = checked
                .jit_with_options(c.entry, &symbols, c.optimize)
                .map_err(|e| e.to_string())?;
            println!("{value}");
            Ok(())
        }
        "build" if wasm => {
            c.ui.phase(crate::build_viz::Phase::Codegen);
            build_wasm(&c, &checked)
        }
        "build" => {
            println!("built {}", build(&c, &checked, &imports)?.display());
            Ok(())
        }
        "run" => {
            // The evaluator reaches the same host functions as `jit`.
            let host = eval_host_in(
                &imports.for_host_calls(checked.calls()),
                "run",
                c.link_search,
            )?;
            let value = checked
                .evaluate(c.entry, |call| host.call(call))
                .map_err(|e| e.to_string())?;
            println!("{value}");
            Ok(())
        }
        _ => Err(format!(
            "{} {}: not supported for packages with .vsys imports yet (check, jit, run and build are)",
            c.command, c.format
        )),
    }
}

/// Bind the CLI's foreign functions to evaluator calls, loading libraries
/// from `search` first.
pub(crate) fn eval_host_in(
    imports: &Imports,
    command: &str,
    search: &[PathBuf],
) -> Result<ffi_lowering::EvalHost, String> {
    let symbols = host_symbols(imports, command, search)?;
    let symbols: Vec<(&str, *const u8)> = symbols.iter().map(|(n, a)| (n.as_str(), *a)).collect();
    ffi_lowering::EvalHost::new(imports, &symbols)
}

/// The host functions for `imports`: every function of a library from the
/// shared library its link name names ([`host_libraries`]), looked for in
/// `search` first.
pub(crate) fn host_symbols(
    imports: &Imports,
    command: &str,
    search: &[PathBuf],
) -> Result<Vec<(String, *const u8)>, String> {
    let mut out = vec![];
    if imports
        .libraries()
        .any(|(_, h)| h == ffi_lowering::Handler::IsolatedMpk)
    {
        return Err(format!("{command}: isolated(mpk) requires a native build"));
    }
    for (library, _) in imports.libraries() {
        // `@vesper-std/cpu`'s instructions are native code the backend
        // defines; nothing hosts them.
        if library.link().name() == ffi_lowering::cpu::LINK_NAME {
            continue;
        }
        // Assembly objects are linked by `vesper build` only; the JIT and
        // the evaluator have no loader for them (manuscript §16.3).
        if library.link().mode() == vesper_ffi::sys::LinkMode::Static
            && let Some(package) = imports.objects_provider(library.link().name())
        {
            return Err(format!(
                "{command}: library {} is provided by the objects of {package} (`[package] objects`), which only `vesper build` links; build an executable instead",
                library.name()
            ));
        }
        let lib = host_libraries::open(library.link().name(), search).map_err(|why| {
            format!(
                "{command}: library {} links '{}', which could not be loaded ({why}); link it into an executable with `vesper build`",
                library.name(),
                library.link().name()
            )
        })?;
        // A function-pointer type has no symbol; `#[link_name]` gives
        // the C name a function binds to.
        for f in library.functions().iter().filter(|f| !f.is_indirect()) {
            let address = lib.symbol(f.link_symbol()).ok_or_else(|| {
                format!(
                    "{command}: {}::{} is not a symbol of {}",
                    library.name(),
                    f.link_symbol(),
                    lib.shown()
                )
            })?;
            bind(&mut out, f.link_symbol(), address, command)?;
        }
    }
    Ok(out)
}

/// `build --target wasm32-wasip2`: a component whose `StdEnv` and `StdFs`
/// calls import WASI 0.2. Only the wasm backend's Vesper port lowers them
/// (through `vesper-hybrid`); the Rust backend refuses the program.
fn build_wasm(c: &Command<'_>, checked: &ffi_lowering::ForeignChecked) -> Result<(), String> {
    let options = vesper::wasm_backend::WasmOptions {
        optimize: c.optimize,
        ..Default::default()
    };
    let artifact = vesper::wasm_backend::compile(checked.world(), c.entry, &options)
        .map_err(|e| e.to_string())?;
    let path = c.output.clone().unwrap_or_else(|| PathBuf::from("a.wasm"));
    artifact.write_component(&path, c.optimize)?;
    println!(
        "built {} ({} component)",
        path.display(),
        vesper::wasm_backend::TARGET
    );
    Ok(())
}

/// Add `symbol` at `address` to the host table. The JIT and the evaluator
/// bind by symbol name, as a C linker does, so two libraries that resolve
/// one name to different addresses are refused rather than letting one
/// library's calls reach the other's function.
fn bind(
    out: &mut Vec<(String, *const u8)>,
    symbol: &str,
    address: *const u8,
    command: &str,
) -> Result<(), String> {
    match out.iter().find(|(n, _)| n == symbol) {
        Some((_, a)) if *a == address => Ok(()),
        Some(_) => Err(format!(
            "{command}: symbol '{symbol}' resolves to different functions in two imported libraries"
        )),
        None => {
            out.push((symbol.to_owned(), address));
            Ok(())
        }
    }
}

/// The shared libraries `jit`, `run` and `test` bind foreign symbols from
/// (runtime glue gap G5): the C library and the libraries the CLI already
/// links are searched in the process (`dlsym(RTLD_DEFAULT, ..)`, or the C
/// runtime DLLs on Windows); any other link name is loaded once, from the
/// `--link-search` directories first, then the system's search path. A
/// loaded library stays loaded for the life of the process.
mod host_libraries {
    use std::path::{Path, PathBuf};

    /// A loaded library, or the process's own symbols.
    pub struct Library {
        handles: Vec<*mut std::ffi::c_void>,
        shown: String,
    }

    impl Library {
        pub fn shown(&self) -> &str {
            &self.shown
        }

        /// The address of `symbol`, from the first handle that has it.
        pub fn symbol(&self, symbol: &str) -> Option<*const u8> {
            let name = std::ffi::CString::new(symbol).ok()?;
            self.handles
                .iter()
                .map(|h| sys::symbol(*h, &name))
                .find(|p| !p.is_null())
                .map(|p| p as *const u8)
        }
    }

    /// The file names a library of link name `name` has on this system.
    fn file_names(name: &str) -> Vec<String> {
        if cfg!(windows) {
            vec![format!("{name}.dll"), format!("lib{name}.dll")]
        } else if cfg!(target_os = "macos") {
            vec![format!("lib{name}.dylib")]
        } else {
            vec![format!("lib{name}.so")]
        }
    }

    /// Open the library of link name `name`.
    pub fn open(name: &str, search: &[PathBuf]) -> Result<Library, String> {
        if let Some(handles) = sys::process_library(name) {
            return Ok(Library {
                handles,
                shown: format!("the process (link name '{name}')"),
            });
        }
        let mut tried = vec![];
        let candidates: Vec<PathBuf> = search
            .iter()
            .flat_map(|d| file_names(name).into_iter().map(move |f| d.join(f)))
            .filter(|p| p.is_file())
            .chain(file_names(name).into_iter().map(PathBuf::from))
            .collect();
        for path in candidates {
            match sys::load(&path) {
                Ok(h) => {
                    return Ok(Library {
                        handles: vec![h],
                        shown: path.display().to_string(),
                    });
                }
                Err(e) => tried.push(format!("{}: {e}", Path::new(&path).display())),
            }
        }
        Err(tried.join("; "))
    }

    #[cfg(unix)]
    mod sys {
        use std::{ffi::CStr, ffi::c_void, os::unix::ffi::OsStrExt, path::Path};

        /// The process's own symbols for the libraries the CLI is linked
        /// with: the C library, and on Linux `m`, `pthread` and `dl`.
        pub fn process_library(name: &str) -> Option<Vec<*mut c_void>> {
            let linked: &[&str] = if cfg!(target_os = "macos") {
                &["c", "m", "System", "pthread", "dl"]
            } else {
                &["c", "m", "pthread", "dl"]
            };
            linked.contains(&name).then(|| vec![libc::RTLD_DEFAULT])
        }

        pub fn load(path: &Path) -> Result<*mut c_void, String> {
            let c = std::ffi::CString::new(path.as_os_str().as_bytes())
                .map_err(|_| "a path with a NUL byte".to_owned())?;
            // SAFETY: `c` is a terminated path; the handle is never closed.
            let h = unsafe { libc::dlopen(c.as_ptr(), libc::RTLD_NOW | libc::RTLD_GLOBAL) };
            if h.is_null() {
                // SAFETY: dlerror returns the thread's last error or null.
                let e = unsafe { libc::dlerror() };
                return Err(if e.is_null() {
                    "dlopen failed".into()
                } else {
                    // SAFETY: dlerror's text is terminated.
                    unsafe { CStr::from_ptr(e) }.to_string_lossy().into_owned()
                });
            }
            Ok(h)
        }

        pub fn symbol(handle: *mut c_void, name: &CStr) -> *mut c_void {
            // SAFETY: `handle` is RTLD_DEFAULT or a live dlopen handle.
            unsafe { libc::dlsym(handle, name.as_ptr()) }
        }
    }

    #[cfg(windows)]
    mod sys {
        use std::{ffi::CStr, ffi::c_void, os::windows::ffi::OsStrExt, path::Path};

        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn LoadLibraryW(name: *const u16) -> *mut c_void;
            fn GetProcAddress(module: *mut c_void, name: *const i8) -> *mut c_void;
            fn GetLastError() -> u32;
        }

        /// The C library is the universal C runtime, with the older
        /// `msvcrt.dll` after it.
        pub fn process_library(name: &str) -> Option<Vec<*mut c_void>> {
            if name != "c" && name != "m" {
                return None;
            }
            let handles: Vec<_> = ["ucrtbase.dll", "msvcrt.dll"]
                .iter()
                .filter_map(|n| load(Path::new(n)).ok())
                .collect();
            (!handles.is_empty()).then_some(handles)
        }

        pub fn load(path: &Path) -> Result<*mut c_void, String> {
            // A wide path, so a directory outside the ANSI code page loads.
            let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
            if wide[..wide.len() - 1].contains(&0) {
                return Err("a path with a NUL character".into());
            }
            // SAFETY: `wide` is a terminated UTF-16 path; the module is
            // never freed.
            let h = unsafe { LoadLibraryW(wide.as_ptr()) };
            if h.is_null() {
                // SAFETY: reads the thread's last error code.
                return Err(format!("LoadLibrary error {}", unsafe { GetLastError() }));
            }
            Ok(h)
        }

        pub fn symbol(handle: *mut c_void, name: &CStr) -> *mut c_void {
            // SAFETY: `handle` is a live module handle.
            unsafe { GetProcAddress(handle, name.as_ptr().cast()) }
        }
    }
}

pub(crate) fn build(
    c: &Command<'_>,
    checked: &ffi_lowering::ForeignChecked,
    imports: &Imports,
) -> Result<PathBuf, String> {
    build_with_objects(c, checked, imports, None)
}

pub(crate) fn build_with_objects(
    c: &Command<'_>,
    checked: &ffi_lowering::ForeignChecked,
    imports: &Imports,
    prepared: Option<&[PathBuf]>,
) -> Result<PathBuf, String> {
    if c.entry != "main" {
        return Err("build currently requires entry 'main'".into());
    }
    let f = checked
        .world()
        .functions
        .get("main")
        .ok_or("missing main function")?;
    if !f.params.is_empty()
        || !(vesper::numeric::is_integer_name(f.result.name())
            || matches!(f.result.name(), "Unit" | ""))
    {
        return Err("executable main must take no arguments and return an integer or Unit".into());
    }
    let path = c.output.clone().unwrap_or_else(|| PathBuf::from("a.out"));
    // `native_code` runs the verifiers that capability effects
    // (`ConstTime`, `Realtime`, `DetFloat`) imply, as for any executable.
    c.ui.phase(crate::build_viz::Phase::Codegen);
    let (bytes, _) = checked
        .with_lowering(c.target, |world| {
            crate::native_code(
                vesper::check::IrInput::from_world(world),
                "main",
                c.target,
                (c.optimize, crate::NativeArtifact::Executable),
                &Default::default(),
                None,
                (&c.package.package, || "", c.ui),
            )
        })
        .map_err(|e| e.to_string())?;
    link_objects(c, checked, imports, &path, &bytes, [], prepared)
}

pub(crate) fn link_objects<'a>(
    c: &Command<'_>,
    checked: &ffi_lowering::ForeignChecked,
    imports: &Imports,
    path: &std::path::Path,
    caller: &[u8],
    dependencies: impl IntoIterator<Item = &'a [u8]>,
    prepared: Option<&[PathBuf]>,
) -> Result<PathBuf, String> {
    let scratch = LinkScratch::new(path)?;
    let object = scratch.0.join("vesper.o");
    fs::write(&object, caller).map_err(|e| e.to_string())?;
    let (names, used) = link_inputs(checked, imports);
    let mut snapshots = std::collections::BTreeMap::new();
    let mut objects = match prepared {
        Some(objects) => objects.to_vec(),
        None => {
            if !used.is_empty() {
                c.ui.park();
            }
            package_objects(c, &scratch.0, &used)?
        }
    };
    let isolated: std::collections::BTreeSet<_> = checked
        .calls()
        .iter()
        .filter(|call| call.handler == ffi_lowering::Handler::IsolatedMpk)
        .map(|call| call.library.clone())
        .collect();
    if !isolated.is_empty() {
        let gates = checked
            .isolation_source(&isolated)
            .map_err(|e| e.to_string())?;
        let source = scratch.0.join("bridge.c");
        fs::write(&source, gates).map_err(|e| e.to_string())?;
        objects.push(source);
        for (library, _) in imports
            .libraries()
            .filter(|(l, _)| isolated.contains(l.name()))
        {
            let link = library.link();
            let name = link.name();
            if link.mode() != vesper_ffi::sys::LinkMode::Static
                || imports.objects_provider(name).is_some()
                || names.iter().any(|(n, m)| n == name && *m != link.mode())
            {
                return Err(format!(
                    "isolated(mpk) requires a pinned static archive for {name}"
                ));
            }
            let file = format!("lib{name}.a");
            let path = c
                .link_search
                .iter()
                .map(|d| d.join(&file))
                .find(|p| p.is_file())
                .ok_or_else(|| format!("isolated(mpk) requires {file} in --link-search"))?;
            let bytes = fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            if blake3::hash(&bytes).as_bytes() != link.artifact_blake3() {
                return Err(format!(
                    "ArtifactMismatch: {file} differs from its declared BLAKE3 digest"
                ));
            }
            ffi_lowering::isolation::inspect(caller, &bytes).map_err(|e| e.to_string())?;
            // Link the inspected snapshot. Never search for the name again.
            if let Some(previous) = snapshots.get(name) {
                if fs::read(previous).map_err(|e| e.to_string())? != bytes {
                    return Err(format!("conflicting isolated archives for {name}"));
                }
                continue;
            }
            let pinned = scratch
                .0
                .join(format!("isolated.bridge.{}.a", snapshots.len()));
            fs::write(&pinned, bytes).map_err(|e| e.to_string())?;
            snapshots.insert(name.to_owned(), pinned);
        }
    }
    for (index, bytes) in dependencies.into_iter().enumerate() {
        let dependency_object = scratch.0.join(format!("vesper-dependencies-{index}.o"));
        fs::write(&dependency_object, bytes).map_err(|e| e.to_string())?;
        objects.push(dependency_object);
    }
    c.ui.phase(crate::build_viz::Phase::Link);
    c.ui.park();
    link_executable(c, &object, &objects, path, &names, &snapshots)
}

type LinkNames = Vec<(String, vesper_ffi::sys::LinkMode)>;

fn link_inputs(
    checked: &ffi_lowering::ForeignChecked,
    imports: &Imports,
) -> (LinkNames, std::collections::BTreeSet<String>) {
    // A package's objects provide its static libraries
    // (manuscript §16.3): they link in place of `lib<name>.a`.
    // A package's objects link only when the executable calls one of the
    // static libraries they provide.
    let mut names = checked.link_names();
    let mut used = std::collections::BTreeSet::new();
    names.retain(
        |(name, mode)| match (*mode, imports.objects_provider(name)) {
            (vesper_ffi::sys::LinkMode::Static, Some(package)) => {
                used.insert(package.to_owned());
                false
            }
            _ => true,
        },
    );
    (names, used)
}

pub(crate) struct PreparedObjects {
    _scratch: LinkScratch,
    pub paths: Vec<PathBuf>,
}

/// Freeze the actual inputs of the script link before looking up its executable.
pub(crate) fn prepare_script_objects(
    c: &Command<'_>,
    checked: &ffi_lowering::ForeignChecked,
    imports: &Imports,
    root: &Path,
) -> Result<Option<PreparedObjects>, String> {
    if c.package.objects.is_empty() {
        return Ok(None);
    }
    let (_, used) = link_inputs(checked, imports);
    if used.is_empty() {
        return Ok(None);
    }
    let scratch = LinkScratch::new(&root.join("script"))?;
    let mut paths = package_objects(c, &scratch.0, &used)?;
    for (i, path) in paths.iter_mut().enumerate() {
        if !path.starts_with(&scratch.0) {
            let mut copy = scratch.0.join(format!("prebuilt-{i}"));
            if let Some(extension) = path.extension() {
                copy.set_extension(extension);
            }
            fs::copy(&*path, &copy).map_err(|e| e.to_string())?;
            *path = copy;
        }
    }
    Ok(Some(PreparedObjects {
        _scratch: scratch,
        paths,
    }))
}

/// A private staging directory beside the output for source compilation and
/// link inputs. Its lifetime covers errors from either step.
struct LinkScratch(PathBuf);

impl LinkScratch {
    fn new(output: &std::path::Path) -> Result<Self, String> {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(0);
        loop {
            let serial = NEXT.fetch_add(1, Ordering::Relaxed);
            let path = output.with_file_name(format!(".vesper-link-{}-{serial}", process::id()));
            let builder = &mut fs::DirBuilder::new();
            #[cfg(unix)]
            {
                use std::os::unix::fs::DirBuilderExt;
                const OWNER_ONLY: u32 = 0o700;
                builder.mode(OWNER_ONLY);
            }
            match builder.create(&path) {
                Ok(()) => return Ok(Self(path)),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(format!("{}: {e}", path.display())),
            }
        }
    }
}

impl Drop for LinkScratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// The `[package] objects` of each package in `used` for the build target:
/// a prebuilt object as it is, or a C or assembly source compiled in the
/// private link directory.
fn package_objects(
    c: &Command<'_>,
    scratch: &std::path::Path,
    used: &std::collections::BTreeSet<String>,
) -> Result<Vec<PathBuf>, String> {
    let windows = vesper::native::windows::is_windows_target(c.target);
    let mut inputs = Vec::new();
    for (i, o) in c.package.objects.iter().enumerate() {
        if !used.contains(&o.package) {
            continue;
        }
        if let Some(file) = o.file_for(c.target)? {
            inputs.push((i, o, file));
        }
    }
    let linker = c.linker;
    let cache = (!windows && inputs.iter().any(|(_, _, file)| !prebuilt_object(file)))
        .then(|| object_cache::ObjectCache::open(linker))
        .flatten();
    let build = |&(index, object, file): &(usize, &PackageObject, &Path)| {
        compile_package_object(
            linker,
            scratch,
            windows,
            index,
            object,
            file,
            cache.as_ref(),
        )
    };
    const MAX_FOREIGN_COMPILE_JOBS: usize = 4;
    let workers = if !windows && linker == crate::DEFAULT_C_DRIVER {
        let sources = inputs
            .iter()
            .filter(|(_, _, file)| !prebuilt_object(file))
            .count();
        thread::available_parallelism()
            .map_or(1, usize::from)
            .min(MAX_FOREIGN_COMPILE_JOBS)
            .min(sources)
    } else {
        1
    };
    let objects: Vec<PathBuf> = if workers <= 1 {
        inputs.iter().map(build).collect::<Result<_, _>>()?
    } else {
        // The scratch paths are private to the invocation and indexed by the
        // manifest. Join contiguous batches in manifest order so both linking
        // and the first reported build error retain that order.
        thread::scope(|scope| {
            let mut pending = Vec::new();
            for batch in inputs.chunks(inputs.len().div_ceil(workers)) {
                pending.push(
                    scope.spawn(move || batch.iter().map(build).collect::<Result<Vec<_>, _>>()),
                );
            }
            let mut objects = Vec::with_capacity(inputs.len());
            for batch in pending {
                let mut compiled = batch
                    .join()
                    .unwrap_or_else(|panic| std::panic::resume_unwind(panic))?;
                objects.append(&mut compiled);
            }
            Ok::<_, String>(objects)
        })?
    };
    let Some(cache) = cache else {
        return Ok(objects);
    };
    let mut linked = Vec::new();
    let mut first = 0;
    for group in inputs.chunk_by(|(_, a, _), (_, b, _)| a.package == b.package) {
        let members = &objects[first..first + group.len()];
        if let Some(archive) = cache.archive(scratch, first, members) {
            linked.push(archive);
        } else {
            linked.extend_from_slice(members);
        }
        first += group.len();
    }
    Ok(linked)
}

fn prebuilt_object(file: &Path) -> bool {
    matches!(
        file.extension().and_then(|e| e.to_str()),
        Some(UNIX_OBJECT_EXTENSION | WINDOWS_OBJECT_EXTENSION)
    )
}

fn compile_package_object(
    linker: &str,
    scratch: &Path,
    windows: bool,
    index: usize,
    object: &PackageObject,
    file: &Path,
    cache: Option<&object_cache::ObjectCache>,
) -> Result<PathBuf, String> {
    if prebuilt_object(file) {
        return Ok(file.to_path_buf());
    }
    let assembled = scratch.join(format!(
        "vesper-asm{index}.{}",
        if windows {
            WINDOWS_OBJECT_EXTENSION
        } else {
            UNIX_OBJECT_EXTENSION
        }
    ));
    if windows {
        vesper::native::windows::assemble(file, &assembled)
            .map_err(|e| format!("{}: {e}", object.display))?;
        return Ok(assembled);
    }
    const MASM_SOURCE_EXTENSION: &str = "asm";
    let extension = file.extension().and_then(|e| e.to_str());
    if extension == Some(MASM_SOURCE_EXTENSION) {
        return Err(format!(
            "{}: MASM source (.asm) assembles only for Windows targets; use a per-target path for the others",
            object.display
        ));
    }
    if cache.is_some_and(|cache| cache.compile(file, &assembled).is_some()) {
        return Ok(assembled);
    }
    // The C compiler driver that links also compiles `.c` and assembles
    // (running the C preprocessor over `.S`).
    let mut command = process::Command::new(linker);
    if extension == Some(C_SOURCE_EXTENSION) {
        command.arg(C_OPTIMIZATION);
    }
    let result = command
        .arg("-c")
        .arg(file)
        .arg("-o")
        .arg(&assembled)
        .output()
        .map_err(|e| format!("could not invoke assembler '{linker}': {e}"))?;
    if !result.status.success() {
        return Err(format!(
            "{}: assembler '{linker}' failed:\n{}",
            object.display,
            String::from_utf8_lossy(&result.stderr).trim_end()
        ));
    }
    Ok(assembled)
}

/// Link `object`, the package `objects` and the libraries `names` into
/// `path`.
fn link_executable(
    c: &Command<'_>,
    object: &std::path::Path,
    objects: &[PathBuf],
    path: &std::path::Path,
    names: &[(String, vesper_ffi::sys::LinkMode)],
    snapshots: &std::collections::BTreeMap<String, PathBuf>,
) -> Result<PathBuf, String> {
    if vesper::native::windows::is_windows_target(c.target) {
        // Windows (runtime glue gap G11): link.exe or lld-link, as for any
        // Windows executable, with each library's import or static `.lib`.
        return link_windows(c, object, objects, path, names);
    }
    let mut link = crate::host_linker(c.linker);
    link.arg(object);
    if !snapshots.is_empty() {
        let layout = object.with_extension("bridge.ld");
        fs::write(&layout, ffi_lowering::isolation::LAYOUT).map_err(|e| e.to_string())?;
        link.arg(ffi_lowering::isolation::WRAP)
            .arg("-T")
            .arg(layout);
    }
    for input in objects {
        if input
            .extension()
            .is_some_and(|ext| ext == ARCHIVE_EXTENSION)
        {
            link.arg("-Wl,--whole-archive")
                .arg(input)
                .arg("-Wl,--no-whole-archive");
        } else {
            link.arg(input);
        }
    }
    link.arg("-o").arg(path);
    if cfg!(all(target_os = "macos", target_arch = "aarch64")) && c.target.is_none() {
        link.arg("-Wl,-adhoc_codesign");
    }
    for dir in c.link_search {
        link.arg("-L").arg(dir);
    }
    for (name, mode) in names {
        if let Some(archive) = snapshots.get(name) {
            link.arg(archive);
            continue;
        }
        match mode {
            vesper_ffi::sys::LinkMode::Dynamic => {
                link.arg(format!("-l{name}"));
            }
            // A static library links its archive even when a shared one sits
            // beside it: the archive's path where a search directory has it,
            // else `-Bstatic` (GNU and LLVM linkers).
            vesper_ffi::sys::LinkMode::Static => {
                match c
                    .link_search
                    .iter()
                    .map(|d| d.join(format!("lib{name}.a")))
                    .find(|p| p.is_file())
                {
                    Some(archive) => {
                        link.arg(archive);
                    }
                    None if cfg!(target_os = "macos") => {
                        link.arg(format!("-l{name}"));
                    }
                    None => {
                        link.args(["-Wl,-Bstatic", &format!("-l{name}"), "-Wl,-Bdynamic"]);
                    }
                }
            }
        }
    }
    // A Rust staticlib (such as the standard I/O host) needs the platform's
    // threading and dynamic-loading libraries.
    if !names.is_empty() && !cfg!(target_os = "macos") {
        link.args(["-lpthread", "-ldl"]);
    }
    link.arg("-lm");
    let status = link
        .status()
        .map_err(|e| format!("could not invoke native linker '{}': {e}", c.linker))?;
    if !status.success() {
        return Err("native linker failed".into());
    }
    Ok(path.to_path_buf())
}

/// The Rust static libraries a `.vsys` links by name besides the standard
/// I/O host (their archives embed no system libraries).
const RUST_STATIC_SYS_LIBRARIES: [&str; 2] = ["vesper_crypto_sys", "vesper_cranelift_sys"];

/// The libraries a Rust static library (such as the standard I/O host)
/// needs on Windows, beside the C runtime the linker always adds.
const WINDOWS_RUST_SYSTEM_LIBRARIES: [&str; 8] = [
    "advapi32.lib",
    "bcrypt.lib",
    "ntdll.lib",
    "userenv.lib",
    "ws2_32.lib",
    "dbghelp.lib",
    "synchronization.lib",
    "legacy_stdio_definitions.lib",
];

/// Link a Windows executable from `object` and the `.lib` of every link name
/// in `names` (runtime glue gap G11). The C library (`c`, `m`) is the static
/// MSVC runtime every Windows executable already links. Another library is
/// `<name>.lib` (an import library for a DLL, or a static archive) from the
/// first `--link-search` directory that has it, else from the linker's
/// `LIB` path.
fn link_windows(
    c: &Command<'_>,
    object: &std::path::Path,
    objects: &[PathBuf],
    output: &std::path::Path,
    names: &[(String, vesper_ffi::sys::LinkMode)],
) -> Result<PathBuf, String> {
    let mut inputs = vec![object.to_path_buf()];
    inputs.extend_from_slice(objects);
    let mut rust = false;
    for (name, _) in names {
        if matches!(name.as_str(), "c" | "m") {
            continue;
        }
        rust |= name == STD_HOST || RUST_STATIC_SYS_LIBRARIES.contains(&name.as_str());
        let file = format!("{name}.lib");
        inputs.push(
            c.link_search
                .iter()
                .map(|d| d.join(&file))
                .find(|p| p.is_file())
                .unwrap_or_else(|| PathBuf::from(&file)),
        );
    }
    if rust {
        inputs.extend(WINDOWS_RUST_SYSTEM_LIBRARIES.iter().map(PathBuf::from));
    }
    // As for other Windows builds, the default `cc` means "find the MSVC
    // linker".
    let explicit = (c.linker != crate::DEFAULT_C_DRIVER).then(|| PathBuf::from(c.linker));
    vesper::native::windows::link(&inputs, output, explicit.as_deref()).map_err(|e| e.to_string())
}
