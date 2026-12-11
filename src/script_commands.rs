//! Single-file script CLI and execution tiers.
#[cfg(test)]
mod recheck_tests;

use crate::{DEFAULT_FUEL, package_diagnostics, tool_commands, vsys_commands};
use std::{
    collections::BTreeSet,
    env,
    ffi::{OsStr, OsString},
    fs,
    io::{self, Read},
    path::{Path, PathBuf},
    process,
};
use vesper::{
    ffi_lowering,
    packages::script::{self, Frontmatter, NativeTemplates, Script, Tier},
    runtime::Value,
};
use vesper_loom_cas::{CasError, DerivationInputs, Domain, ObjectId, Store, Tree, blob_id};

const AGENT_MODE: &str = "VESPER_AGENT_MODE";
const CACHE_OVERRIDE: &str = "VESPER_SCRIPT_CACHE";
const EMBED_FLAG: &str = "--embed";
const SHEBANG_OPTION_PREFIX_LENGTH: u64 = 5;
const WASI_BACKEND_OPTION: &str = "wasi_backend";
const CALLER_DERIVATION: &str = "vesper.script.caller.v1";
const CALLER_OBJECT_SUFFIX: &str = ".o";
const LIBRARY_DERIVATION: &str = "vesper.script.library.v1";
const LIBRARY_SUFFIX: &str = ".vlib";
const CONCRETE_LIBRARY_MAGIC: &[u8] = b"VLIB\x01";
const TEMPLATE_LIBRARY_MAGIC: &[u8] = b"VLIB\x02";

#[derive(Default)]
struct Options {
    tier: Option<Tier>,
    ceiling: Option<BTreeSet<String>>,
    fuel: Option<u64>,
    locked: bool,
    read: Vec<OsString>,
    write: Vec<OsString>,
    env: Vec<OsString>,
}

impl Options {
    fn set_tier(&mut self, tier: Tier) -> Result<(), String> {
        if self.tier.replace(tier).is_some() {
            return Err("choose one of --aot, --jit or --sandbox".into());
        }
        Ok(())
    }

    fn parse(
        &mut self,
        flag: &OsStr,
        args: &mut impl Iterator<Item = OsString>,
    ) -> Result<(), String> {
        let text = flag.to_str().ok_or("script option is not UTF-8")?;
        let (name, inline) = text
            .split_once('=')
            .map_or((text, None), |(name, value)| (name, Some(value)));
        if inline.is_none()
            && let Some(tier) = script_tier(name)
        {
            return self.set_tier(tier);
        }
        let mut value = || {
            inline
                .map(OsString::from)
                .or_else(|| args.next())
                .ok_or_else(|| format!("{name} requires a value"))
        };
        match (name, inline) {
            ("--locked", None) => self.locked = true,
            ("--allow-read", _) => self.read.push(value()?),
            ("--allow-write", _) => self.write.push(value()?),
            ("--allow-env", _) => self.env.push(value()?),
            ("--fuel", _) => {
                self.fuel = Some(
                    value()?
                        .to_str()
                        .and_then(|v| v.parse().ok())
                        .filter(|&v| v > 0)
                        .ok_or("--fuel requires a positive integer")?,
                );
            }
            ("--capability-ceiling", _) => self.ceiling = Some(parse_ceiling(value()?)?),
            _ => return Err(format!("unknown script option '{text}'")),
        }
        Ok(())
    }
}

fn parse_ceiling(value: OsString) -> Result<BTreeSet<String>, String> {
    let text = value.to_str().ok_or("--capability-ceiling must be UTF-8")?;
    if text.is_empty() {
        return Ok(BTreeSet::new());
    }
    let mut names = BTreeSet::new();
    let mut start = 0;
    let mut brackets = 0usize;
    for (i, c) in text.char_indices().chain([(text.len(), ',')]) {
        match c {
            '[' => brackets += 1,
            ']' => {
                brackets = brackets
                    .checked_sub(1)
                    .ok_or("unbalanced capability ceiling")?
            }
            ',' if brackets == 0 => {
                let name = text[start..i].trim();
                if name.is_empty() || !names.insert(name.to_owned()) {
                    return Err("empty or repeated capability in --capability-ceiling".into());
                }
                start = i + 1;
            }
            _ => {}
        }
    }
    if brackets != 0 {
        return Err("unbalanced capability ceiling".into());
    }
    Ok(names)
}

pub(crate) fn path_is_script(path: &Path) -> bool {
    if path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("ves"))
        && !path.is_dir()
    {
        return true;
    }
    let Ok(meta) = path.metadata() else {
        return false;
    };
    if !meta.is_file() {
        return false;
    }
    let mut bytes = Vec::new();
    fs::File::open(path)
        .and_then(|f| f.take(SHEBANG_OPTION_PREFIX_LENGTH).read_to_end(&mut bytes))
        .is_ok()
        && bytes
            .strip_prefix(vesper_syntax::lexer::UTF8_BOM.as_bytes())
            .unwrap_or(&bytes)
            .starts_with(vesper_syntax::lexer::SHEBANG_PREFIX.as_bytes())
}

pub(crate) fn is_script_source(source: &str) -> bool {
    let (_, shebang) = vesper_syntax::lexer::script_prefix(source);
    shebang != 0
        || source[..vesper_syntax::lexer::script_header_end(source)]
            .lines()
            .any(|line| {
                line.trim_start_matches(vesper_syntax::lexer::UTF8_BOM)
                    .strip_prefix(vesper_syntax::lexer::INNER_DOC_PREFIX)
                    .is_some_and(|doc| doc.trim() == "```loom")
            })
        || script::has_syntax(source)
}

pub(crate) fn uses_script_entry(argv: &[OsString]) -> bool {
    let Some(first) = argv.first() else {
        return false;
    };
    if first == "resolve" && argv.get(1).is_some_and(|arg| arg == EMBED_FLAG) {
        return true;
    }
    if first.to_str().and_then(script_tier).is_some() || direct_script(first) {
        return true;
    }
    let Some(command @ ("run" | "jit" | "check" | "build")) = first.to_str() else {
        return false;
    };
    argv[1..].iter().any(|arg| {
        (matches!(command, "run" | "jit") && (is_script_flag(arg) || arg == "--"))
            || (!arg.as_encoded_bytes().starts_with(b"-")
                && (source_selects_script(Path::new(arg))
                    || command == "run" && agent_mode() && path_is_script(Path::new(arg))))
    })
}

pub(crate) fn is_embed_flag(flag: &OsStr) -> bool {
    flag == EMBED_FLAG
}

fn direct_script(arg: &OsStr) -> bool {
    !arg.as_encoded_bytes().starts_with(b"-")
        && arg.to_str().is_none_or(|name| {
            !crate::COMPILER_COMMANDS.contains(&name) && !tool_commands::TOOLS.contains(&name)
        })
        && path_is_script(Path::new(arg))
}

fn source_selects_script(path: &Path) -> bool {
    path_is_script(path) && fs::read_to_string(path).is_ok_and(|source| is_script_source(&source))
}

fn agent_mode() -> bool {
    env::var_os(AGENT_MODE).is_some_and(|value| value == "1")
}

fn is_script_flag(flag: &OsStr) -> bool {
    flag.to_str().is_some_and(|flag| {
        let name = flag.split_once('=').map_or(flag, |(name, _)| name);
        script_tier(name).is_some()
            || matches!(
                name,
                "--allow-read"
                    | "--allow-write"
                    | "--allow-env"
                    | "--capability-ceiling"
                    | "--locked"
            )
    })
}

fn script_tier(flag: &str) -> Option<Tier> {
    match flag {
        "--aot" => Some(Tier::Aot),
        "--jit" => Some(Tier::Jit),
        "--sandbox" => Some(Tier::Sandbox),
        _ => None,
    }
}

pub(crate) fn execute(argv: &[OsString]) -> Result<Option<i32>, String> {
    let Some(first) = argv.first() else {
        return Ok(None);
    };
    if first == "resolve" && argv.get(1).is_some_and(|arg| is_embed_flag(arg)) {
        let [_, _, path] = argv else {
            return Err("usage: vesper resolve --embed SCRIPT.ves".into());
        };
        resolve_embed(Path::new(path))?;
        return Ok(Some(0));
    }
    let cli_run = first == "run";
    let cli_jit = first == "jit";
    let direct = direct_script(first);
    let direct_tier = first.to_str().and_then(script_tier);
    if !direct && direct_tier.is_none() && !cli_run && !cli_jit {
        return Ok(None);
    }
    let mut options = Options::default();
    let (path, trailing) = if direct {
        (&argv[0], argv[1..].to_vec())
    } else if let Some(tier) = direct_tier {
        let path = argv.get(1).ok_or("missing script file")?;
        if !path_is_script(Path::new(path)) {
            return Err("a direct tier flag must be followed by a script path".into());
        }
        // env -S can source this flag from the script itself. In agent mode
        // a native override must use an explicit run or jit command.
        if !agent_mode() {
            options.set_tier(tier)?;
        }
        (path, argv[2..].to_vec())
    } else {
        let dashdash = argv.iter().position(|a| a == "--").unwrap_or(argv.len());
        let launcher_args = &argv[1..dashdash];
        let flag = launcher_args.iter().any(|arg| is_script_flag(arg));
        let source_script = launcher_args
            .iter()
            .filter(|arg| !arg.as_encoded_bytes().starts_with(b"-"))
            .any(|arg| {
                source_selects_script(Path::new(arg))
                    || cli_run && agent_mode() && path_is_script(Path::new(arg))
            });
        if !flag && !source_script && dashdash == argv.len() {
            return Ok(None);
        }
        if launcher_args
            .iter()
            .any(|arg| arg == "--help" || arg == "-h")
        {
            print!("{}", crate::SCRIPT_HELP);
            return Ok(Some(0));
        }
        if cli_jit {
            options.set_tier(Tier::Jit)?;
        }
        let mut args = launcher_args.iter();
        let mut path = None;
        while let Some(arg) = args.next() {
            if arg.as_encoded_bytes().starts_with(b"-") {
                options.parse(arg, &mut args.by_ref().cloned())?;
            } else if path.replace(arg).is_some() {
                return Err(
                    "expected a single script path, followed by script arguments after --".into(),
                );
            }
        }
        (
            path.ok_or("missing script file")?,
            argv.get(dashdash + 1..).unwrap_or_default().to_vec(),
        )
    };
    let path = Path::new(path);
    // `run PACKAGE -- ...` remains on the package CLI.
    if !direct && path.is_dir() && !argv.iter().any(|arg| is_script_flag(arg)) {
        return Ok(None);
    }
    let source =
        fs::read_to_string(path).map_err(|error| format!("{}: {error}", path.display()))?;
    let front =
        Frontmatter::read(&source).map_err(|error| format!("{}: {error}", path.display()))?;
    let tier = options
        .tier
        .or_else(|| {
            if agent_mode() {
                Some(Tier::Sandbox)
            } else {
                front.tier()
            }
        })
        .unwrap_or(Tier::Aot);
    if tier != Tier::Sandbox
        && (!options.read.is_empty()
            || !options.write.is_empty()
            || !options.env.is_empty()
            || options.fuel.is_some())
    {
        return Err(
            "--allow-read, --allow-write, --allow-env and --fuel require --sandbox for a script"
                .into(),
        );
    }
    let target = (tier == Tier::Sandbox).then_some(vesper::wasm_backend::TARGET);
    let jit_args = (tier == Tier::Jit).then(|| {
        std::iter::once(path.as_os_str().to_owned())
            .chain(trailing.iter().cloned())
            .collect::<Vec<_>>()
    });
    let script = script::load(
        path,
        &source,
        front,
        script::LoadOptions {
            target,
            cli_ceiling: options.ceiling.as_ref(),
            locked: options.locked,
            jit_args: jit_args.as_deref(),
            ..Default::default()
        },
    )
    .map_err(|error| format!("{}: {error}", path.display()))?;
    if !script.package.ok() {
        package_diagnostics(&script.package, &script.package.diagnostics, false, None);
        return Err("script package failed to load".into());
    }
    let imports = script.package.imports(None)?;
    let checked =
        ffi_lowering::check_module(&script.package.module, &imports).map_err(|error| {
            let localized: Vec<_> = error
                .diagnostics
                .iter()
                .map(|d| script.package.sources.localize(d))
                .collect();
            package_diagnostics(&script.package, &localized, false, None);
            error.to_string()
        })?;
    verify_effects(&script, &checked)?;
    let entry = checked
        .world()
        .functions
        .get("main")
        .ok_or("missing main function")?;
    if !entry.params.is_empty()
        || !(vesper::numeric::is_integer_name(entry.result.name())
            || matches!(entry.result.name(), "Unit" | ""))
    {
        return Err("script main must take no arguments and return an integer or Unit".into());
    }
    #[cfg(windows)]
    crate::script_windows::guard_process_tree()
        .map_err(|error| format!("could not supervise the Windows script process tree: {error}"))?;
    let status = match tier {
        Tier::Jit => {
            let host =
                vsys_commands::host_symbols(&imports.for_host_calls(checked.calls()), "jit", &[])?;
            let symbols: Vec<_> = host
                .iter()
                .map(|(name, addr)| (name.as_str(), *addr))
                .collect();
            let result = checked
                .jit_with_options("main", &symbols, true)
                .map_err(|e| e.to_string())?;
            exit_value(result)?
        }
        Tier::Aot => {
            let mut command = vsys_commands::Command {
                command: "build",
                format: "",
                package: &script.package,
                module: &script.package.module,
                entry: "main",
                output: None,
                target: None,
                optimize: true,
                linker: "cc",
                link_search: &[],
                json: false,
                ui: &crate::build_viz::BuildUi::default(),
                exclusive: false,
            };
            let cache = ArtifactCache::open(cache_root()?)?;
            let prepared =
                vsys_commands::prepare_script_objects(&command, &checked, &imports, &cache.root)?;
            let objects = prepared.as_ref().map_or(&[][..], |o| o.paths.as_slice());
            let cached = cache_artifact(&cache, &script, &source, tier, objects, |output| {
                command.output = Some(output.to_owned());
                let split = script
                    .aot_partition(&checked, &imports)
                    .and_then(|partition| {
                        cache
                            .script_objects(&script.dependency_inputs, &checked, &partition)
                            .ok()
                            .flatten()
                    });
                if let Some(ScriptObjects { caller, libraries }) = split {
                    vsys_commands::link_objects(
                        &command,
                        &checked,
                        &imports,
                        output,
                        &caller,
                        libraries.iter().map(LibraryObject::payload),
                        Some(objects),
                    )
                    .map(|_| BuiltArtifact::File)
                } else {
                    vsys_commands::build_with_objects(&command, &checked, &imports, Some(objects))
                        .map(|_| BuiltArtifact::File)
                }
            })?;
            launch(&cached, path, &trailing)?
        }
        Tier::Sandbox => {
            let cache = ArtifactCache::open(cache_root()?)?;
            let cached = cache_artifact(&cache, &script, &source, tier, &[], |_| {
                let artifact = vesper::wasm_backend::compile_script(checked.world(), "main")
                    .map_err(|e| e.to_string())?;
                Ok(BuiltArtifact::Bytes(artifact.component))
            })?;
            let mut args = vec![
                cached.into_os_string(),
                options.fuel.unwrap_or(DEFAULT_FUEL).to_string().into(),
            ];
            for (flag, values) in [
                ("--allow-read", options.read),
                ("--allow-write", options.write),
                ("--allow-env", options.env),
            ] {
                for value in values {
                    args.extend([OsString::from(flag), value]);
                }
            }
            args.extend([OsString::from("--"), path.as_os_str().to_owned()]);
            args.extend(trailing);
            tool_commands::exit_code(tool_commands::run(tool_commands::SANDBOX_TOOL, &args)?)
        }
    };
    Ok(Some(status))
}

fn resolve_embed(path: &Path) -> Result<(), String> {
    let fs_error = |error| format!("{}: {error}", path.display());
    let target = path.canonicalize().map_err(fs_error)?;
    let source = fs::read_to_string(&target).map_err(fs_error)?;
    match script::embed_lock(path, &source)? {
        Ok(output) if output == source => Ok(()),
        Ok(output) => {
            let permissions = target.metadata().map_err(fs_error)?.permissions();
            if fs::read_to_string(&target).map_err(fs_error)? != source {
                return Err(format!("{} changed during resolution", path.display()));
            }
            vesper::atomic_file::atomic_write_with_permissions(
                &target,
                output.as_bytes(),
                Some(permissions),
            )
        }
        Err(package) => {
            package_diagnostics(&package, &package.diagnostics, false, None);
            Err("script package failed to resolve".into())
        }
    }
}

fn verify_effects(script: &Script, checked: &ffi_lowering::ForeignChecked) -> Result<(), String> {
    let root = script.package.root_module;
    for function in checked
        .world()
        .functions
        .values()
        .filter(|function| script.package.sources.file_at(function.span.start) == root)
    {
        for effect in &function.effects.instances {
            if !allowed(&script.ceiling, effect) {
                return Err(format!(
                    "E0115: function {} requests {} outside the script capability ceiling",
                    function.name, effect.name
                ));
            }
        }
    }
    for call in checked.calls() {
        let capability = format!("Ffi[{}]", call.library);
        if !script.ceiling.contains(&capability) {
            return Err(format!(
                "E0115: foreign call requests {capability} outside the script capability ceiling"
            ));
        }
        if script.forbid_unsafe_ffi && script.package.sources.file_at(call.span.start) == root {
            return Err(format!(
                "E0115: direct calls to {} require forbid_unsafe_ffi = false",
                call.library
            ));
        }
    }
    Ok(())
}

pub(crate) fn check(script: &Script, json: bool, target: Option<&str>) -> Result<(), String> {
    let imports = script
        .package
        .imports(target.filter(|target| *target != vesper::wasm_backend::TARGET))?;
    let checked =
        ffi_lowering::check_module(&script.package.module, &imports).map_err(|error| {
            let localized: Vec<_> = error
                .diagnostics
                .iter()
                .map(|d| script.package.sources.localize(d))
                .collect();
            package_diagnostics(&script.package, &localized, json, None);
            error.to_string()
        })?;
    verify_effects(script, &checked)
}

fn allowed(ceiling: &BTreeSet<String>, effect: &vesper::ast::Effect) -> bool {
    if let Some(library) = effect.name.strip_prefix(ffi_lowering::EFFECT_PREFIX) {
        return ceiling.contains(&format!("Ffi[{library}]"));
    }
    if effect.args.is_empty()
        || matches!(effect.name.as_str(), "Alloc" | "Fail") && ceiling.contains(&effect.name)
    {
        return ceiling.contains(&effect.name);
    }
    ceiling.contains(&format!(
        "{}[{}]",
        effect.name,
        effect
            .args
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join(",")
    ))
}

fn exit_value(value: Value) -> Result<i32, String> {
    match value {
        Value::Int(n) | Value::SInt(n, _) => Ok(n as i32),
        Value::UInt(n, _) => Ok(n as i32),
        Value::Wide { pattern, .. } => Ok(pattern as i32),
        Value::Tuple(parts) if parts.is_empty() => Ok(0),
        other => Err(format!("invalid script exit value {other}")),
    }
}

fn launch(exe: &Path, script: &Path, args: &[OsString]) -> Result<i32, String> {
    let mut command = process::Command::new(exe);
    command.args(args);
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.arg0(script);
        Err(format!("{}: {}", exe.display(), command.exec()))
    }
    #[cfg(not(unix))]
    {
        let _ = script;
        command
            .status()
            .map(tool_commands::exit_code)
            .map_err(|e| format!("{}: {e}", exe.display()))
    }
}

fn cache_root() -> Result<PathBuf, String> {
    let absolute = |var| {
        env::var_os(var)
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
    };
    let root = absolute(CACHE_OVERRIDE).or_else(|| {
        if cfg!(windows) {
            absolute("LOCALAPPDATA").map(|p| p.join("Vesper/Cache/scripts"))
        } else if cfg!(target_os = "macos") {
            absolute("HOME").map(|p| p.join("Library/Caches/org.vesper-lang/scripts"))
        } else {
            absolute("XDG_CACHE_HOME")
                .or_else(|| absolute("HOME").map(|p| p.join(".cache")))
                .map(|p| p.join("vesper/scripts"))
        }
    });
    root.ok_or_else(|| {
        format!("cannot locate a user cache; set {CACHE_OVERRIDE} to an absolute directory")
    })
}

struct ArtifactCache {
    root: PathBuf,
    cas: Store,
    compiler: String,
    host: &'static str,
}

struct LibraryObject {
    bytes: Vec<u8>,
    offset: usize,
    templates: Option<std::ops::Range<usize>>,
}

struct ScriptObjects {
    caller: Vec<u8>,
    libraries: Vec<LibraryObject>,
}

impl LibraryObject {
    fn payload(&self) -> &[u8] {
        &self.bytes[self.offset..]
    }

    fn template_payload(&self) -> Option<&[u8]> {
        self.templates.clone().map(|range| &self.bytes[range])
    }
}

/// `VLIB\x01` carries a sized checked header and an aligned object;
/// `VLIB\x02` adds a sized portable Place IR section before alignment.
struct LibrarySections<'a> {
    header: &'a [u8],
    templates: Option<std::ops::Range<usize>>,
    object_offset: usize,
}

fn library_sections(bytes: &[u8]) -> Option<LibrarySections<'_>> {
    fn section(bytes: &[u8], offset: usize) -> Option<std::ops::Range<usize>> {
        let encoded = bytes.get(offset..)?.first_chunk::<{ size_of::<u64>() }>()?;
        let len = usize::try_from(u64::from_le_bytes(*encoded)).ok()?;
        let start = offset.checked_add(encoded.len())?;
        let end = start.checked_add(len)?;
        (end <= bytes.len()).then_some(start..end)
    }

    let (prefix, has_templates) = if bytes.starts_with(CONCRETE_LIBRARY_MAGIC) {
        (CONCRETE_LIBRARY_MAGIC, false)
    } else if bytes.starts_with(TEMPLATE_LIBRARY_MAGIC) {
        (TEMPLATE_LIBRARY_MAGIC, true)
    } else {
        return None;
    };
    let header = section(bytes, prefix.len())?;
    let templates = if has_templates {
        Some(section(bytes, header.end)?)
    } else {
        None
    };
    let end = templates.as_ref().map_or(header.end, |section| section.end);
    let object_offset = end.checked_next_multiple_of(align_of::<u64>())?;
    if object_offset >= bytes.len() || bytes.get(end..object_offset)?.iter().any(|&byte| byte != 0)
    {
        return None;
    }
    Some(LibrarySections {
        header: &bytes[header],
        templates,
        object_offset,
    })
}

fn library_bundle(header: &[u8], templates: &[u8], object: &[u8]) -> Vec<u8> {
    let prefix = if templates.is_empty() {
        CONCRETE_LIBRARY_MAGIC
    } else {
        TEMPLATE_LIBRARY_MAGIC
    };
    let mut bytes = prefix.to_vec();
    bytes.extend_from_slice(&(header.len() as u64).to_le_bytes());
    bytes.extend_from_slice(header);
    if !templates.is_empty() {
        bytes.extend_from_slice(&(templates.len() as u64).to_le_bytes());
        bytes.extend_from_slice(templates);
    }
    bytes.resize(bytes.len().next_multiple_of(align_of::<u64>()), 0);
    bytes.extend_from_slice(object);
    bytes
}

enum BuiltArtifact {
    File,
    Bytes(Vec<u8>),
}

impl ArtifactCache {
    fn open(root: PathBuf) -> Result<Self, String> {
        let filesystem = |error: io::Error| format!("{}: {error}", root.display());
        let mut directory = fs::DirBuilder::new();
        directory.recursive(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            directory.mode(0o700);
        }
        directory.create(&root).map_err(filesystem)?;
        let meta = fs::symlink_metadata(&root).map_err(filesystem)?;
        if !meta.is_dir() || !cache_is_private(&meta) {
            return Err(format!(
                "{} must be a private directory owned by the current user",
                root.display()
            ));
        }
        let cas = Store::open(root.join("cas")).map_err(|error| error.to_string())?;
        let compiler = compiler_identity().map_err(filesystem)?;
        let (host, _) = vesper::packages::vsys_target(None)?;
        Ok(Self {
            root,
            cas,
            compiler,
            host,
        })
    }

    fn caller_object(
        &self,
        dependency_inputs: &std::collections::BTreeMap<String, [u8; 32]>,
        partition: &script::AotPartition,
        libraries: &[LibraryObject],
    ) -> Result<Vec<u8>, String> {
        let inputs = self.caller_inputs(
            partition.caller.world(),
            &partition.caller_input,
            &partition.interfaces,
            dependency_inputs,
            libraries,
        )?;
        self.input(&partition.caller_input)?;
        for header in partition.interfaces.values() {
            self.cas
                .put_blob(Domain::Interface, header)
                .map_err(|e| e.to_string())?;
        }
        for (name, digest) in dependency_inputs {
            if !partition.interfaces.contains_key(name) {
                self.input(digest)?;
            }
        }
        let sections = libraries.iter().filter_map(LibraryObject::template_payload);
        for section in sections.clone() {
            self.cas
                .put_blob(Domain::Interface, section)
                .map_err(|error| error.to_string())?;
        }
        let (_, bytes) = self.artifact(&inputs, CALLER_OBJECT_SUFFIX, |_| {
            let mut templates = NativeTemplates::default();
            let mut has_templates = false;
            for section in sections {
                templates.add_section(section)?;
                has_templates = true;
            }
            partition
                .caller
                .with_lowering(None, |world| {
                    vesper::native::script_caller_object_with_templates(
                        world,
                        "main",
                        None,
                        &partition.imports,
                        has_templates.then_some(&templates),
                    )
                })
                .map(BuiltArtifact::Bytes)
                .map_err(|error| error.to_string())
        })?;
        Ok(bytes)
    }

    fn caller_inputs(
        &self,
        world: &vesper::check::World,
        caller_input: &[u8],
        interfaces: &std::collections::BTreeMap<String, Vec<u8>>,
        dependency_inputs: &std::collections::BTreeMap<String, [u8; 32]>,
        libraries: &[LibraryObject],
    ) -> Result<DerivationInputs, String> {
        let isa = vesper::native::object_isa_optimized(world, None, true)?;
        let mut inputs = DerivationInputs::new(Domain::Artifact, CALLER_DERIVATION, &self.compiler)
            .with_target(self.host)
            .with_input("caller", blob_id(Domain::Source, caller_input));
        for flag in isa.flags().iter().chain(isa.isa_flags()) {
            inputs = inputs.with_option(flag.name, flag.value_string());
        }
        for (name, header) in interfaces {
            inputs = inputs.with_input(name, blob_id(Domain::Interface, header));
        }
        for (name, digest) in dependency_inputs {
            if !interfaces.contains_key(name) {
                inputs = inputs.with_input(name, blob_id(Domain::Source, digest));
            }
        }
        for (index, library) in libraries.iter().enumerate() {
            if let Some(section) = library.template_payload() {
                inputs = inputs.with_input(
                    format!("place-ir-template-{index}"),
                    blob_id(Domain::Interface, section),
                );
            }
        }
        Ok(inputs)
    }

    fn script_objects(
        &self,
        dependency_inputs: &std::collections::BTreeMap<String, [u8; 32]>,
        checked: &ffi_lowering::ForeignChecked,
        partition: &script::AotPartition,
    ) -> Result<Option<ScriptObjects>, String> {
        let libraries = match self.library_objects(partition, checked.world())? {
            Some(libraries) => libraries,
            None if partition.requires_templates => return Ok(None),
            None => vec![LibraryObject {
                bytes: checked
                    .with_lowering(None, |world| {
                        vesper::native::export::object(world, &partition.libraries, None, true)
                    })
                    .map_err(|error| error.to_string())?,
                offset: 0,
                templates: None,
            }],
        };
        let caller = self.caller_object(dependency_inputs, partition, &libraries)?;
        Ok(Some(ScriptObjects { caller, libraries }))
    }

    fn library_objects(
        &self,
        partition: &script::AotPartition,
        context: &vesper::check::World,
    ) -> Result<Option<Vec<LibraryObject>>, String> {
        let Some(modules) = &partition.leaf_modules else {
            return Ok(None);
        };
        self.library_objects_for_units(
            &partition.interfaces,
            &partition.libraries,
            modules,
            context,
        )
    }

    fn library_objects_for_units(
        &self,
        interfaces: &std::collections::BTreeMap<String, Vec<u8>>,
        libraries: &vesper::native::export::LibraryInterface,
        modules: &std::collections::BTreeMap<String, script::NativePackageUnit>,
        context: &vesper::check::World,
    ) -> Result<Option<Vec<LibraryObject>>, String> {
        use vesper::native::export;
        // The module input fixes the leaf's NaN policy. Bind the host ISA flags
        // as well, including any additional requirements of the linked program.
        let isa = vesper::native::object_isa_optimized(context, None, true)?;
        let modules: Vec<_> = modules.iter().collect();
        vesper::native::compile_packages(&modules, |&(name, unit)| {
            let module = &unit.module;
            let mut module_bytes = Vec::new();
            ciborium::into_writer(module, &mut module_bytes).map_err(|e| e.to_string())?;
            let header = &interfaces[name];
            let header_id = self
                .cas
                .put_blob(Domain::Interface, header)
                .map_err(|e| e.to_string())?
                .id;
            let mut inputs =
                DerivationInputs::new(Domain::Artifact, LIBRARY_DERIVATION, &self.compiler)
                    .with_target(self.host)
                    .with_input("module", self.input(&module_bytes)?)
                    .with_input("interface", header_id);
            for flag in isa.flags().iter().chain(isa.isa_flags()) {
                inputs = inputs.with_option(flag.name, flag.value_string());
            }
            for dependency in &unit.dependencies {
                let header = self
                    .cas
                    .put_blob(Domain::Interface, &interfaces[dependency])
                    .map_err(|e| e.to_string())?;
                inputs = inputs.with_input(dependency, header.id);
            }
            let cached = self.artifact(&inputs, LIBRARY_SUFFIX, |_| {
                let checked = unit.check();
                if !checked.diagnostics.is_empty() {
                    return Err("cannot check the native leaf independently".into());
                }
                let public = module.public_items.iter().cloned().collect();
                let library =
                    export::plan_package_native(&checked.world, &public, &libraries.library)
                        .map_err(|_| "unsupported independent native ABI")?;
                let mut expected = libraries.clone();
                expected.functions.retain(|f| public.contains(&f.name));
                if expected != library {
                    return Err("independent native ABI differs from the linked program".into());
                }
                let templates = unit.templates(&checked.world)?.encode()?;
                let object = export::object_with_imports(
                    &checked.world,
                    &library,
                    None,
                    true,
                    &unit.imports,
                )?;
                Ok(BuiltArtifact::Bytes(library_bundle(
                    header, &templates, &object,
                )))
            });
            // Unsupported independent compilation still has the checked whole-program path.
            let Ok((_, bundle)) = cached else {
                return Ok(None);
            };
            let sections = library_sections(&bundle)
                .filter(|sections| sections.header == header)
                .ok_or("invalid cached native library header")?;
            let offset = sections.object_offset;
            let templates = sections.templates;
            Ok(Some(LibraryObject {
                bytes: bundle,
                offset,
                templates,
            }))
        })
    }

    fn input(&self, bytes: &[u8]) -> Result<ObjectId, String> {
        self.cas
            .put_blob(Domain::Source, bytes)
            .map(|input| input.id)
            .map_err(|error| error.to_string())
    }

    fn artifact(
        &self,
        inputs: &DerivationInputs,
        suffix: &str,
        build: impl FnOnce(&Path) -> Result<BuiltArtifact, String>,
    ) -> Result<(ObjectId, Vec<u8>), String> {
        let key = inputs.key().map_err(|error| error.to_string())?;
        let lock_path = self.root.join(format!("lock-{}", key.0.to_hex()));
        let filesystem = |error: io::Error| format!("{}: {error}", lock_path.display());
        let lock = fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .open(&lock_path)
            .map_err(filesystem)?;
        lock.lock().map_err(filesystem)?;
        let cached = self.cas.lookup_derivation(inputs).and_then(|record| {
            record
                .map(|id| self.cas.read_blob(&id).map(|bytes| (id, bytes)))
                .transpose()
        });
        match cached {
            Ok(Some(artifact)) => Ok(artifact),
            Ok(None)
            | Err(
                CasError::NotFound(_)
                | CasError::Corrupt { .. }
                | CasError::CorruptDerivationRecord { .. },
            ) => {
                let scratch = Scratch::new(&self.root)?;
                let path = scratch.0.join(format!("script{suffix}"));
                let (output, bytes) = match build(&path)? {
                    BuiltArtifact::Bytes(bytes) => {
                        let object = self
                            .cas
                            .put_blob(Domain::Artifact, &bytes)
                            .map_err(|error| error.to_string())?;
                        (object.id, bytes)
                    }
                    BuiltArtifact::File => {
                        let object = self
                            .cas
                            .put_file(Domain::Artifact, &path)
                            .map_err(|error| error.to_string())?;
                        let bytes = self
                            .cas
                            .read_blob(&object.id)
                            .map_err(|error| error.to_string())?;
                        (object.id, bytes)
                    }
                };
                self.cas
                    .publish_derivation(inputs, output)
                    .map_err(|error| error.to_string())?;
                Ok((output, bytes))
            }
            Err(error) => Err(error.to_string()),
        }
    }
}

fn fingerprint(input: &impl serde::Serialize) -> Option<blake3::Hash> {
    let mut hasher = blake3::Hasher::new();
    let mut writer = io::BufWriter::new(&mut hasher);
    ciborium::into_writer(input, &mut writer).ok()?;
    writer.into_inner().ok()?;
    Some(hasher.finalize())
}

/// A successful ordinary package check, keyed by the compiler and its exact
/// assembled AST (including visibility, import resolution and source spans).
pub(crate) struct PackageCheck {
    cache: ArtifactCache,
    inputs: DerivationInputs,
    digest: blake3::Hash,
}

impl PackageCheck {
    pub(crate) fn open(
        module: &vesper::ast::Module,
        target: Option<&str>,
        features: Option<&str>,
    ) -> Option<Self> {
        const CACHE_DIR: &str = "checks";
        const BUILDER: &str = "vesper.package.check.v1";
        // A swap may record differential results or use a different checker.
        if vesper::swap_input::enabled() || env::var_os("VESPER_HYBRID_SCOPES").is_some() {
            return None;
        }
        let root = vesper::native::code_cache_root()?.join(CACHE_DIR);
        let cache = ArtifactCache::open(root).ok()?;
        let digest = fingerprint(module)?;
        let inputs = DerivationInputs::new(Domain::Artifact, BUILDER, &cache.compiler)
            .with_target(target.unwrap_or(cache.host))
            .with_option("features", features.unwrap_or_default())
            .with_input("module", blob_id(Domain::Source, digest.as_bytes()));
        Some(Self {
            cache,
            inputs,
            digest,
        })
    }

    pub(crate) fn hit(&self) -> bool {
        self.cache
            .cas
            .lookup_derivation(&self.inputs)
            .ok()
            .flatten()
            .and_then(|id| self.cache.cas.read_blob(&id).ok())
            .is_some_and(|bytes| bytes == self.digest.as_bytes())
    }

    pub(crate) fn record(self) {
        let digest = self.digest.as_bytes();
        if self.cache.input(digest).is_ok()
            && let Ok(output) = self.cache.cas.put_blob(Domain::Artifact, digest)
        {
            let _ = self.cache.cas.publish_derivation(&self.inputs, output.id);
        }
    }
}

/// Objects staged for a single native link. Dropping the owner removes the directory.
pub(crate) struct PackageLinkObjects {
    _scratch: Scratch,
    pub paths: Vec<PathBuf>,
}

const PACKAGE_CACHE_DIR: &str = "packages";
const CALLER_FILE: &str = "caller.o";

/// Exact input to an already checked package link. The CAS tree owns the
/// original caller blob and library bundles, so GC preserves their contents.
pub(crate) struct PackageBuild {
    cache: ArtifactCache,
    inputs: DerivationInputs,
    digest: blake3::Hash,
}

impl PackageBuild {
    pub(crate) fn open(
        module: &vesper::ast::Module,
        pkg: &vesper::packages::Assembled,
        deps: &script::NativeDependencies,
    ) -> Option<Self> {
        // Explicit optimization modes and pass diagnostics require the normal pipeline.
        const OVERRIDES: &[&str] = &[
            "VESPER_CLIF_OPT",
            "VESPER_VECTORIZE",
            "VESPER_OPT_POLICY",
            "VESPER_OPT_POLICY_SCREEN",
            "VESPER_INLINE_LOG",
            "VESPER_HYBRID_SCOPES",
        ];
        if !deps.has_separate_packages()
            || !pkg.objects.is_empty()
            || vesper::swap_input::enabled()
            || OVERRIDES.iter().any(|name| env::var_os(name).is_some())
        {
            return None;
        }
        let root = vesper::native::code_cache_root()?.join(PACKAGE_CACHE_DIR);
        let cache = ArtifactCache::open(root).ok()?;
        Self::with_cache(module, pkg, deps, cache)
    }

    fn with_cache(
        module: &vesper::ast::Module,
        pkg: &vesper::packages::Assembled,
        deps: &script::NativeDependencies,
        cache: ArtifactCache,
    ) -> Option<Self> {
        const BUILDER: &str = "vesper.native.package-link.v1";
        let files: Vec<_> = pkg
            .sources
            .files
            .iter()
            .map(|f| (&f.display, f.base, &f.text))
            .collect();
        let digest = fingerprint(&(module, deps, files))?;
        let isa = vesper::native::object_isa(None).ok()?;
        let mut inputs = DerivationInputs::new(Domain::Artifact, BUILDER, &cache.compiler)
            .with_target(cache.host)
            .with_input("graph", blob_id(Domain::Source, digest.as_bytes()));
        for flag in isa.flags().iter().chain(isa.isa_flags()) {
            inputs = inputs.with_option(flag.name, flag.value_string());
        }
        Some(Self {
            cache,
            inputs,
            digest,
        })
    }

    fn record(&self, caller: &[u8], libraries: &[LibraryObject]) -> Option<()> {
        const HEX_WIDTH: usize = usize::BITS as usize / 4;
        let mut tree = Tree::new(Domain::Artifact);
        tree.insert_file(
            CALLER_FILE,
            blob_id(Domain::Artifact, caller),
            caller.len() as u64,
            false,
        )
        .ok()?;
        for (index, library) in libraries.iter().enumerate() {
            let bytes = &library.bytes;
            tree.insert_file(
                &format!("lib-{index:0HEX_WIDTH$x}{LIBRARY_SUFFIX}"),
                blob_id(Domain::Artifact, bytes),
                bytes.len() as u64,
                false,
            )
            .ok()?;
        }
        let id = self.cache.cas.put_tree(&tree).ok()?.id;
        self.cache.input(self.digest.as_bytes()).ok()?;
        self.cache.cas.publish_derivation(&self.inputs, id).ok()?;
        Some(())
    }

    pub(crate) fn load(&self) -> Option<PackageLinkObjects> {
        let cas = &self.cache.cas;
        let id = cas.lookup_derivation(&self.inputs).ok()??;
        let tree = cas.read_tree(&id).ok()?;
        tree.get(CALLER_FILE)?;
        let scratch = Scratch::new(&self.cache.root).ok()?;
        let mut paths = Vec::with_capacity(tree.len());
        for (index, (name, entry)) in tree.entries().enumerate() {
            let bytes = cas.read_blob(&tree.child_id(entry)).ok()?;
            let object = if name == CALLER_FILE {
                bytes.as_slice()
            } else {
                &bytes[library_sections(&bytes)?.object_offset..]
            };
            let path = scratch.0.join(format!("input-{index}.o"));
            fs::write(&path, object).ok()?;
            paths.push(path);
        }
        Some(PackageLinkObjects {
            _scratch: scratch,
            paths,
        })
    }

    pub(crate) fn load_rechecked(
        &self,
        module: &vesper::ast::Module,
        pkg: &vesper::packages::Assembled,
        deps: &script::NativeDependencies,
    ) -> Option<PackageLinkObjects> {
        let plan = deps.recheck_plan(module, &pkg.sources)?;
        // Avoid checking libraries on a cold build. The ordinary caller path
        // stores this input when it has checked the caller declarations.
        let input = blob_id(Domain::Source, &plan.caller_input);
        if !self.cache.cas.contains(&input).ok()? {
            return None;
        }
        let libraries = self
            .cache
            .library_objects_for_units(
                &plan.interfaces,
                &plan.libraries,
                &plan.leaf_modules,
                &plan.context,
            )
            .ok()??;
        let inputs = self
            .cache
            .caller_inputs(
                &plan.context,
                &plan.caller_input,
                &plan.interfaces,
                &Default::default(),
                &libraries,
            )
            .ok()?;
        // A caller object is a positive receipt from the ordinary full-world
        // path. There is no early cold start, even when all signatures fit.
        let id = self.cache.cas.lookup_derivation(&inputs).ok()??;
        let caller = self.cache.cas.read_blob(&id).ok()?;
        self.record(&caller, &libraries);
        package_link_inputs(&self.cache, &caller, &libraries)
    }
}

pub(crate) fn package_link_objects(
    partition: &script::AotPartition,
    world: &vesper::check::World,
    build: Option<&PackageBuild>,
) -> Option<PackageLinkObjects> {
    let fallback;
    let cache = if let Some(build) = build {
        &build.cache
    } else {
        let root = vesper::native::code_cache_root()?.join(PACKAGE_CACHE_DIR);
        fallback = ArtifactCache::open(root).ok()?;
        &fallback
    };
    let libraries = cache.library_objects(partition, world).ok()??;
    let caller = cache
        .caller_object(&Default::default(), partition, &libraries)
        .ok()?;
    if let Some(build) = build {
        build.record(&caller, &libraries);
    }
    package_link_inputs(cache, &caller, &libraries)
}

fn package_link_inputs(
    cache: &ArtifactCache,
    caller: &[u8],
    libraries: &[LibraryObject],
) -> Option<PackageLinkObjects> {
    let scratch = Scratch::new(&cache.root).ok()?;
    let mut paths = Vec::with_capacity(1 + libraries.len());
    for (index, bytes) in std::iter::once(caller)
        .chain(libraries.iter().map(LibraryObject::payload))
        .enumerate()
    {
        let path = scratch.0.join(format!("input-{index}.o"));
        fs::write(&path, bytes).ok()?;
        paths.push(path);
    }
    Some(PackageLinkObjects {
        _scratch: scratch,
        paths,
    })
}

fn cache_artifact(
    cache: &ArtifactCache,
    script: &Script,
    source: &str,
    tier: Tier,
    objects: &[PathBuf],
    build: impl FnOnce(&Path) -> Result<BuiltArtifact, String>,
) -> Result<PathBuf, String> {
    let root = &cache.root;
    let filesystem = |error: io::Error| format!("{}: {error}", root.display());
    let cas = &cache.cas;
    let normalized = normalized_source(source);
    let source_id = cas
        .put_blob(Domain::Source, normalized.as_bytes())
        .map_err(|e| e.to_string())?
        .id;
    let name = match tier {
        Tier::Aot => "aot",
        Tier::Sandbox => "sandbox",
        Tier::Jit => unreachable!(),
    };
    let mut inputs = DerivationInputs::new(Domain::Artifact, "vesper.script.v1", &cache.compiler)
        .with_target(cache.host)
        .with_option("tier", name)
        .with_option(
            "capability_ceiling",
            script.ceiling.iter().cloned().collect::<Vec<_>>().join(","),
        )
        .with_input("script", source_id);
    for (name, digest) in &script.dependency_inputs {
        let id = cas
            .put_blob(Domain::Source, digest)
            .map_err(|error| error.to_string())?
            .id;
        inputs = inputs.with_input(name, id);
    }
    for (i, path) in objects.iter().enumerate() {
        let object = cas
            .put_file(Domain::Artifact, path)
            .map_err(|error| error.to_string())?;
        inputs = inputs.with_input(format!("foreign-object-{i}"), object.id);
    }
    let suffix = if tier == Tier::Sandbox {
        let hooks = vesper::codegen_swap::installed();
        let backend = if hooks.wasm.is_some() {
            "vesper"
        } else if hooks.script_wasm_fallback.is_some() {
            "rust-with-vesper-fallback"
        } else {
            "rust"
        };
        inputs = inputs.with_option(WASI_BACKEND_OPTION, backend);
        ".wasm"
    } else {
        env::consts::EXE_SUFFIX
    };
    let (object, bytes) = cache.artifact(&inputs, suffix, build)?;
    let path = root.join(format!("{}{suffix}", object.digest.to_hex()));
    let existing = fs::symlink_metadata(&path)
        .ok()
        .is_some_and(|meta| meta.is_file() && meta.len() == bytes.len() as u64)
        && fs::read(&path).is_ok_and(|actual| blob_id(Domain::Artifact, &actual) == object);
    if !existing {
        let scratch = Scratch::new(root)?;
        let output = scratch.0.join("materialized");
        vesper::atomic_file::atomic_write(&output, &bytes)?;
        if tier == Tier::Aot {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                fs::set_permissions(&output, fs::Permissions::from_mode(0o700))
                    .map_err(filesystem)?;
            }
        }
        if let Err(error) = fs::rename(output, &path) {
            // Windows can deny replacement while another invocation runs it.
            if !fs::read(&path).is_ok_and(|actual| blob_id(Domain::Artifact, &actual) == object) {
                return Err(filesystem(error));
            }
        }
    }
    Ok(path)
}

fn normalized_source(source: &str) -> String {
    use vesper_syntax::lexer;
    let (bom, shebang) = lexer::script_prefix(source);
    let start = if shebang == 0 {
        bom
    } else {
        let end = bom + shebang;
        end + lexer::script_line_ending(&source[end..])
    };
    let (tokens, _) = lexer::lex(source);
    let mut output = String::with_capacity(source.len() - start);
    for token in tokens.iter().filter(|token| token.span.end > start) {
        let spelling = &source[token.span.start.max(start)..token.span.end];
        if token.kind.trivia() {
            output.push_str(&spelling.replace("\r\n", "\n"));
        } else {
            output.push_str(spelling);
        }
    }
    output
}

fn compiler_identity() -> io::Result<String> {
    use object::{Object, read::ReadCache};
    let path = env::current_exe()?;
    let stash = ReadCache::new(fs::File::open(&path)?);
    if let Ok(object) = object::File::parse(&stash) {
        if let Ok(Some(id)) = object.build_id() {
            return Ok(format!("elf-{}", blake3::hash(id).to_hex()));
        }
        if let Ok(Some(uuid)) = object.mach_uuid() {
            return Ok(format!("macho-{}", blake3::hash(&uuid).to_hex()));
        }
        if let Ok(Some(record)) = object.pdb_info() {
            return Ok(format!(
                "pe-{}-{}",
                blake3::hash(&record.guid()).to_hex(),
                record.age()
            ));
        }
    }
    let mut digest = blake3::Hasher::new();
    io::copy(&mut fs::File::open(path)?, &mut digest)?;
    Ok(digest.finalize().to_hex().to_string())
}

fn cache_is_private(meta: &fs::Metadata) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        // SAFETY: geteuid has no arguments and only queries the caller.
        meta.uid() == unsafe { libc::geteuid() } && meta.mode() & 0o022 == 0
    }
    #[cfg(not(unix))]
    {
        let _ = meta;
        true
    }
}

struct Scratch(PathBuf);

impl Scratch {
    fn new(root: &Path) -> Result<Self, String> {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(0);
        loop {
            let path = root.join(format!(
                ".stage-{}-{}",
                process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            match fs::create_dir(&path) {
                Ok(()) => return Ok(Self(path)),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(format!("{}: {error}", path.display())),
            }
        }
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
