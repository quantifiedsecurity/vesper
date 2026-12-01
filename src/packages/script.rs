//! Loom package synthesis for one source file. The root module stays in memory.
mod cli;
mod command;
mod recheck;
mod templates;

pub use recheck::NativeRecheck;
pub use templates::NativeTemplates;

use super::*;
use serde::{Deserialize, Serialize};
use std::{ffi::OsString, fmt::Write};
use vesper_loom_calculus::Dependency;
use vesper_syntax::lexer::{self, INNER_DOC_PREFIX, TokenKind};

const MANIFEST_FENCE: &str = "```loom";
const CLOSE_FENCE: &str = "```";
const STD_SCOPE: &str = "@vesper-std/";
pub(crate) const PROCESS_PACKAGE: &str = "@vesper-std/process";
const STD_DIR: &str = "packages/vesper-std";
const STD_OVERRIDE: &str = "VESPER_STD_PATH";
const DEFAULT_VERSION: &str = "^0.1";
const STD_CAPABILITIES: &[(&str, &str)] = &[
    ("cli", "Ffi[StdEnv]"),
    ("env", "Ffi[StdEnv]"),
    ("fs", "Ffi[StdFs]"),
    ("process", "Ffi[StdProcess]"),
    ("script", "Alloc"),
];

/// Scripting syntax and standard scripting imports activate the frontend
/// without a shebang.
pub fn has_syntax(source: &str) -> bool {
    if command::has_tag(source) || cli::has_annotation(source) {
        return true;
    }
    (source.contains(OS_STR_VIEW_TYPE)
        && lexer::lex(source).0.iter().any(|token| {
            token.kind == TokenKind::Upper
                && source.get(token.span.clone()) == Some(OS_STR_VIEW_TYPE)
        }))
        || (source.contains(STD_SCOPE)
            && crate::parser::parse(source)
                .module
                .uses
                .iter()
                .filter_map(|import| import.package.as_deref()?.strip_prefix(STD_SCOPE))
                .any(|library| STD_CAPABILITIES.iter().any(|&(name, _)| name == library)))
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Tier {
    Aot,
    Jit,
    Sandbox,
}

#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ScriptOptions {
    #[serde(skip_serializing_if = "Option::is_none")]
    tier: Option<Tier>,
    #[serde(skip_serializing_if = "Option::is_none")]
    lock: Option<String>,
}

#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Frontmatter {
    #[serde(skip_serializing_if = "Option::is_none")]
    edition: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    capability_ceiling: Option<BTreeSet<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    forbid_unsafe_ffi: Option<bool>,
    #[serde(default)]
    dependencies: BTreeMap<PackageName, Dependency>,
    #[serde(default)]
    script: ScriptOptions,
    #[serde(default)]
    lock: BTreeMap<PackageName, LockEntry>,
    #[serde(skip)]
    explicit: bool,
    #[serde(skip)]
    manifest_range: Option<Span>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct LockEntry {
    source_blake3: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    interface_mif: Option<String>,
}

fn invalid(message: impl std::fmt::Display) -> String {
    format!("{INVALID_PACKAGE}: {message}")
}

impl Frontmatter {
    pub fn read(source: &str) -> Result<Self, String> {
        let end = lexer::script_header_end(source);
        let (bom, shebang) = lexer::script_prefix(source);
        let start = if shebang == 0 {
            bom
        } else {
            source[..end].find('\n').map_or(end, |n| n + 1)
        };
        let mut body = None;
        let mut open = false;
        let mut at = start;
        let mut fence_start = None;
        let mut fence_end = None;
        for raw_line in source[start..end].split_inclusive('\n') {
            let line_start = at;
            at += raw_line.len();
            let line = raw_line.trim_end_matches(['\r', '\n']);
            let doc = line
                .strip_prefix(INNER_DOC_PREFIX)
                .expect("header doc line");
            let doc = doc.strip_prefix(' ').unwrap_or(doc);
            match doc.trim() {
                MANIFEST_FENCE if body.is_some() => return Err(invalid("duplicate loom fence")),
                MANIFEST_FENCE => {
                    open = true;
                    fence_start = Some(line_start);
                    body = Some(String::new());
                }
                CLOSE_FENCE if open => {
                    open = false;
                    fence_end = Some(at);
                }
                _ if open => {
                    let body = body.as_mut().expect("open loom fence");
                    body.push_str(doc);
                    body.push('\n');
                }
                _ => {}
            }
        }
        if open {
            return Err(invalid("unterminated loom fence"));
        }
        let (tokens, _) = lexer::lex(source);
        if let Some(token) = tokens.iter().find(|token| {
            token.kind == lexer::TokenKind::Comment
                && token.span.start >= end
                && source[token.span.clone()].starts_with(INNER_DOC_PREFIX)
        }) {
            let line = source[..token.span.start].lines().count()
                + usize::from(source[..token.span.start].ends_with('\n'));
            return Err(invalid(format!(
                "line {line}: inner doc comment outside script header"
            )));
        }
        let Some(body) = body else {
            return Ok(Self::default());
        };
        let mut config: Self = toml::from_str(&body).map_err(invalid)?;
        config.explicit = true;
        config.manifest_range = fence_start.zip(fence_end).map(|(start, end)| start..end);
        Ok(config)
    }

    pub fn tier(&self) -> Option<Tier> {
        self.script.tier
    }
}

/// The assembled root together with inputs required to validate or cache it.
pub struct Script {
    pub package: Assembled,
    pub ceiling: BTreeSet<String>,
    pub forbid_unsafe_ffi: bool,
    pub dependency_inputs: BTreeMap<String, [u8; 32]>,
    implicit_dependencies: BTreeMap<PackageName, Dependency>,
    native_dependencies: NativeDependencies,
}

/// Export names and independently compilable native leaf packages in a loaded graph.
#[derive(Default, Serialize)]
pub struct NativeDependencies {
    dependency_exports: BTreeMap<String, BTreeSet<String>>,
    separate_leaves: BTreeMap<String, SeparateLeaf>,
}

#[derive(Default, Serialize)]
struct SeparateLeaf {
    functions: BTreeSet<String>,
    generics: BTreeSet<String>,
    public_types: BTreeSet<String>,
    dependencies: BTreeSet<String>,
}

/// An AOT caller and the leaf libraries it links through checked declarations.
pub struct AotPartition {
    pub caller: crate::ffi_lowering::ForeignChecked,
    pub imports: BTreeMap<String, String>,
    pub libraries: crate::native::export::LibraryInterface,
    pub requires_templates: bool,
    /// Binary checked interface headers for the independently compiled leaves.
    pub interfaces: BTreeMap<String, Vec<u8>>,
    pub caller_input: Vec<u8>,
    /// Closed, rebased modules for independent native library compilation.
    pub leaf_modules: Option<BTreeMap<String, NativePackageUnit>>,
}

/// A package implementation and the ABI declarations it uses from other units.
#[derive(Default)]
pub struct NativePackageUnit {
    pub module: Module,
    pub imports: BTreeMap<String, String>,
    pub dependencies: BTreeSet<String>,
    generics: BTreeSet<String>,
}

impl NativePackageUnit {
    pub fn check(&self) -> crate::check::Checked {
        crate::check::with_native_imports(self.imports.keys().cloned().collect(), || {
            crate::check::check(&self.module)
        })
    }

    pub fn templates(&self, world: &crate::check::World) -> Result<NativeTemplates, String> {
        NativeTemplates::capture(
            world,
            &self.module.public_items.iter().cloned().collect(),
            &self.generics,
        )
    }
}

const NATIVE_SCRIPT_LIBRARY: &str = "script_dependencies";
/// Wire discriminator and format version for the CBOR scalar leaf header.
const LEAF_HEADER_PREFIX: &[u8] = b"VESI\x01";

#[derive(Serialize)]
struct LeafHeader<'a> {
    package: &'a str,
    abi: &'a str,
    functions: BTreeMap<&'a str, LeafFunction<'a>>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    generics: BTreeMap<&'a str, LeafGeneric<'a>>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    types: BTreeMap<&'a str, LeafType<'a>>,
}

#[derive(Serialize)]
struct LeafGeneric<'a> {
    generics: &'a [crate::ast::Generic],
    params: Vec<(&'a str, Pass, &'a Type)>,
    result: &'a Type,
}

#[derive(Serialize)]
struct LeafType<'a> {
    mode: crate::ast::Mode,
    variants: &'a [crate::ast::Variant],
    layout: crate::layout::Layout,
}

#[derive(Serialize)]
struct LeafFunction<'a> {
    params: Vec<(&'a str, Pass, &'a Type)>,
    result: &'a Type,
    effects: &'a Effects,
    fip: bool,
    native: &'a crate::native::export::ExportedFunction,
}

fn separate_leaf(package: &Package) -> Option<SeparateLeaf> {
    if package.modules.iter().any(|module| {
        !module.sugar.is_plain() || module.parsed.uses.iter().any(|import| import.public)
    }) {
        return None;
    }
    let mut leaf = SeparateLeaf::default();
    let mut exports = 0;
    for module in &package.modules {
        for item in &module.parsed.items {
            if let Item::Adt(adt) = item {
                if module.parsed.public_items.contains(&adt.name) {
                    if !adt.generics.is_empty()
                        || adt.tile_width.is_some()
                        || !adt
                            .variants
                            .iter()
                            .flat_map(|v| &v.fields)
                            .all(|f| scalar(&f.ty))
                    {
                        return None;
                    }
                    leaf.public_types.insert(mangled(
                        package.name.as_str(),
                        &module.path,
                        &adt.name,
                    ));
                }
                continue;
            }
            let Item::Function(function) = item else {
                return None;
            };
            if function.name.starts_with(CONST_PREFIX) {
                return None;
            }
            if module.parsed.public_items.contains(&function.name) {
                if !separate_signature(function) {
                    if function.generics.is_empty()
                        || function.body.is_none()
                        || !templates::eligible_signature(function)
                    {
                        return None;
                    }
                    leaf.generics.insert(mangled(
                        package.name.as_str(),
                        &module.path,
                        &function.name,
                    ));
                }
                exports += 1;
            }
            leaf.functions
                .insert(mangled(package.name.as_str(), &module.path, &function.name));
        }
    }
    (exports != 0).then_some(leaf)
}

fn scalar(ty: &Type) -> bool {
    matches!(ty, Type::Named(name, args) if args.is_empty()
        && (name == "bool"
            || crate::numeric::is_float_name(name)
            || crate::numeric::is_integer_name(name) && !crate::numeric::is_wide_name(name)))
}

fn separate_signature(f: &Function) -> bool {
    f.body.is_some()
        && f.generics.is_empty()
        && f.effects.instances.is_empty()
        && f.effects.tail.is_none()
        && (scalar(&f.result) || f.result == Type::unit())
        && f.params
            .iter()
            .all(|p| p.pass == Pass::In && p.projections.is_empty() && scalar(&p.ty))
}

#[derive(Default)]
pub struct LoadOptions<'a> {
    pub target: Option<&'a str>,
    pub cli_ceiling: Option<&'a BTreeSet<String>>,
    pub locked: bool,
    pub include_tests: bool,
    pub jit_args: Option<&'a [OsString]>,
}

fn standard_path(library: &str) -> Result<String, String> {
    let path = if let Some(base) = std::env::var_os(STD_OVERRIDE) {
        PathBuf::from(base).join(library)
    } else {
        let exe = std::env::current_exe().map_err(invalid)?;
        let source_checkout = std::env::var_os("CARGO_MANIFEST_DIR").map(PathBuf::from);
        let current_dir = std::env::current_dir().ok();
        exe.ancestors()
            .chain(source_checkout.as_deref())
            .chain(current_dir.as_deref().into_iter().flat_map(Path::ancestors))
            .flat_map(|base| [base.join(STD_DIR), base.join("share/vesper/std")])
            .map(|base| base.join(library))
            .find(|path| path.join("Loom.toml").is_file())
            .ok_or_else(|| {
                invalid(format!(
                    "cannot find {STD_SCOPE}{library}; set {STD_OVERRIDE}"
                ))
            })?
    };
    let canonical = path
        .canonicalize()
        .map_err(|e| invalid(format!("{}: {e}", path.display())))?;
    canonical
        .into_os_string()
        .into_string()
        .map_err(|_| invalid("standard library path is not UTF-8"))
}

fn standard_effects(library: &str, capability: &str) -> BTreeSet<String> {
    let mut set = BTreeSet::from(["Fail".to_owned(), "Alloc".to_owned(), capability.to_owned()]);
    // These packages depend on fs, including their Windows implementations.
    if matches!(library, "cli" | "env" | "process") {
        set.insert("Ffi[StdFs]".to_owned());
    }
    set
}

fn lower(source: &str, include_tests: bool) -> Result<Option<command::Lowered>, Diagnostic> {
    let Some(cli) = cli::lower(source, include_tests)? else {
        return command::lower(source, include_tests);
    };
    let commands = command::lower(&cli.text, include_tests).map_err(|mut diagnostic| {
        diagnostic.span =
            vesper_syntax::sugar_expand::original_span(&cli.mappings, diagnostic.span);
        diagnostic
    })?;
    Ok(Some(match commands {
        Some(commands) => cli.followed_by(commands),
        None => cli,
    }))
}

fn subset(
    required: &BTreeSet<String>,
    allowed: &BTreeSet<String>,
    subject: &str,
) -> Result<(), String> {
    if let Some(effect) = required.difference(allowed).next() {
        return Err(invalid(format!(
            "{subject} requests {effect} outside its capability ceiling"
        )));
    }
    Ok(())
}

pub fn load(
    path: &Path,
    source: &str,
    config: Frontmatter,
    options: LoadOptions<'_>,
) -> Result<Script, String> {
    let LoadOptions {
        target,
        cli_ceiling,
        locked,
        include_tests,
        jit_args,
    } = options;
    let sandbox = target == Some(crate::wasm_backend::TARGET);
    let mut loader = Loader {
        wasi: sandbox,
        os: if sandbox {
            "wasip2"
        } else {
            target_of(vsys_target(target)?.0).os
        },
        ..Loader::default()
    };
    let expanded = lower(source, include_tests);
    let text = expanded
        .as_ref()
        .ok()
        .and_then(Option::as_ref)
        .map_or(source, |lowered| lowered.text.as_str());
    let mut parsed = if include_tests {
        crate::parser::parse_for_tests(text)
    } else {
        crate::parser::parse(text)
    };
    let sugar = if let Err(diagnostic) = &expanded {
        parsed.diagnostics = vec![diagnostic.clone()];
        sugar::ModuleSugar::default()
    } else {
        sugar::ModuleSugar::discover(text, &mut parsed, include_tests)
    };
    let file = loader.add_file(None, path.display().to_string(), text.to_owned());
    let lowered = expanded.ok().flatten();
    loader.diagnostics.extend(
        parsed
            .diagnostics
            .into_iter()
            .map(|diagnostic| PackageDiagnostic {
                file: Some(file),
                diagnostic,
            }),
    );

    let mut dependencies = config.dependencies;
    let default_ceiling: BTreeSet<_> = STD_CAPABILITIES
        .iter()
        .filter(|(name, _)| !sandbox || *name != "process")
        .flat_map(|&(name, cap)| standard_effects(name, cap))
        .collect();
    let mut ceiling = config.capability_ceiling.unwrap_or_else(|| {
        if config.explicit {
            BTreeSet::new()
        } else {
            default_ceiling.clone()
        }
    });
    if let Some(cli) = cli_ceiling {
        if config.explicit {
            subset(&ceiling, cli, "script manifest")?;
        } else {
            ceiling.retain(|capability| cli.contains(capability));
        }
    }
    if sandbox {
        let mut wasi_ceiling = default_ceiling;
        wasi_ceiling.extend(["Stdout", "MonotonicClock"].map(str::to_owned));
        subset(&ceiling, &wasi_ceiling, "sandbox script")?;
    }
    let mut implicit_dependencies = BTreeMap::new();
    for &(library, capability) in STD_CAPABILITIES {
        let name = PackageName::parse(format!("{STD_SCOPE}{library}"))?;
        if (!config.explicit || matches!(library, "cli" | "script") && lowered.is_some())
            && !dependencies.contains_key(&name)
            && parsed
                .module
                .uses
                .iter()
                .any(|use_| use_.package.as_deref() == Some(name.as_str()))
        {
            let dependency = Dependency {
                version: DEFAULT_VERSION.parse().expect("valid standard version"),
                effects: standard_effects(library, capability),
                path: None,
                optional: false,
                features: BTreeSet::new(),
            };
            implicit_dependencies.insert(name.clone(), dependency.clone());
            dependencies.insert(name.clone(), dependency);
        }
        if let Some(dep) = dependencies.get_mut(&name)
            && dep.path.is_none()
        {
            dep.path = Some(standard_path(library)?);
        }
    }
    for (name, dep) in &dependencies {
        subset(&dep.effects, &ceiling, name.as_str())?;
        if dep.optional || !dep.features.is_empty() {
            return Err(invalid(format!(
                "script dependency {} must be unconditional and may not request features",
                name.as_str()
            )));
        }
    }

    // A fixed synthetic name keeps dependency qualification independent of the file path.
    let mut manifest = vesper_loom_calculus::parse_manifest(
        "[package]\nname = '@script/root'\nversion = '0.0.0'\nedition = '2026'",
    )
    .expect("valid synthetic manifest");
    if let Some(edition) = config.edition {
        if edition != manifest.package.edition {
            return Err(invalid(format!("unsupported script edition {edition}")));
        }
        manifest.package.edition = edition;
    }
    manifest.package.capability_ceiling = ceiling.clone();
    manifest.package.forbid_unsafe_ffi = config.forbid_unsafe_ffi.unwrap_or(true);
    manifest.dependencies = dependencies;
    if let Some(error) = vesper_loom_calculus::validate_manifest(&manifest).first() {
        return Err(invalid(format!("{}: {}", error.subject, error.message)));
    }
    let root = loader.packages.len();
    let directory = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    loader.packages.push(Package {
        name: manifest.package.name.clone(),
        manifest: manifest.clone(),
        display: path.to_owned(),
        deps: BTreeMap::new(),
        modules: vec![ModuleSource {
            path: vec![],
            file,
            parsed: parsed.module,
            constants: parsed.constants,
            disk_path: path.to_owned(),
            sugar,
        }],
        foreign_types: BTreeMap::new(),
    });
    loader.dependencies(
        root,
        &manifest,
        directory,
        directory,
        &path.display().to_string(),
        &mut Vec::new(),
    )?;
    let mut dependency_inputs = BTreeMap::new();
    for (name, dep) in &manifest.dependencies {
        if let Some(index) = loader.packages[root].deps.get(name.as_str()) {
            let found = &loader.packages[*index].manifest.package;
            subset(&found.capability_ceiling, &dep.effects, name.as_str())?;
        }
    }
    for package in loader.packages.iter().skip(root + 1) {
        let name = package.name.as_str();
        subset(&package.manifest.package.capability_ceiling, &ceiling, name)?;
        if manifest.package.forbid_unsafe_ffi && !package.manifest.package.forbid_unsafe_ffi {
            return Err(invalid(format!("dependency {name} permits unsafe FFI")));
        }
        let mut digest = blake3::Hasher::new_derive_key("vesper.script.dependency.v1");
        let mut add = |bytes: &[u8]| {
            digest.update(&(bytes.len() as u64).to_le_bytes());
            digest.update(bytes);
        };
        add(&serde_json::to_vec(&package.manifest).map_err(invalid)?);
        for module in &package.modules {
            add(module.path.join("::").as_bytes());
            add(loader.sources.files[module.file].text.as_bytes());
        }
        for library in loader.vsys.iter().filter(|lib| lib.package == name) {
            add(library.text.as_bytes());
            for (target, _, text) in &library.targets {
                add(target.as_bytes());
                add(text.as_bytes());
            }
        }
        for object in loader
            .objects
            .iter()
            .filter(|object| object.package == name)
        {
            if let Some(file) = object.file_for(target)? {
                add(&fs::read(file).map_err(|e| invalid(format!("{}: {e}", file.display())))?);
            }
        }
        dependency_inputs.insert(name.to_owned(), *digest.finalize().as_bytes());
    }
    if loader.manifest_errors.is_empty() {
        if let Some(args) = jit_args {
            install_jit_arguments(&mut loader, args)?;
        }
        loader.expand_sugars(root, None)?;
    }
    if let Some(lowered) = lowered
        && loader.sources.files[file].text == lowered.text
    {
        let original = loader.add_file(None, path.display().to_string(), source.to_owned());
        loader.sources.expansions.insert(
            file,
            SourceExpansion {
                original,
                spans: lowered.mappings,
            },
        );
    }
    let native_dependencies = NativeDependencies::discover(&loader, root);
    let package = Loading {
        loader,
        root: Some(root),
        root_tests: include_tests,
        deferred: false,
    }
    .assemble();
    let script = Script {
        package,
        ceiling,
        forbid_unsafe_ffi: sandbox || manifest.package.forbid_unsafe_ffi,
        dependency_inputs,
        implicit_dependencies,
        native_dependencies,
    };
    if script.package.ok() {
        script.verify_lock(
            path,
            config.script.lock.as_deref(),
            config.lock,
            locked,
            target,
        )?;
    }
    Ok(script)
}

/// Resolve the same local dependency graph used by `run` and replace only
/// the existing manifest fence (or append a fence to the leading inner docs).
pub fn embed_lock(path: &Path, source: &str) -> Result<Result<String, Assembled>, String> {
    let mut config = Frontmatter::read(source)?;
    config.script.lock = Some("inline".to_owned());
    config.lock.clear();
    let target = (config.tier() == Some(Tier::Sandbox)).then_some(crate::wasm_backend::TARGET);
    let script = load(
        path,
        source,
        config.clone(),
        LoadOptions {
            target,
            ..Default::default()
        },
    )?;
    if !script.package.ok() {
        return Ok(Err(script.package));
    }
    let interfaces = script.interface_inputs(target)?;
    if !config.explicit {
        config.edition = Some("2026".to_owned());
        config.capability_ceiling = Some(script.ceiling);
        config.dependencies = script.implicit_dependencies;
    }
    for (name, digest) in script.dependency_inputs {
        config.lock.insert(
            PackageName::parse(name.as_str())?,
            LockEntry {
                source_blake3: blake3::Hash::from(digest).to_hex().to_string(),
                interface_mif: interfaces.get(&name).cloned(),
            },
        );
    }
    let range = config.manifest_range.clone().unwrap_or_else(|| {
        let end = lexer::script_header_end(source);
        end..end
    });
    let line_ending = if source
        .split_once('\n')
        .is_some_and(|(first, _)| first.ends_with('\r'))
    {
        "\r\n"
    } else {
        "\n"
    };
    let mut header = String::new();
    let (bom, _) = lexer::script_prefix(source);
    if range.start > bom && !source[..range.start].ends_with('\n') {
        header.push_str(line_ending);
    }
    header.push_str(INNER_DOC_PREFIX);
    header.push(' ');
    header.push_str(MANIFEST_FENCE);
    header.push_str(line_ending);
    for line in toml::to_string_pretty(&config).map_err(invalid)?.lines() {
        header.push_str(INNER_DOC_PREFIX);
        if !line.is_empty() {
            header.push(' ');
            header.push_str(line);
        }
        header.push_str(line_ending);
    }
    header.push_str(INNER_DOC_PREFIX);
    header.push(' ');
    header.push_str(CLOSE_FENCE);
    header.push_str(line_ending);
    let mut output = source.to_owned();
    output.replace_range(range, &header);
    Ok(Ok(output))
}

/// Give the standard library a script-local argv in an in-process JIT. The
/// generated declarations contain only sized byte literals, even for an OS
/// argument that cannot be decoded as Unicode.
fn install_jit_arguments(loader: &mut Loader<'_>, args: &[OsString]) -> Result<(), String> {
    let Some(module) = loader
        .packages
        .iter_mut()
        .find(|pkg| pkg.name.as_str() == "@vesper-std/env")
        .and_then(|pkg| pkg.modules.iter_mut().find(|m| m.path.is_empty()))
    else {
        return Ok(());
    };
    let mut count = None;
    let mut bytes = None;
    for item in &module.parsed.items {
        if let Item::Function(function) = item {
            match function.name.as_str() {
                "arg_count" => count = function.body.as_ref().map(|body| body.span.clone()),
                "arg_bytes" => bytes = function.body.as_ref().map(|body| body.span.clone()),
                _ => {}
            }
        }
    }
    let mut data = String::from("{ match i {\n");
    for (index, arg) in args.iter().enumerate() {
        writeln!(
            data,
            "{index} => {{ let mut value: ChunkSeq[u8] = ChunkSeq::new[u8]();"
        )
        .unwrap();
        for byte in arg.as_os_str().as_encoded_bytes() {
            writeln!(data, "value.push({byte});").unwrap();
        }
        data.push_str("Option::Some(value) },\n");
    }
    data.push_str("_ => Option::None,\n} }");
    let mut changes = [
        (
            count.ok_or_else(|| invalid("standard env has no arg_count body"))?,
            format!("{{ {} }}", args.len()),
        ),
        (
            bytes.ok_or_else(|| invalid("standard env has no arg_bytes body"))?,
            data,
        ),
    ];
    changes.sort_by_key(|(span, _)| std::cmp::Reverse(span.start));
    let file = &mut loader.sources.files[module.file];
    for (span, replacement) in changes {
        file.text.replace_range(span, &replacement);
    }
    let mut parsed = crate::parser::parse(&file.text);
    module.sugar = sugar::ModuleSugar::discover(&file.text, &mut parsed, false);
    loader.diagnostics.extend(
        parsed
            .diagnostics
            .into_iter()
            .map(|diagnostic| PackageDiagnostic {
                file: Some(module.file),
                diagnostic,
            }),
    );
    module.parsed = parsed.module;
    let mut base = 0;
    for file in &mut loader.sources.files {
        file.base = base;
        base += file.text.len() + 1;
    }
    Ok(())
}

impl Loading<'_> {
    pub fn native_dependencies(&self) -> NativeDependencies {
        self.root
            .map(|root| NativeDependencies::discover(&self.loader, root))
            .unwrap_or_default()
    }
}

impl NativeDependencies {
    fn discover(loader: &Loader<'_>, root: usize) -> Self {
        let dependency_exports = loader
            .packages
            .iter()
            .skip(root + 1)
            .map(|package| {
                let name = package.name.as_str();
                let exports = package
                    .modules
                    .iter()
                    .flat_map(|module| {
                        module
                            .parsed
                            .public_items
                            .iter()
                            .map(|item| mangled(name, &module.path, item))
                    })
                    .collect();
                (name.to_owned(), exports)
            })
            .collect();
        let mut separate_leaves: BTreeMap<_, _> = loader
            .packages
            .iter()
            .skip(root + 1)
            .filter_map(|package| {
                let name = package.name.as_str();
                if loader.vsys.iter().any(|v| v.package == name)
                    || loader.objects.iter().any(|o| o.package == name)
                {
                    return None;
                }
                let mut leaf = separate_leaf(package)?;
                leaf.dependencies = package
                    .deps
                    .values()
                    .map(|&dep| loader.packages[dep].name.as_str().to_owned())
                    .collect();
                Some((name.to_owned(), leaf))
            })
            .collect();
        // A package can use declarations from independently compiled dependencies.
        // Leave dependants of opaque or foreign packages in the caller world.
        loop {
            let count = separate_leaves.len();
            let eligible: BTreeSet<_> = separate_leaves.keys().cloned().collect();
            for package in &loader.packages {
                if package
                    .deps
                    .values()
                    .any(|dep| !eligible.contains(loader.packages[*dep].name.as_str()))
                {
                    separate_leaves.remove(package.name.as_str());
                }
            }
            if separate_leaves.len() == count {
                break;
            }
        }
        Self {
            dependency_exports,
            separate_leaves,
        }
    }

    pub fn has_separate_packages(&self) -> bool {
        !self.separate_leaves.is_empty()
    }

    /// Recheck the caller with leaf implementations hidden. This keeps body
    /// inference, cross-library inlining and optimizations out of its object.
    pub fn aot_partition(
        &self,
        module: &Module,
        sources: &SourceMap,
        world: &crate::check::World,
        imports: &crate::ffi_lowering::Imports,
    ) -> Option<AotPartition> {
        if self.separate_leaves.is_empty()
            || !crate::native_verifiers::capability_verifiers(world).is_empty()
        {
            return None;
        }
        let private_and_public: BTreeSet<&String> = self
            .separate_leaves
            .values()
            .flat_map(|leaf| &leaf.functions)
            .collect();
        let declarations_to_check: BTreeSet<String> = self
            .separate_leaves
            .keys()
            .flat_map(|name| {
                self.dependency_exports[name]
                    .difference(&self.separate_leaves[name].public_types)
                    .cloned()
            })
            .collect();
        let generics: BTreeSet<_> = self
            .separate_leaves
            .values()
            .flat_map(|leaf| leaf.generics.iter().cloned())
            .collect();
        let public: BTreeSet<_> = declarations_to_check
            .difference(&generics)
            .cloned()
            .collect();
        let libraries =
            crate::native::export::plan_package_native(world, &public, NATIVE_SCRIPT_LIBRARY)
                .ok()?;
        if libraries.is_v2() || libraries.functions.len() != public.len() {
            return None;
        }
        let symbols = libraries
            .functions
            .iter()
            .map(|f| (f.name.clone(), f.symbol.clone()))
            .collect();
        let mut caller_module = module.clone();
        let mut declarations = BTreeMap::new();
        let mut leaf_items = Vec::new();
        let public_types: BTreeSet<_> = self
            .separate_leaves
            .values()
            .flat_map(|leaf| &leaf.public_types)
            .collect();
        for mut item in std::mem::take(&mut caller_module.items) {
            if let Item::Adt(adt) = &item
                && sources
                    .file_at(adt.span.start)
                    .and_then(|file| sources.files[file].id.as_ref())
                    .is_some_and(|id| self.separate_leaves.contains_key(&id.package))
            {
                if public_types.contains(&adt.name) {
                    caller_module.items.push(item.clone());
                }
                leaf_items.push(item);
            } else if let Item::Function(f) = &mut item
                && private_and_public.contains(&f.name)
            {
                if declarations_to_check.contains(&f.name) {
                    let body = f.body.take();
                    declarations.insert(f.name.clone(), Item::Function(f.clone()));
                    f.body = body;
                }
                leaf_items.push(item);
            } else {
                caller_module.items.push(item);
            }
        }
        if declarations.len() != declarations_to_check.len() {
            return None;
        }
        caller_module.items.extend(declarations.into_values());
        let caller = crate::check::with_native_imports(declarations_to_check, || {
            crate::ffi_lowering::check_module(&caller_module, imports)
        })
        .ok()?;
        let caller_input = caller_fingerprint_input(&mut caller_module)?;
        let interfaces = self.leaf_headers(world, &libraries)?;
        let graph = crate::anvil_hash::FunctionGraph::from_checked_module(module, world);
        let leaf_modules = self.leaf_modules(
            sources,
            leaf_items,
            &graph.callees,
            &symbols,
            &caller.world().functions,
        );
        Some(AotPartition {
            caller,
            imports: symbols,
            libraries,
            requires_templates: !generics.is_empty(),
            interfaces,
            caller_input,
            leaf_modules,
        })
    }

    fn leaf_modules(
        &self,
        sources: &SourceMap,
        items: Vec<Item>,
        callees: &BTreeMap<String, BTreeSet<String>>,
        symbols: &BTreeMap<String, String>,
        declarations: &BTreeMap<String, Function>,
    ) -> Option<BTreeMap<String, NativePackageUnit>> {
        let mut bases = BTreeMap::new();
        for file in &sources.files {
            if let Some(id) = &file.id
                && self.separate_leaves.contains_key(&id.package)
            {
                bases.entry(&id.package).or_insert(file.base);
            }
        }
        let mut modules = BTreeMap::<String, NativePackageUnit>::new();
        for mut item in items {
            let start = match &item {
                Item::Adt(adt) => adt.span.start,
                Item::Function(f) => f.span.start,
                _ => return None,
            };
            let file = &sources.files[sources.file_at(start)?];
            let id = file.id.as_ref()?;
            if let Item::Function(f) = &item
                && !self
                    .separate_leaves
                    .get(&id.package)?
                    .functions
                    .contains(&f.name)
            {
                return None;
            }
            let base = *bases.get(&id.package)?;
            let mut valid = true;
            item.visit_spans(&mut |span| {
                if file.local_span(span).is_some() {
                    *span = span.start - base..span.end - base;
                } else {
                    valid = false;
                }
            });
            if !valid {
                return None;
            }
            let unit = modules.entry(id.package.clone()).or_default();
            let module = &mut unit.module;
            if let Item::Function(f) = &item
                && self.dependency_exports[&id.package].contains(&f.name)
            {
                if self.separate_leaves[&id.package].generics.contains(&f.name) {
                    unit.generics.insert(f.name.clone());
                } else {
                    module.public_items.push(f.name.clone());
                }
            }
            module.items.push(item);
        }
        let owners: BTreeMap<_, _> = self
            .separate_leaves
            .keys()
            .flat_map(|package| {
                self.dependency_exports[package]
                    .iter()
                    .map(move |name| (name, package))
            })
            .collect();
        let public_types: BTreeMap<_, _> = modules
            .iter()
            .map(|(package, unit)| {
                let types: Vec<_> = unit
                    .module
                    .items
                    .iter()
                    .filter_map(|item| {
                        if let Item::Adt(adt) = item
                            && self.separate_leaves[package]
                                .public_types
                                .contains(&adt.name)
                        {
                            let mut declaration = item.clone();
                            declaration.visit_spans(&mut |span| *span = 0..0);
                            Some(declaration)
                        } else {
                            None
                        }
                    })
                    .collect();
                (package.clone(), types)
            })
            .collect();
        for (package, unit) in &mut modules {
            let leaf = &self.separate_leaves[package];
            let local = &leaf.functions;
            let mut imports = BTreeSet::new();
            for name in local {
                imports.extend(callees.get(name)?.difference(local));
            }
            for name in imports {
                let symbol = symbols.get(name)?;
                let mut declaration = declarations.get(name)?.clone();
                // Imported declarations have no source range in this module.
                declaration.visit_spans(&mut |span| *span = 0..0);
                unit.module
                    .items
                    .push(Item::Function(Box::new(declaration)));
                unit.imports.insert(name.clone(), symbol.clone());
                unit.dependencies.insert((*owners.get(name)?).clone());
            }
            for dependency in &leaf.dependencies {
                let types = public_types.get(dependency)?;
                if !types.is_empty() {
                    unit.module.items.extend(types.iter().cloned());
                    unit.dependencies.insert(dependency.clone());
                }
            }
        }
        Some(modules)
    }

    /// Encode checked source contracts and their native call layouts. The
    /// separate-signature gate excludes generic and representation-dependent types.
    fn leaf_headers(
        &self,
        world: &crate::check::World,
        library: &crate::native::export::LibraryInterface,
    ) -> Option<BTreeMap<String, Vec<u8>>> {
        let symbols: BTreeMap<_, _> = library.functions.iter().map(|f| (&f.name, f)).collect();
        let mut headers = BTreeMap::new();
        for (package, leaf) in &self.separate_leaves {
            let mut functions = BTreeMap::new();
            let mut generics = BTreeMap::new();
            for name in self
                .dependency_exports
                .get(package)?
                .difference(&leaf.public_types)
            {
                let f = world.functions.get(name)?;
                if leaf.generics.contains(name) {
                    generics.insert(
                        name.as_str(),
                        LeafGeneric {
                            generics: &f.generics,
                            params: f
                                .params
                                .iter()
                                .map(|p| (p.name.as_str(), p.pass, &p.ty))
                                .collect(),
                            result: &f.result,
                        },
                    );
                    continue;
                }
                let native = *symbols.get(name)?;
                functions.insert(
                    name.as_str(),
                    LeafFunction {
                        params: f
                            .params
                            .iter()
                            .map(|p| (p.name.as_str(), p.pass, &p.ty))
                            .collect(),
                        result: world.function_results.get(name).unwrap_or(&f.result),
                        effects: &f.effects,
                        fip: f.fip,
                        native,
                    },
                );
            }
            let mut types = BTreeMap::new();
            for name in &leaf.public_types {
                let adt = world.adts.get(name)?;
                let ty = Type::Named(name.clone(), Vec::new());
                types.insert(
                    name.as_str(),
                    LeafType {
                        mode: world.mode(&ty, &BTreeMap::new()),
                        variants: &adt.variants,
                        layout: crate::layout::Layout::of(world, &ty).ok()?,
                    },
                );
            }
            let header = LeafHeader {
                package,
                abi: &library.abi,
                functions,
                generics,
                types,
            };
            let mut bytes = LEAF_HEADER_PREFIX.to_vec();
            ciborium::into_writer(&header, &mut bytes).ok()?;
            headers.insert(package.clone(), bytes);
        }
        Some(headers)
    }
}

impl Script {
    pub fn aot_partition(
        &self,
        checked: &crate::ffi_lowering::ForeignChecked,
        imports: &crate::ffi_lowering::Imports,
    ) -> Option<AotPartition> {
        self.native_dependencies.aot_partition(
            &self.package.module,
            &self.package.sources,
            checked.world(),
            imports,
        )
    }

    fn interface_inputs(&self, target: Option<&str>) -> Result<BTreeMap<String, String>, String> {
        if self.native_dependencies.dependency_exports.is_empty() {
            return Ok(BTreeMap::new());
        }
        let imports = self
            .package
            .imports(target.filter(|target| *target != crate::wasm_backend::TARGET))?;
        let checked = crate::ffi_lowering::check_module(&self.package.module, &imports)
            .map_err(|error| invalid(format!("cannot fingerprint an unchecked script: {error}")))?;
        self.world_interface_inputs(checked.world())
    }

    fn world_interface_inputs(
        &self,
        world: &crate::check::World,
    ) -> Result<BTreeMap<String, String>, String> {
        let interface = crate::interface::export(world, &self.package.package)?;
        let prefix = format!("{}::", self.package.package);
        self.native_dependencies
            .dependency_exports
            .iter()
            .map(|(name, exports)| {
                let declarations: BTreeMap<_, _> = interface
                    .exports
                    .iter()
                    .filter(|(key, _)| {
                        key.strip_prefix(&prefix)
                            .and_then(|key| key.split_once("::"))
                            .is_some_and(|(_, item)| {
                                exports.contains(item)
                                    || item
                                        .split_once("::")
                                        .is_some_and(|(owner, _)| exports.contains(owner))
                            })
                    })
                    .collect();
                let projection = (
                    interface.schema_version,
                    interface.semantics_version,
                    name,
                    declarations,
                );
                let bytes = serde_json::to_vec(&projection).map_err(invalid)?;
                let digest = blake3::derive_key("vesper.script.interface.v1", &bytes);
                Ok((
                    name.clone(),
                    format!("mif:blake3:{}", blake3::Hash::from(digest).to_hex()),
                ))
            })
            .collect()
    }

    fn verify_lock(
        &self,
        path: &Path,
        lock: Option<&str>,
        mut entries: BTreeMap<PackageName, LockEntry>,
        locked: bool,
        target: Option<&str>,
    ) -> Result<(), String> {
        let inputs = &self.dependency_inputs;
        let mut companion = path.as_os_str().to_owned();
        companion.push(".lock");
        let companion = PathBuf::from(companion);
        let use_companion = match lock {
            Some("inline") => false,
            Some(name) if companion.file_name().and_then(|p| p.to_str()) == Some(name) => true,
            Some(_) => {
                return Err(invalid(
                    "script.lock must be 'inline' or the companion .ves.lock filename",
                ));
            }
            None => entries.is_empty() && companion.is_file(),
        };
        if use_companion {
            if !entries.is_empty() {
                return Err(invalid("both inline and companion locks were supplied"));
            }
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Companion {
                lock: BTreeMap<PackageName, LockEntry>,
            }
            let text = fs::read_to_string(&companion)
                .map_err(|e| invalid(format!("{}: {e}", companion.display())))?;
            entries = toml::from_str::<Companion>(&text).map_err(invalid)?.lock;
        }
        if !locked && entries.is_empty() {
            return Ok(());
        }
        if entries.len() != inputs.len() {
            return Err(invalid(
                "script lock does not cover the exact dependency closure",
            ));
        }
        let interfaces = if entries.values().any(|entry| entry.interface_mif.is_some()) {
            self.interface_inputs(target)?
        } else {
            BTreeMap::new()
        };
        for (name, entry) in entries {
            if !inputs.get(name.as_str()).is_some_and(|digest| {
                blake3::Hash::from(*digest).to_hex().as_str() == entry.source_blake3
            }) {
                return Err(invalid(format!(
                    "source lock mismatch for {}",
                    name.as_str()
                )));
            }
            if let Some(interface) = entry.interface_mif
                && interfaces.get(name.as_str()) != Some(&interface)
            {
                return Err(invalid(format!(
                    "interface lock mismatch for {}",
                    name.as_str()
                )));
            }
        }
        Ok(())
    }
}

// Object code omits byte positions, but scope boundaries, containment and
// empty ranges can distinguish syntax. Rank the positions after checking so
// inserting bytes in an omitted leaf body does not invalidate the caller.
fn caller_fingerprint_input(module: &mut Module) -> Option<Vec<u8>> {
    let mut positions = Vec::new();
    module.visit_spans(&mut |span| positions.extend([span.start, span.end]));
    positions.sort_unstable();
    positions.dedup();
    module.visit_spans(&mut |span| {
        *span = positions.partition_point(|p| *p < span.start)
            ..positions.partition_point(|p| *p < span.end);
    });
    let mut bytes = Vec::new();
    ciborium::into_writer(module, &mut bytes).ok()?;
    Some(bytes)
}
