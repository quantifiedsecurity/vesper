//! Multi-file packages and `use` imports (port wave P0, lane 1; manuscript
//! ch 2.2 `UseDecl` and ch 11.3 path dependencies).
//!
//! A package is a directory with a `Loom.toml`. Its modules are the files
//! `src/**/*.ves`: `src/lib.ves` (or `src/main.ves`) is the root module and
//! `src/a/b.ves` is module `a::b`. A module sees its own top-level items and
//! the items it imports with `use`:
//!
//! ```text
//! use @demo/geometry::shapes::{Point, area as shape_area};
//! use self::util::clamp;      // another file of this package
//! ```
//!
//! Only `pub` items can be imported; everything else is private to its
//! file. Dependencies are `[dependencies]` entries with a `path`.
//!
//! The loader assembles every module of the root package and its dependency
//! closure into one ordinary [`Module`], so the checker and every backend
//! run unchanged:
//! - Items of the root package's root module keep their names, so a
//!   one-file package checks exactly like `vesper check file.ves`.
//! - Every other item gets the identifier-safe qualified name
//!   `{scope}__{name}__{module}__{item}`, each component escaped so the
//!   encoding is injective (`@demo/geometry` module `shapes` item `area` is
//!   `demo__geometry__shapes__area`; `_` and `-` inside a component become
//!   `_1` and `_2`). A struct's constructor is renamed with it; enum
//!   variants and effect operations keep their names, two modules may not
//!   declare the same one ([`AMBIGUOUS`]), and a module may use a variant
//!   only when it declares or imports the enum.
//! - The flat AST uses offsets in a virtual concatenation for diagnostics
//!   ([`SourceMap`]). Package checker facts use file identities and local
//!   ranges, which stay the same when the graph is assembled in another order.
pub mod script;
mod sugar;

use crate::ast::*;
use crate::parser::{CONST_PREFIX, ConstantDecl};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Component, Path, PathBuf},
};
use vesper_loom_calculus::{Manifest, PackageName};

/// `use` in a single-file module, which has no package to import from.
pub use crate::check::USE_OUTSIDE_PACKAGE;
/// Unknown package, module or item in an import, or an unimported name.
pub const UNKNOWN_IMPORT: &str = "E0111";
/// Import of an item that is not `pub`.
pub const PRIVATE_ITEM: &str = "E0112";
/// One name bound twice in a module, or one variant/operation in two modules.
pub const AMBIGUOUS: &str = "E0113";
/// A dependency cycle between packages.
pub const CYCLE: &str = "E0114";
/// An invalid manifest, dependency or package layout.
pub const INVALID_PACKAGE: &str = "E0115";

/// Walk bounds for one package's `src/` tree.
const MAX_FILES: usize = 4096;
const MAX_DEPTH: usize = 32;
const MAX_PACKAGES: usize = 256;

pub use crate::ast::{PackageFileId, SourceView};

/// One source file of an assembled program.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceFile {
    /// Scripts and manually constructed source maps can lack a package identity.
    pub id: Option<PackageFileId>,
    /// Display path (the CLI input joined with the package-relative path).
    pub display: String,
    pub text: String,
    /// Offset of this file in the virtual concatenation.
    pub base: usize,
}

impl SourceFile {
    /// Convert a checked span only when both ends belong to this text.
    pub fn local_span(&self, span: &Span) -> Option<Span> {
        let start = span.start.checked_sub(self.base)?;
        let end = span.end.checked_sub(self.base)?;
        (start <= end && end <= self.text.len()).then_some(start..end)
    }

    /// Iterate this file's checked expression types in local byte coordinates.
    /// A package file can be queried through a different assembly of the same
    /// source revision, even if its virtual base changed.
    pub fn expression_types<'a>(
        &'a self,
        types: &'a TypeMap,
    ) -> impl Iterator<Item = (Span, &'a Type)> + 'a {
        let local = self.id.iter().flat_map(|id| types.file(id));
        let standalone = self.id.is_none().then_some(()).into_iter().flat_map(|()| {
            let end = self.base + self.text.len();
            types
                .range((self.base, 0)..=(end, usize::MAX))
                .filter_map(|((start, end), ty)| Some((self.local_span(&(start..end))?, ty)))
        });
        local.chain(standalone)
    }
}

/// The files of an assembled program, at disjoint offsets.
#[derive(Debug, Clone, Default)]
pub struct SourceMap {
    pub files: Vec<SourceFile>,
    /// Qualified display name of each renamed item (`@demo/geometry::area`).
    pub qualified: BTreeMap<String, String>,
    /// Optional projections from executable script text to the user's source.
    pub expansions: BTreeMap<usize, SourceExpansion>,
}

#[derive(Debug, Clone)]
pub struct SourceExpansion {
    /// File index of the original script.
    pub original: usize,
    pub spans: Vec<vesper_syntax::sugar_expand::SugarSourceSpan>,
}

impl SourceMap {
    pub fn layout(&self) -> SourceLayout {
        SourceLayout::new(
            self.files
                .iter()
                .filter_map(|file| {
                    Some(SourceFileRange {
                        id: file.id.clone()?,
                        base: file.base,
                        len: file.text.len(),
                    })
                })
                .collect(),
        )
    }

    /// Project a file-local diagnostic for display, leaving backend spans unchanged.
    pub fn for_display(&self, input: &PackageDiagnostic) -> PackageDiagnostic {
        let Some(expansion) = input.file.and_then(|file| self.expansions.get(&file)) else {
            return input.clone();
        };
        let project = |span: &Span| {
            vesper_syntax::sugar_expand::original_span(&expansion.spans, span.clone())
        };
        let mut diagnostic = input.diagnostic.clone();
        diagnostic.span = project(&diagnostic.span);
        for label in &mut diagnostic.related {
            label.span = project(&label.span);
        }
        PackageDiagnostic {
            file: Some(expansion.original),
            diagnostic,
        }
    }

    /// Every source concatenated at its base offset (separated by `\n`).
    pub fn combined(&self) -> String {
        let mut out = String::new();
        for f in &self.files {
            out.push_str(&f.text);
            out.push('\n');
        }
        out
    }
    /// The file containing a global offset.
    pub fn file_at(&self, offset: usize) -> Option<usize> {
        let index = self
            .files
            .partition_point(|file| file.base <= offset)
            .checked_sub(1)?;
        let file = &self.files[index];
        (offset - file.base <= file.text.len()).then_some(index)
    }
    /// Map a checker diagnostic (global spans, internal names) to its file:
    /// local spans, labels outside that file dropped, names demangled.
    pub fn localize(&self, d: &Diagnostic) -> PackageDiagnostic {
        let Some(index) = self.file_at(d.span.start) else {
            return PackageDiagnostic {
                file: None,
                diagnostic: self.demangle(d.clone()),
            };
        };
        let file = &self.files[index];
        let local = |span: &Span| file.local_span(span);
        let mut out = d.clone();
        out.span = local(&d.span).unwrap_or(d.span.start - file.base..d.span.start - file.base);
        out.related = d
            .related
            .iter()
            .filter_map(|l| {
                Some(DiagnosticLabel {
                    span: local(&l.span)?,
                    message: l.message.clone(),
                })
            })
            .collect();
        if matches!(d.code.as_str(), "E0143" | "E0144") {
            // DiagnosticLabel spans are relative to one file. Keep the other
            // end of a cross-module expansion visible in textual diagnostics.
            for label in &d.related {
                if local(&label.span).is_some() {
                    continue;
                }
                let Some(other) = self.file_at(label.span.start).map(|i| &self.files[i]) else {
                    continue;
                };
                let offset = label.span.start - other.base;
                let Some(prefix) = other.text.get(..offset) else {
                    continue;
                };
                let line = 1 + prefix.bytes().filter(|&b| b == b'\n').count();
                let column = 1 + prefix
                    .rsplit('\n')
                    .next()
                    .unwrap_or_default()
                    .chars()
                    .count();
                let help = out.help.get_or_insert_with(String::new);
                if !help.is_empty() {
                    help.push('\n');
                }
                help.push_str(&format!(
                    "{}:{line}:{column}: {}",
                    other.display, label.message
                ));
            }
        }
        PackageDiagnostic {
            file: Some(index),
            diagnostic: self.demangle(out),
        }
    }
    fn demangle(&self, mut d: Diagnostic) -> Diagnostic {
        let fix = |s: &str| {
            let mut s = s.to_owned();
            // Longest first, so no qualified name rewrites inside another.
            let mut names: Vec<_> = self.qualified.iter().collect();
            names.sort_by_key(|(k, _)| std::cmp::Reverse(k.len()));
            for (mangled, shown) in names {
                if s.contains(mangled.as_str()) {
                    s = s.replace(mangled.as_str(), shown);
                }
            }
            s
        };
        d.message = fix(&d.message);
        d.help = d.help.as_deref().map(fix);
        for l in &mut d.related {
            l.message = fix(&l.message);
        }
        d
    }
}

/// A diagnostic in one file (`file` indexes [`SourceMap::files`]), or about
/// a manifest when `file` is `None` and `manifest` names it.
#[derive(Debug, Clone)]
pub struct PackageDiagnostic {
    pub file: Option<usize>,
    pub diagnostic: Diagnostic,
}

/// A loaded package graph assembled into one module.
#[derive(Debug, Clone)]
pub struct Assembled {
    /// The assembled module, ready for `check::check`. Its `uses` are empty.
    pub module: Module,
    pub sources: SourceMap,
    /// Loader diagnostics (syntax errors and import resolution). When
    /// non-empty, `module` must not be checked.
    pub diagnostics: Vec<PackageDiagnostic>,
    /// Manifest-level diagnostics: `(manifest display path, diagnostic)`.
    pub manifest_errors: Vec<(String, Diagnostic)>,
    /// The root package's name.
    pub package: String,
    /// The file of the root package's root module (`src/lib.ves` or
    /// `src/main.ves`), when it has one. Files load in sorted path order,
    /// so this is not file 0 whenever another source sorts first.
    pub root_module: Option<usize>,
    /// Every file of the root package (dependencies excluded).
    pub root_package_files: Vec<usize>,
    /// The `.vsys` libraries every loaded package names in its manifest
    /// (`[package] vsys`, manuscript §16.3), in load order.
    pub vsys: Vec<PackageVsys>,
    /// The C and assembly sources and objects every loaded package names in its
    /// manifest (`[package] objects`, manuscript §16.3), in load order.
    pub objects: Vec<PackageObject>,
}

/// One entry of a package's `[package] objects`: a C source (`.c`), an
/// assembly source (`.s`, `.S`, or `.asm` for Windows) or a prebuilt object
/// (`.o`, `.obj`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackageObject {
    /// The package that carries it.
    pub package: String,
    /// The manifest path, for messages (lexical, relative to the CLI input).
    pub display: String,
    /// The file for every target, or for a per-target path (with `@OS@`,
    /// `@ARCH@` or `@TARGET@`) the file of each target that has one, in
    /// [`VSYS_TARGETS`] order. A target without one links nothing for this
    /// entry.
    pub files: Vec<(Option<&'static str>, PathBuf)>,
}

impl PackageObject {
    /// The file an executable for `target` (the host when `None`) links.
    pub fn file_for(&self, target: Option<&str>) -> Result<Option<&Path>, String> {
        let (triple, _) = vsys_target(target)?;
        Ok(self
            .files
            .iter()
            .find(|(t, _)| t.is_none_or(|t| t == triple))
            .map(|(_, f)| f.as_path()))
    }
}

/// The file kinds `[package] objects` accepts.
pub const OBJECT_EXTENSIONS: [&str; 6] = ["c", "s", "S", "asm", "o", "obj"];

/// One `.vsys` library a package's manifest names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackageVsys {
    /// The package that carries it.
    pub package: String,
    /// The file, for messages (lexical, relative to the CLI input).
    pub display: String,
    /// The `.vsys` text as written: `@TARGET@` and `@ABI@` still stand for
    /// the object target ([`PackageVsys::source_for`]). For a per-target
    /// path, the host's file, or else the first target's.
    pub text: String,
    /// For a manifest path with `@OS@`, `@ARCH@` or `@TARGET@` in it (a
    /// per-target import, manuscript §16.3): the triple, display path and
    /// text of the file each target has, in [`VSYS_TARGETS`] order. Empty
    /// for a plain path, whose one file serves every target.
    pub targets: Vec<(&'static str, String, String)>,
}

impl PackageVsys {
    /// The type names the library declares (its extern types, wire structs
    /// and enums), each paired with the library's name. Only the names
    /// matter, and they do not depend on the target, so the host target
    /// fills the placeholders. A library that does not parse declares no
    /// names here; [`Assembled::imports`] reports its error.
    /// A per-target import declares the names of every target's file.
    pub fn type_names(&self) -> Vec<(String, String)> {
        let texts: Vec<(&str, &str)> = if self.targets.is_empty() {
            let Ok((triple, _)) = vsys_target(None) else {
                return vec![];
            };
            vec![(triple, self.text.as_str())]
        } else {
            self.targets
                .iter()
                .map(|(t, _, text)| (*t, text.as_str()))
                .collect()
        };
        let mut out = vec![];
        for (triple, text) in texts {
            let abi = VSYS_TARGETS
                .iter()
                .find(|t| t.triple == triple)
                .map_or("sysv64", |t| t.abi);
            let source = text.replace("@TARGET@", triple).replace("@ABI@", abi);
            let Ok(d) = vesper_ffi::sys::parse(&source, vesper_ffi::sys::Limits::default()) else {
                continue;
            };
            let library = d.name().to_owned();
            for n in d
                .extern_types()
                .iter()
                .map(|t| t.name().to_owned())
                .chain(d.wire_structs().iter().map(|w| w.name().to_owned()))
                .chain(d.enums().iter().map(|e| e.name().to_owned()))
            {
                let pair = (n, library.clone());
                if !out.contains(&pair) {
                    out.push(pair);
                }
            }
        }
        out
    }
    /// The `.vsys` source for an object of `target` (the host when `None`):
    /// `@TARGET@` and `@ABI@` replaced by its triple and calling convention.
    /// A per-target import uses that target's file, and is an error for a
    /// target it has none for.
    pub fn source_for(&self, target: Option<&str>) -> Result<String, String> {
        let (triple, abi) = vsys_target(target)?;
        let text = if self.targets.is_empty() {
            &self.text
        } else {
            match self.targets.iter().find(|(t, _, _)| *t == triple) {
                Some((_, _, text)) => text,
                None => {
                    return Err(format!(
                        "this per-target import has no file for {triple} (expected {})",
                        expand_vsys_path(&self.display, target_of(triple))
                    ));
                }
            }
        };
        Ok(text.replace("@TARGET@", triple).replace("@ABI@", abi))
    }
    /// The display path of the file `target` uses.
    pub fn display_for(&self, target: Option<&str>) -> String {
        let Ok((triple, _)) = vsys_target(target) else {
            return self.display.clone();
        };
        self.targets
            .iter()
            .find(|(t, _, _)| *t == triple)
            .map_or_else(|| self.display.clone(), |(_, d, _)| d.clone())
    }
}

/// One object target `.vsys` libraries support, with the words a
/// per-target manifest path's `@TARGET@`, `@OS@` and `@ARCH@` stand for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VsysTarget {
    pub triple: &'static str,
    pub abi: &'static str,
    pub os: &'static str,
    pub arch: &'static str,
}

/// Every target `.vsys` libraries support, in a fixed order.
pub const VSYS_TARGETS: [VsysTarget; 5] = [
    VsysTarget {
        triple: "x86_64-unknown-linux-gnu",
        abi: "sysv64",
        os: "linux",
        arch: "x86_64",
    },
    VsysTarget {
        triple: "aarch64-unknown-linux-gnu",
        abi: "aapcs64",
        os: "linux",
        arch: "aarch64",
    },
    VsysTarget {
        triple: "aarch64-apple-darwin",
        abi: "darwin64",
        os: "macos",
        arch: "aarch64",
    },
    VsysTarget {
        triple: "x86_64-pc-windows-msvc",
        abi: "win64",
        os: "windows",
        arch: "x86_64",
    },
    VsysTarget {
        triple: "riscv64gc-unknown-linux-gnu",
        abi: "lp64d",
        os: "linux",
        arch: "riscv64",
    },
];

fn target_of(triple: &str) -> VsysTarget {
    *VSYS_TARGETS
        .iter()
        .find(|t| t.triple == triple)
        .expect("a triple vsys_target returned")
}

/// Whether a manifest `.vsys` path is per-target.
fn is_per_target_path(path: &str) -> bool {
    ["@TARGET@", "@OS@", "@ARCH@"]
        .iter()
        .any(|t| path.contains(t))
}

/// A per-target manifest path with its tokens replaced for `target`.
fn expand_vsys_path(path: &str, target: VsysTarget) -> String {
    path.replace("@TARGET@", target.triple)
        .replace("@OS@", target.os)
        .replace("@ARCH@", target.arch)
}

/// The `.vsys` triple and calling convention of an object target (the host
/// when `None`), which `@TARGET@` and `@ABI@` stand for.
pub fn vsys_target(target: Option<&str>) -> Result<(&'static str, &'static str), String> {
    let triple: target_lexicon::Triple = match target {
        Some(t) => t.parse().map_err(|e| format!("invalid target: {e}"))?,
        None => target_lexicon::Triple::host(),
    };
    use target_lexicon::{Architecture as A, OperatingSystem as O};
    let index = match (triple.architecture, triple.operating_system) {
        (A::X86_64, O::Linux) => 0,
        (A::Aarch64(_), O::Linux) => 1,
        (A::Aarch64(_), O::Darwin(_) | O::MacOSX(_)) => 2,
        (A::X86_64, O::Windows) => 3,
        (A::Riscv64(_), O::Linux) => 4,
        _ => return Err(format!(".vsys libraries have no target for {triple}")),
    };
    Ok((VSYS_TARGETS[index].triple, VSYS_TARGETS[index].abi))
}
impl Assembled {
    pub fn ok(&self) -> bool {
        self.diagnostics.is_empty() && self.manifest_errors.is_empty()
    }

    /// The Bridge imports of every package in the graph ([`Self::vsys`]) for
    /// an object of `target` (the host when `None`). A root module can select
    /// a handler for a carried library using the same directive as --lib.
    pub fn imports(&self, target: Option<&str>) -> Result<crate::ffi_lowering::Imports, String> {
        let mut imports = crate::ffi_lowering::Imports::new();
        let mut links = BTreeMap::new();
        if let Some(root) = self.sources.files.get(self.root_module.unwrap_or(0))
            && root.text.contains("vsys")
        {
            let directives = crate::native::export::Directives::parse(&root.text, target)
                .map_err(|e| e.to_string())?;
            if directives
                .vsys
                .iter()
                .any(|lib| lib.handler == crate::ffi_lowering::Handler::IsolatedMpk)
            {
                return Err("isolated(mpk) requires a manifest .vsys library".into());
            }
            for link in directives.links {
                links.insert(link.library, link.handler);
            }
        }
        for v in &self.vsys {
            let source = v
                .source_for(target)
                .map_err(|e| format!("{}: {e}", v.display))?;
            let descriptor = vesper_ffi::sys::parse(&source, vesper_ffi::sys::Limits::default())
                .map_err(|e| format!("{}: {e}", v.display_for(target)))?;
            let handler = links
                .remove(descriptor.name())
                .flatten()
                .unwrap_or(crate::ffi_lowering::Handler::Direct);
            let library = imports
                .add_descriptor(descriptor, handler)
                .map_err(|e| format!("{}: {e}", v.display_for(target)))?;
            // A package's objects provide its own static libraries
            // (manuscript §16.3).
            let link = library.link();
            if link.mode() == vesper_ffi::sys::LinkMode::Static
                && self.objects.iter().any(|o| o.package == v.package)
            {
                let name = link.name().to_owned();
                imports.provide_by_objects(&name, &v.package);
            }
        }
        if let Some(name) = links.keys().next() {
            return Err(format!("@export vsys: no carried library '{name}'"));
        }
        Ok(imports)
    }
}

struct Package {
    name: PackageName,
    manifest: Manifest,
    /// Display directory (lexical, relative to the CLI input).
    display: PathBuf,
    /// Dependency name -> package index.
    deps: BTreeMap<String, usize>,
    modules: Vec<ModuleSource>,
    /// The type names (extern types, wire structs and enums) the `.vsys`
    /// libraries in this package's manifest declare, each with its
    /// library: a `use` of the package's root may name them (§16.3).
    foreign_types: BTreeMap<String, String>,
}
/// (package index, module path).
type ModuleKey = (usize, Vec<String>);
struct ModuleSource {
    /// Module path below the package root (empty for the root module).
    path: Vec<String>,
    file: usize,
    parsed: Module,
    constants: Vec<ConstantDecl>,
    disk_path: PathBuf,
    sugar: sugar::ModuleSugar,
}

/// True when `path` is a package directory (it holds a `Loom.toml`).
pub fn is_package(path: &Path) -> bool {
    path.is_dir() && path.join("Loom.toml").is_file()
}

/// Load the package at `dir`, its path-dependency closure, and assemble
/// them into one module. `Err` is an I/O failure; language and manifest
/// errors are reported in [`Assembled`].
pub fn load(dir: &Path) -> Result<Assembled, String> {
    load_for_target(dir, None, false)
}

/// Check a replacement for one package source without writing the file.
pub fn load_with_source(dir: &Path, path: &Path, source: &str) -> Result<Assembled, String> {
    let path = normalize(path);
    load_with_parser(
        dir,
        None,
        Some((&path, source)),
        true,
        None,
        false,
        std::env::consts::OS,
    )
}

/// Include test-only declarations in the root package. Dependencies are
/// loaded in ordinary mode.
pub fn load_for_tests(dir: &Path) -> Result<Assembled, String> {
    load_for_target(dir, None, true)
}

/// Assemble a package for the requested build. A WASI component may carry
/// a src-wasip2 implementation alongside its native src implementation.
pub fn load_for_target(
    dir: &Path,
    target: Option<&str>,
    include_tests: bool,
) -> Result<Assembled, String> {
    let wasi = target == Some(crate::wasm_backend::TARGET);
    let os = if wasi {
        "wasip2"
    } else if let Some(triple) = target {
        VSYS_TARGETS
            .iter()
            .find(|v| v.triple == triple)
            .map_or(std::env::consts::OS, |v| v.os)
    } else {
        std::env::consts::OS
    };
    load_with_parser(dir, None, None, include_tests, None, wasi, os)
}

type RootParser<'a> = dyn FnMut(&Path) -> Result<(String, crate::parser::Parse), String> + 'a;

type PreparedParser<'a> =
    dyn FnMut(&Path, &mut String) -> Result<crate::parser::Parse, String> + 'a;

/// Discover test cases after the module's lexical sugar imports have been resolved.
pub fn load_test_sources(
    dir: &Path,
    replacement: Option<(&Path, &str)>,
    prepare: &mut PreparedParser<'_>,
) -> Result<Assembled, String> {
    load_with_parser(
        dir,
        None,
        replacement,
        true,
        Some(prepare),
        false,
        std::env::consts::OS,
    )
}

fn read_source(path: &Path) -> Result<String, String> {
    fs::read_to_string(path).map_err(|error| format!("{}: {error}", path.display()))
}

/// The name of the compile-time builtin that embeds a file of the package.
pub const INCLUDE_STR: &str = "include_str";

/// A module's text with every `include_str("path")` call replaced by a
/// string literal holding the file at `path`, relative to `package_dir`
/// (the directory of the package's `Loom.toml`).
///
/// The loader expands a module as it reads it, so every later stage, the
/// Vesper ports included, sees an ordinary string literal. The path is a
/// literal of `/`-separated names, none of them empty, `.` or `..`, so the
/// file stays inside the package. The literal escapes every newline, so
/// the lines after a call keep their numbers.
///
/// A call is the name (not after `.` or `::`), `(`, a string literal and
/// `)`, with any whitespace between; comments and string literals are not
/// searched. `packages/vesper-stage2/src/loader.ves` expands the same way.
pub fn expand_includes(text: &str, package_dir: &Path) -> Result<String, String> {
    let b = text.as_bytes();
    let ident = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
    let space = |c: u8| matches!(c, b' ' | b'\t' | b'\r' | b'\n');
    let mut out = String::new();
    let (mut copied, mut i) = (0, 0);
    while i < b.len() {
        match b[i] {
            b'/' if b.get(i + 1) == Some(&b'/') => {
                i = b[i..]
                    .iter()
                    .position(|&c| c == b'\n')
                    .map_or(b.len(), |n| i + n);
            }
            b'/' if b.get(i + 1) == Some(&b'*') => {
                let mut depth = 1;
                i += 2;
                while depth > 0 && i < b.len() {
                    if b[i..].starts_with(b"/*") {
                        depth += 1;
                        i += 2;
                    } else if b[i..].starts_with(b"*/") {
                        depth -= 1;
                        i += 2;
                    } else {
                        i += 1;
                    }
                }
            }
            b'"' => i = string_end(b, i),
            c if ident(c) && (i == 0 || !ident(b[i - 1])) => {
                let start = i;
                while i < b.len() && ident(b[i]) {
                    i += 1;
                }
                // A method (`x.include_str`) or a path (`a::include_str`) is
                // not a call; a field value (`text: include_str(..)`) is.
                let method_or_path = b[..start]
                    .iter()
                    .rposition(|&c| !space(c))
                    .is_some_and(|k| b[k] == b'.' || (b[k] == b':' && k > 0 && b[k - 1] == b':'));
                if &text[start..i] != INCLUDE_STR || method_or_path {
                    continue;
                }
                let mut j = i;
                let skip = |j: &mut usize| {
                    while *j < b.len() && space(b[*j]) {
                        *j += 1;
                    }
                };
                skip(&mut j);
                if b.get(j) != Some(&b'(') {
                    continue;
                }
                j += 1;
                skip(&mut j);
                if b.get(j) != Some(&b'"') {
                    continue;
                }
                let line = 1 + b[..start].iter().filter(|&&c| c == b'\n').count();
                let fail = |why: String| format!("line {line}: {INCLUDE_STR}: {why}");
                let literal_end = string_end(b, j);
                let path = include_path(&text[j..literal_end]).map_err(fail)?;
                j = literal_end;
                skip(&mut j);
                if b.get(j) != Some(&b')') {
                    return Err(fail("expected `)` after the path".into()));
                }
                let file = package_dir.join(&path);
                let contents = fs::read_to_string(&file)
                    .map_err(|error| fail(format!("{}: {error}", file.display())))?;
                out.push_str(&text[copied..start]);
                out.push_str(&crate::parser::quote_string_literal(&contents));
                // A call over several lines keeps its line breaks after the
                // literal, so the lines after it keep their numbers.
                let breaks = b[start..j].iter().filter(|&&c| c == b'\n').count();
                out.extend(std::iter::repeat_n('\n', breaks));
                i = j + 1;
                copied = i;
            }
            _ => i += 1,
        }
    }
    if copied == 0 {
        return Ok(text.to_owned());
    }
    out.push_str(&text[copied..]);
    Ok(out)
}

/// One past the closing quote of the string literal opening at `b[start]`.
fn string_end(b: &[u8], start: usize) -> usize {
    let mut i = start + 1;
    while i < b.len() && b[i] != b'"' {
        i += if b[i] == b'\\' { 2 } else { 1 };
    }
    (i + 1).min(b.len())
}

/// The path of an `include_str` literal (with its quotes): `\\` and `\"`
/// are its only escapes, and it must name a file inside the package.
fn include_path(literal: &str) -> Result<String, String> {
    let Some(inner) = literal.strip_prefix('"').and_then(|s| s.strip_suffix('"')) else {
        return Err("the path's string literal is not closed".into());
    };
    let mut path = String::new();
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => match chars.next() {
                Some(e @ ('\\' | '"')) => path.push(e),
                _ => return Err("the path's only escapes are `\\\\` and `\\\"`".into()),
            },
            _ => path.push(c),
        }
    }
    if path
        .split('/')
        .any(|name| matches!(name, "" | "." | "..") || name.contains(['\\', ':', '\0']))
    {
        return Err(format!(
            "`{path}` must be a relative path of `/`-separated names inside the package, \
             with no empty, `.` or `..` name"
        ));
    }
    Ok(path)
}

fn load_with_parser(
    dir: &Path,
    parse: Option<&mut RootParser<'_>>,
    replacement: Option<(&Path, &str)>,
    root_tests: bool,
    prepare: Option<&mut PreparedParser<'_>>,
    wasi: bool,
    os: &str,
) -> Result<Assembled, String> {
    Ok(read_with_parser(
        dir,
        parse,
        replacement,
        root_tests,
        prepare,
        wasi,
        os,
        false,
    )?
    .assemble())
}

/// Reads the package graph (`Loader::package` and the sugar expansion):
/// everything [`load_with_parser`] does before assembly.
#[allow(clippy::too_many_arguments)]
fn read_with_parser<'a>(
    dir: &Path,
    parse: Option<&mut RootParser<'_>>,
    replacement: Option<(&'a Path, &'a str)>,
    root_tests: bool,
    prepare: Option<&mut PreparedParser<'_>>,
    wasi: bool,
    os: &'a str,
    defer_parse: bool,
) -> Result<Loading<'a>, String> {
    let mut loader = Loader {
        wasi,
        os,
        replacement,
        defer_parse,
        ..Loader::default()
    };
    let root = loader.package(dir, dir.to_path_buf(), &mut vec![], parse, root_tests)?;
    if let Some(root) = root
        && loader.manifest_errors.is_empty()
    {
        loader.expand_sugars(root, prepare)?;
    }
    Ok(Loading {
        loader,
        root,
        root_tests,
        deferred: defer_parse,
    })
}

/// Read the package graph [`load_for_target`] assembles, without assembling
/// it or (`defer_parse`) parsing its modules, for the Vesper driver to
/// assemble from [`Loading::assembly_input`] (#1986). A graph read without
/// its parses has neither parse diagnostics nor sugar, so only the Vesper
/// assembler, which parses every module, may assemble it, and only when no
/// module has a parse diagnostic; any other graph is loaded again with
/// [`load_for_target`].
pub fn read_for_target(
    dir: &Path,
    target: Option<&str>,
    include_tests: bool,
    defer_parse: bool,
) -> Result<Loading<'static>, String> {
    let wasi = target == Some(crate::wasm_backend::TARGET);
    let os = if wasi {
        "wasip2"
    } else if let Some(triple) = target {
        VSYS_TARGETS
            .iter()
            .find(|v| v.triple == triple)
            .map_or(std::env::consts::OS, |v| v.os)
    } else {
        std::env::consts::OS
    };
    read_with_parser(dir, None, None, include_tests, None, wasi, os, defer_parse)
}

/// A package graph read from disk: its manifests checked, its modules
/// parsed and its sugar expanded, before [`Loader::assemble`].
pub struct Loading<'a> {
    loader: Loader<'a>,
    root: Option<usize>,
    root_tests: bool,
    /// Read with `defer_parse`: the modules were not parsed.
    deferred: bool,
}

impl Loading<'_> {
    /// File diagnostics from discovery, parsing and sugar expansion, before assembly.
    pub fn diagnostics(&self) -> &[PackageDiagnostic] {
        &self.loader.diagnostics
    }

    /// The fields of [`Assembled`] the assembly leaves alone, around
    /// `module`.
    fn finish(self, mut module: Module) -> Assembled {
        let loader = self.loader;
        if loader.manifest_errors.is_empty() {
            module.source_layout = loader.sources.layout();
        }
        let package = self
            .root
            .map(|i| loader.packages[i].name.as_str().to_owned())
            .unwrap_or_default();
        let modules = self
            .root
            .map(|i| &loader.packages[i].modules[..])
            .unwrap_or(&[]);
        let root_module = modules.iter().find(|m| m.path.is_empty()).map(|m| m.file);
        let root_package_files: Vec<usize> = modules.iter().map(|m| m.file).collect();
        Assembled {
            module,
            sources: loader.sources,
            diagnostics: loader.diagnostics,
            manifest_errors: loader.manifest_errors,
            package,
            root_module,
            root_package_files,
            vsys: loader.vsys,
            objects: loader.objects,
        }
    }

    /// Whether the modules were left unparsed (`defer_parse`).
    pub fn deferred(&self) -> bool {
        self.deferred
    }

    /// Assembles the graph with [`Loader::assemble`]; a graph with manifest
    /// errors or no root package assembles to the empty module. The graph
    /// must have been read with its parses.
    pub fn assemble(mut self) -> Assembled {
        assert!(!self.deferred, "packages: assembling an unparsed graph");
        let module = match self.root {
            Some(root) if self.loader.manifest_errors.is_empty() => self.loader.assemble(root),
            _ => Module::default(),
        };
        self.finish(module)
    }

    /// The input of `@vesper/check-names-packages`'s `assembly_begin` (the
    /// layout is documented in that package's src/load.ves) when the
    /// Vesper assembler can assemble this graph exactly as
    /// [`Loader::assemble`] would: no manifest errors, no test-only
    /// declarations (the assembler parses every module with the ordinary
    /// parser) and no sugar anywhere (it keeps no expanded regions). The
    /// root package is package 0, and modules follow `Loader::assemble`'s
    /// order.
    pub fn assembly_input(&self) -> Option<Vec<u8>> {
        self.encode_input(false)
    }

    /// [`Loading::assembly_input`] for a graph whose sugar the Rust loader
    /// expanded: it also carries every module's `sugar` declarations and
    /// the regions suffix (each expanded region with the module defining
    /// its rule, for the definition-site renaming).
    pub fn sugar_assembly_input(&self) -> Option<Vec<u8>> {
        self.encode_input(true)
    }

    fn encode_input(&self, sugar: bool) -> Option<Vec<u8>> {
        let root = self.root?;
        let l = &self.loader;
        if root != 0
            || !l.manifest_errors.is_empty()
            || self.root_tests
            // The parse refuses sources over its byte budget.
            || l.sources.files.iter().any(|f| {
                f.text.len() > crate::parser::ParseLimits::default().max_source_bytes
            })
            || l.packages.iter().any(|p| {
                p.modules.iter().any(|m| {
                    !sugar && (!m.sugar.is_plain() || !m.parsed.sugar_origins.is_empty())
                })
            })
        {
            return None;
        }
        fn put(out: &mut Vec<u8>, x: usize) {
            out.extend((x as u64).to_le_bytes());
        }
        fn put_str(out: &mut Vec<u8>, s: &str) {
            put(out, s.len());
            out.extend(s.as_bytes());
            out.resize(out.len().next_multiple_of(8), 0);
        }
        let mut out = vec![];
        put(&mut out, l.packages.len());
        for p in &l.packages {
            put_str(&mut out, p.name.as_str());
            put(&mut out, p.deps.len());
            for (name, &dep) in &p.deps {
                put_str(&mut out, name);
                put(&mut out, dep);
            }
            let optional: Vec<_> = p
                .manifest
                .dependencies
                .iter()
                .filter(|(_, d)| d.optional)
                .collect();
            put(&mut out, optional.len());
            for (name, _) in optional {
                put_str(&mut out, name.as_str());
            }
        }
        put(&mut out, l.sources.files.len());
        for f in &l.sources.files {
            put_str(&mut out, &f.display);
            put(&mut out, f.base);
        }
        put(&mut out, l.packages.iter().map(|p| p.modules.len()).sum());
        for (i, p) in l.packages.iter().enumerate() {
            for m in &p.modules {
                put(&mut out, i);
                put(&mut out, m.path.len());
                for segment in &m.path {
                    put_str(&mut out, segment);
                }
                put(&mut out, m.file);
                put_str(&mut out, &l.sources.files[m.file].text);
            }
        }
        put(
            &mut out,
            l.packages.iter().map(|p| p.foreign_types.len()).sum(),
        );
        for (i, p) in l.packages.iter().enumerate() {
            for name in p.foreign_types.keys() {
                put(&mut out, i);
                put_str(&mut out, name);
            }
        }
        if !sugar {
            // No sugar declarations (see above).
            put(&mut out, 0);
            return Some(out);
        }
        let modules: Vec<_> = l.packages.iter().flat_map(|p| &p.modules).collect();
        put(
            &mut out,
            modules.iter().map(|m| m.sugar.declarations.len()).sum(),
        );
        for (i, m) in modules.iter().enumerate() {
            for (name, d) in &m.sugar.declarations {
                put(&mut out, i);
                put_str(&mut out, name);
                put(&mut out, usize::from(d.public));
            }
        }
        // No source maps and an empty policy trailer.
        put(&mut out, 0);
        put(&mut out, 0);
        // The regions suffix (packages/vesper-check-names-packages/src/load.ves).
        let index: BTreeMap<(usize, &[String]), usize> = l
            .packages
            .iter()
            .enumerate()
            .flat_map(|(p, package)| package.modules.iter().map(move |m| (p, m.path.as_slice())))
            .enumerate()
            .map(|(i, key)| (key, i))
            .collect();
        let expanded: Vec<_> = modules
            .iter()
            .enumerate()
            .filter(|(_, m)| !m.parsed.sugar_origins.is_empty())
            .collect();
        put(&mut out, expanded.len());
        for (i, m) in expanded {
            put(&mut out, i);
            put_str(&mut out, &m.sugar.fresh_prefix);
            put(&mut out, m.parsed.sugar_origins.len());
            for (region, (definition, _)) in m.parsed.sugar_origins.iter().zip(&m.sugar.origins) {
                put(&mut out, region.expanded.start);
                put(&mut out, region.expanded.end);
                put(&mut out, index[&(definition.0, definition.1.as_slice())]);
                put(&mut out, region.holes.len());
                for hole in &region.holes {
                    put(&mut out, hole.start);
                    put(&mut out, hole.end);
                }
            }
        }
        Some(out)
    }

    /// The graph as the Vesper assembler assembled it from
    /// [`Loading::assembly_input`]: its renamed module, the qualified
    /// display names of the renamed items and its diagnostics, which follow
    /// the loader's.
    pub fn assembled(
        mut self,
        module: Module,
        qualified: BTreeMap<String, String>,
        diagnostics: Vec<PackageDiagnostic>,
    ) -> Assembled {
        self.loader.sources.qualified.extend(qualified);
        self.loader.diagnostics.extend(diagnostics);
        self.finish(module)
    }
}

#[derive(Default)]
struct Loader<'a> {
    wasi: bool,
    packages: Vec<Package>,
    /// Canonical directory -> package index.
    by_path: BTreeMap<PathBuf, usize>,
    sources: SourceMap,
    diagnostics: Vec<PackageDiagnostic>,
    manifest_errors: Vec<(String, Diagnostic)>,
    vsys: Vec<PackageVsys>,
    objects: Vec<PackageObject>,
    os: &'a str,
    replacement: Option<(&'a Path, &'a str)>,
    /// Leave every module unparsed (an empty module, no diagnostics and no
    /// sugar): the Vesper driver parses them as it assembles (#1986).
    defer_parse: bool,
}

fn manifest_error(code: &str, message: impl Into<String>) -> Diagnostic {
    Diagnostic::new(code, message, 0..0)
}

/// `a/./b/../c` -> `a/c`, without touching the file system.
fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in path.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir
                if out
                    .components()
                    .next_back()
                    .is_some_and(|l| matches!(l, Component::Normal(_))) =>
            {
                out.pop();
            }
            _ => out.push(c),
        }
    }
    out
}

fn display(path: &Path) -> String {
    path.components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join("/")
}

/// One name component, escaped so `__` only ever separates components:
/// `_` becomes `_1` and `-` becomes `_2` (`geo-lib` -> `geo_2lib`).
fn escape_component(s: &str, out: &mut String) {
    for c in s.chars() {
        match c {
            '_' => out.push_str("_1"),
            '-' => out.push_str("_2"),
            c => out.push(c),
        }
    }
}
/// The internal name of `item` in module `path` of package `name`: escaped
/// components joined by `__` (`@demo/geometry` `util` `abs` ->
/// `demo__geometry__util__abs`). The encoding is injective.
pub(crate) fn mangled(name: &str, path: &[String], item: &str) -> String {
    let mut out = String::new();
    let (scope, pkg) = name
        .trim_start_matches('@')
        .split_once('/')
        .unwrap_or(("", name));
    for (i, component) in [scope, pkg]
        .into_iter()
        .chain(path.iter().map(String::as_str))
        .chain([item])
        .enumerate()
    {
        if i > 0 {
            out.push_str("__");
        }
        escape_component(component, &mut out);
    }
    out
}

fn is_module_segment(s: &str) -> bool {
    let mut chars = s.chars();
    chars
        .next()
        .is_some_and(|c| c.is_ascii_lowercase() || c == '_')
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

fn walk(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) -> Result<(), String> {
    if depth > MAX_DEPTH {
        return Err(format!(
            "{}: module tree deeper than {MAX_DEPTH}",
            dir.display()
        ));
    }
    let mut entries: Vec<_> = fs::read_dir(dir)
        .map_err(|e| format!("{}: {e}", dir.display()))?
        .collect::<Result<_, _>>()
        .map_err(|e| format!("{}: {e}", dir.display()))?;
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        // `metadata` follows symlinks: Bazel runfiles are symlink trees.
        let kind = std::fs::metadata(entry.path())
            .map_err(|e| format!("{}: {e}", entry.path().display()))?;
        if kind.is_dir() {
            walk(&entry.path(), depth + 1, out)?;
        } else if kind.is_file() && name.ends_with(".ves") {
            if out.len() >= MAX_FILES {
                return Err(format!("{}: more than {MAX_FILES} sources", dir.display()));
            }
            out.push(entry.path());
        }
    }
    Ok(())
}

impl Loader<'_> {
    /// Load one package (and, recursively, its dependencies). `stack` holds
    /// the canonical directories being loaded, for cycle detection.
    fn package(
        &mut self,
        dir: &Path,
        shown: PathBuf,
        stack: &mut Vec<(PathBuf, String)>,
        mut parse: Option<&mut RootParser<'_>>,
        include_tests: bool,
    ) -> Result<Option<usize>, String> {
        let canonical = fs::canonicalize(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        if let Some(i) = stack.iter().position(|(p, _)| *p == canonical) {
            let mut chain: Vec<_> = stack[i..].iter().map(|(_, n)| n.clone()).collect();
            chain.push(stack[i].1.clone());
            self.manifest_errors.push((
                display(&shown.join("Loom.toml")),
                manifest_error(
                    CYCLE,
                    format!("package dependency cycle: {}", chain.join(" -> ")),
                ),
            ));
            return Ok(None);
        }
        if let Some(&i) = self.by_path.get(&canonical) {
            return Ok(Some(i));
        }
        if self.packages.len() >= MAX_PACKAGES {
            return Err(format!("more than {MAX_PACKAGES} packages"));
        }
        let manifest_path = dir.join("Loom.toml");
        let manifest_shown = display(&shown.join("Loom.toml"));
        let text = fs::read_to_string(&manifest_path)
            .map_err(|e| format!("{}: {e}", manifest_path.display()))?;
        let manifest = match vesper_loom_calculus::parse_manifest(&text) {
            Ok(m) => m,
            Err(errors) => {
                for e in errors {
                    self.manifest_errors.push((
                        manifest_shown.clone(),
                        manifest_error(INVALID_PACKAGE, format!("{}: {}", e.subject, e.message)),
                    ));
                }
                return Ok(None);
            }
        };
        let name = manifest.package.name.clone();
        if let Some(other) = self.packages.iter().find(|p| p.name == name) {
            self.manifest_errors.push((
                manifest_shown,
                manifest_error(
                    INVALID_PACKAGE,
                    format!(
                        "package {} is loaded from two directories ({} and {})",
                        name.as_str(),
                        display(&other.display),
                        display(&shown)
                    ),
                ),
            ));
            return Ok(None);
        }
        // Sources first, so the root package's files come before its
        // dependencies' (its root module is not file 0 when another source
        // sorts first; see `Assembled::root_module`).
        let mut files = vec![];
        let target_src = format!("src-{}", self.os);
        let source_dir = if self.wasi && dir.join("src-wasip2").is_dir() {
            "src-wasip2"
        } else if !self.wasi && !self.os.is_empty() && dir.join(&target_src).is_dir() {
            target_src.as_str()
        } else {
            "src"
        };
        let src = dir.join(source_dir);
        if src.is_dir() {
            walk(&src, 0, &mut files)?;
        }
        let mut modules = vec![];
        let mut roots = vec![];
        for path in files {
            let relative = path.strip_prefix(&src).unwrap_or(&path).with_extension("");
            let mut segments: Vec<String> = relative
                .components()
                .map(|c| c.as_os_str().to_string_lossy().into_owned())
                .collect();
            let file_shown = display(&normalize(
                &shown
                    .join(source_dir)
                    .join(path.strip_prefix(&src).unwrap_or(&path)),
            ));
            if segments.len() == 1 && matches!(segments[0].as_str(), "lib" | "main") {
                roots.push(file_shown.clone());
                segments.clear();
            }
            if let Some(bad) = segments.iter().find(|s| !is_module_segment(s)) {
                self.manifest_errors.push((
                    file_shown,
                    manifest_error(
                        INVALID_PACKAGE,
                        format!("module name '{bad}' must be a lower-case identifier"),
                    ),
                ));
                continue;
            }
            let (text, parsed) = if let Some(parse) = parse.as_deref_mut() {
                parse(&path)?
            } else {
                let text = match self.replacement {
                    Some((replaced, text)) if normalize(&path) == replaced => text.to_owned(),
                    _ => read_source(&path)?,
                };
                let text = expand_includes(&text, dir)
                    .map_err(|error| format!("{}: {error}", path.display()))?;
                let parsed = if self.defer_parse {
                    crate::parser::Parse {
                        module: Module::default(),
                        constants: vec![],
                        green: crate::parser::parse("").green,
                        diagnostics: vec![],
                    }
                } else {
                    crate::parser::parse_for_package(&text, include_tests)
                };
                (text, parsed)
            };
            let (mut text, mut parsed) = (text, parsed);
            let mut rejected = false;
            if !parsed.diagnostics.is_empty() {
                match crate::proof_input::prepare(&text) {
                    Ok(Some(executable)) => {
                        text = executable;
                        parsed = crate::parser::parse_for_package(&text, include_tests);
                    }
                    Ok(None) => {}
                    Err(diagnostic) => {
                        parsed.diagnostics = vec![diagnostic];
                        rejected = true;
                    }
                }
            }
            let sugar = if rejected {
                sugar::ModuleSugar::default()
            } else {
                sugar::ModuleSugar::discover(&text, &mut parsed, include_tests)
            };
            let id = PackageFileId {
                package: name.as_str().to_owned(),
                relative: path
                    .strip_prefix(dir)
                    .expect("walked package file")
                    .to_owned(),
                view: SourceView::Module,
            };
            let file = self.add_file(Some(id), file_shown, text);
            for d in parsed.diagnostics {
                self.diagnostics.push(PackageDiagnostic {
                    file: Some(file),
                    diagnostic: d,
                });
            }
            modules.push(ModuleSource {
                path: segments,
                file,
                parsed: parsed.module,
                constants: parsed.constants,
                disk_path: path,
                sugar,
            });
        }
        if roots.len() > 1 {
            self.manifest_errors.push((
                manifest_shown.clone(),
                manifest_error(
                    INVALID_PACKAGE,
                    format!(
                        "a package has one root module, found {}",
                        roots.join(" and ")
                    ),
                ),
            ));
        }
        let foreign_types = self.package_vsys(dir, &shown, &manifest_shown, &manifest)?;
        self.package_objects(dir, &shown, &manifest_shown, &manifest);
        let index = self.packages.len();
        self.packages.push(Package {
            name: name.clone(),
            manifest: manifest.clone(),
            display: shown.clone(),
            deps: BTreeMap::new(),
            modules,
            foreign_types,
        });
        self.by_path.insert(canonical.clone(), index);
        stack.push((canonical, name.as_str().to_owned()));
        self.dependencies(index, &manifest, dir, &shown, &manifest_shown, stack)?;
        stack.pop();
        Ok(Some(index))
    }

    fn dependencies(
        &mut self,
        index: usize,
        manifest: &Manifest,
        dir: &Path,
        shown: &Path,
        manifest_shown: &str,
        stack: &mut Vec<(PathBuf, String)>,
    ) -> Result<(), String> {
        // Optional dependencies are enabled only through features, which
        // package checking does not select yet, so they are not loaded.
        for (dep_name, dep) in manifest.dependencies.iter().filter(|(_, d)| !d.optional) {
            let Some(path) = &dep.path else {
                self.manifest_errors.push((
                    manifest_shown.to_owned(),
                    manifest_error(
                        INVALID_PACKAGE,
                        format!(
                            "dependency {} has no `path`; registry dependencies are not supported yet",
                            dep_name.as_str()
                        ),
                    ),
                ));
                continue;
            };
            let dep_dir = dir.join(path);
            if !dep_dir.join("Loom.toml").is_file() {
                self.manifest_errors.push((
                    manifest_shown.to_owned(),
                    manifest_error(
                        INVALID_PACKAGE,
                        format!("dependency {}: no Loom.toml in '{path}'", dep_name.as_str()),
                    ),
                ));
                continue;
            }
            let Some(dep_index) =
                self.package(&dep_dir, normalize(&shown.join(path)), stack, None, false)?
            else {
                continue;
            };
            let found = &self.packages[dep_index];
            if found.name != *dep_name {
                self.manifest_errors.push((
                    manifest_shown.to_owned(),
                    manifest_error(
                        INVALID_PACKAGE,
                        format!(
                            "dependency {} at '{path}' is package {}",
                            dep_name.as_str(),
                            found.name.as_str()
                        ),
                    ),
                ));
                continue;
            }
            if !dep.version.matches(&found.manifest.package.version) {
                self.manifest_errors.push((
                    manifest_shown.to_owned(),
                    manifest_error(
                        INVALID_PACKAGE,
                        format!(
                            "dependency {} requires version {}, but '{path}' is {}",
                            dep_name.as_str(),
                            dep.version,
                            found.manifest.package.version
                        ),
                    ),
                ));
                continue;
            }
            self.packages[index]
                .deps
                .insert(dep_name.as_str().to_owned(), dep_index);
        }
        Ok(())
    }

    /// Read the `.vsys` files `[package] vsys` names: relative paths inside
    /// the package directory, each read once. Returns the type names the
    /// libraries declare, each with its library.
    fn package_vsys(
        &mut self,
        dir: &Path,
        shown: &Path,
        manifest_shown: &str,
        manifest: &Manifest,
    ) -> Result<BTreeMap<String, String>, String> {
        let mut seen = BTreeSet::new();
        let mut types = BTreeMap::new();
        for path in &manifest.package.vsys {
            let bad = |why: &str| {
                manifest_error(INVALID_PACKAGE, format!("package.vsys '{path}': {why}"))
            };
            // The Bridge checks the selected WASI surface using its host ABI.
            // The component backend maps those operations to WASI imports.
            let wasi_path;
            let path = if self.wasi && is_per_target_path(path) {
                wasi_path = path
                    .replace("@TARGET@", crate::wasm_backend::TARGET)
                    .replace("@OS@", "wasip2")
                    .replace("@ARCH@", "wasm32");
                &wasi_path
            } else {
                path
            };
            let relative = Path::new(path);
            if !path.ends_with(".vsys") {
                self.manifest_errors
                    .push((manifest_shown.into(), bad("expected a .vsys file")));
                continue;
            }
            if path.contains('\\')
                || !relative
                    .components()
                    .all(|c| matches!(c, Component::Normal(_) | Component::CurDir))
            {
                self.manifest_errors.push((
                    manifest_shown.into(),
                    bad("expected a relative path inside the package, with `/` separators and no `..`"),
                ));
                continue;
            }
            if !seen.insert(normalize(relative)) {
                self.manifest_errors
                    .push((manifest_shown.into(), bad("named twice")));
                continue;
            }
            let package = manifest.package.name.as_str().to_owned();
            let display_path = display(&normalize(&shown.join(relative)));
            let v = if is_per_target_path(path) {
                // A per-target import: each target reads the file its
                // expansion names, and a target without one cannot import it.
                let mut targets = vec![];
                for t in VSYS_TARGETS {
                    let expanded = expand_vsys_path(path, t);
                    let file = dir.join(&expanded);
                    if !file.is_file() {
                        continue;
                    }
                    let text = fs::read_to_string(&file)
                        .map_err(|e| format!("{}: {e}", file.display()))?;
                    targets.push((t.triple, display(&normalize(&shown.join(&expanded))), text));
                }
                if targets.is_empty() {
                    self.manifest_errors
                        .push((manifest_shown.into(), bad("no such file for any target")));
                    continue;
                }
                let host = vsys_target(None).ok().map(|(t, _)| t);
                let text = targets
                    .iter()
                    .find(|(t, _, _)| Some(*t) == host)
                    .unwrap_or(&targets[0])
                    .2
                    .clone();
                PackageVsys {
                    package,
                    display: display_path,
                    text,
                    targets,
                }
            } else {
                let file = dir.join(relative);
                if !file.is_file() {
                    self.manifest_errors
                        .push((manifest_shown.into(), bad("no such file")));
                    continue;
                }
                let text =
                    fs::read_to_string(&file).map_err(|e| format!("{}: {e}", file.display()))?;
                PackageVsys {
                    package,
                    display: display_path,
                    text,
                    targets: vec![],
                }
            };
            types.extend(v.type_names());
            self.vsys.push(v);
        }
        Ok(types)
    }

    /// Record the package's `[package] objects` (manuscript §16.3).
    fn package_objects(
        &mut self,
        dir: &Path,
        shown: &Path,
        manifest_shown: &str,
        manifest: &Manifest,
    ) {
        // Objects link only through one of the package's own static `.vsys`
        // libraries, which its capability ceiling must name (`Ffi[Lib]`), so
        // a package cannot link native code without that capability.
        let package = manifest.package.name.as_str();
        let has_static_library = self.vsys.iter().filter(|v| v.package == package).any(|v| {
            let (triple, text) = v
                .targets
                .first()
                .map_or((VSYS_TARGETS[0].triple, v.text.as_str()), |(t, _, text)| {
                    (*t, text.as_str())
                });
            let abi = target_of(triple).abi;
            let source = text.replace("@TARGET@", triple).replace("@ABI@", abi);
            vesper_ffi::sys::parse(&source, vesper_ffi::sys::Limits::default())
                .is_ok_and(|d| d.link().mode() == vesper_ffi::sys::LinkMode::Static)
        });
        let mut seen = BTreeSet::new();
        for path in &manifest.package.objects {
            let bad = |why: &str| {
                manifest_error(INVALID_PACKAGE, format!("package.objects '{path}': {why}"))
            };
            let relative = Path::new(path);
            if !relative
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| OBJECT_EXTENSIONS.contains(&e))
            {
                self.manifest_errors.push((
                    manifest_shown.into(),
                    bad("expected a C source (.c), an assembly source (.s, .S, .asm) or an object (.o, .obj)"),
                ));
                continue;
            }
            if path.contains('\\')
                || !relative
                    .components()
                    .all(|c| matches!(c, Component::Normal(_) | Component::CurDir))
            {
                self.manifest_errors.push((
                    manifest_shown.into(),
                    bad("expected a relative path inside the package, with `/` separators and no `..`"),
                ));
                continue;
            }
            if !seen.insert(normalize(relative)) {
                self.manifest_errors
                    .push((manifest_shown.into(), bad("named twice")));
                continue;
            }
            let files: Vec<(Option<&'static str>, PathBuf)> = if is_per_target_path(path) {
                VSYS_TARGETS
                    .iter()
                    .map(|t| (Some(t.triple), dir.join(expand_vsys_path(path, *t))))
                    .filter(|(_, f)| f.is_file())
                    .collect()
            } else {
                Some((None, dir.join(relative)))
                    .filter(|(_, f)| f.is_file())
                    .into_iter()
                    .collect()
            };
            if files.is_empty() {
                let why = if is_per_target_path(path) {
                    "no such file for any target"
                } else {
                    "no such file"
                };
                self.manifest_errors.push((manifest_shown.into(), bad(why)));
                continue;
            }
            if !has_static_library {
                self.manifest_errors.push((
                    manifest_shown.into(),
                    bad("objects provide a `link = \"static\"` .vsys library of this package, and it names none"),
                ));
                continue;
            }
            self.objects.push(PackageObject {
                package: manifest.package.name.as_str().to_owned(),
                display: display(&normalize(&shown.join(relative))),
                files,
            });
        }
    }

    fn add_file(&mut self, id: Option<PackageFileId>, display: String, text: String) -> usize {
        let base = self
            .sources
            .files
            .last()
            .map_or(0, |f| f.base + f.text.len() + 1);
        self.sources.files.push(SourceFile {
            id,
            display,
            text,
            base,
        });
        self.sources.files.len() - 1
    }

    fn error(&mut self, file: usize, code: &str, message: String, span: Span) {
        self.diagnostics.push(PackageDiagnostic {
            file: Some(file),
            diagnostic: Diagnostic::new(code, message, span),
        });
    }

    fn assemble(&mut self, root: usize) -> Module {
        let packages = std::mem::take(&mut self.packages);
        let mut resolver = Resolver::new(&packages, root);
        resolver.reexports();
        let mut diagnostics = vec![];
        resolver.overrides(&mut diagnostics);
        resolver.module_aliases(&mut diagnostics);
        for (file, d) in diagnostics {
            self.diagnostics.push(PackageDiagnostic {
                file: Some(file),
                diagnostic: d,
            });
        }
        // Root-module names (own items and re-exports) other modules must
        // not reach unimported: they keep their plain names in the output.
        let mut hidden: BTreeMap<String, Kind> = BTreeMap::new();
        if let Some(t) = resolver.tables.get(&(root, vec![])) {
            hidden.extend(t.items.iter().map(|(n, k)| (n.clone(), *k)));
        }
        // A `.vsys` type keeps its global name, so a re-export of one hides
        // nothing.
        if let Some(r) = resolver.reexported.get(&(root, vec![])) {
            hidden.extend(
                r.iter()
                    .filter(|(_, (key, _))| !resolver.is_foreign(key))
                    .map(|(n, (_, k))| (n.clone(), *k)),
            );
        }
        // Enum variants keep their names; record each one's owning enum so a
        // module may use it only when it declares or imports that enum.
        let mut variants = BTreeMap::new();
        for (p, package) in packages.iter().enumerate() {
            for m in &package.modules {
                for item in &m.parsed.items {
                    if let Item::Adt(a) = item
                        && a.is_enum
                    {
                        let definition = resolver.identity((p, m.path.clone(), a.name.clone()));
                        let shown = resolver.shown(&(p, m.path.clone(), a.name.clone()));
                        for v in &a.variants {
                            variants
                                .entry(v.name.clone())
                                .or_insert_with(|| (definition.clone(), shown.clone()));
                        }
                    }
                }
            }
        }
        // Fold literal constants by canonical declaration name before any
        // type or pattern consumes them during module renaming.
        let mut constants = BTreeMap::new();
        let mut scopes = BTreeMap::new();
        let mut untyped = BTreeSet::new();
        for (p, package) in packages.iter().enumerate() {
            for m in &package.modules {
                for declaration in &m.constants {
                    if let Some(f) = declaration.adapter(&m.parsed) {
                        let name = resolver.name_of(&(p, m.path.clone(), f.name.clone()));
                        if f.result == Type::Infer {
                            untyped.insert(name.clone());
                        }
                        if let Some(definition) =
                            crate::parser::ConstantDefinition::from_function(f)
                        {
                            scopes.insert(name.clone(), (p, m));
                            constants.insert(name, definition);
                        }
                    }
                }
            }
        }
        let literals = crate::parser::constant_values(&constants, |name, dependency, span| {
            let (mut package, mut module) = scopes[name];
            if let Some((p, path)) =
                sugar_definition(&module.parsed.sugar_origins, &module.sugar, span)
                && (*p != package || *path != module.path)
            {
                package = *p;
                module = packages[package].modules.iter().find(|m| m.path == *path)?;
            }
            resolver.constant_dependency(package, module, dependency)
        });
        let mut out = Module::default();
        // Variant and operation names stay global; record their owners.
        let mut globals: BTreeMap<String, (String, usize, Span)> = BTreeMap::new();
        for (p, package) in packages.iter().enumerate() {
            for m in &package.modules {
                let file = m.file;
                let base = self.sources.files[file].base;
                // Names this module binds: its own items, then its imports.
                let mut names = BTreeMap::new();
                let own = &resolver.tables[&(p, m.path.clone())].items;
                for (n, kind) in own {
                    let key = (p, m.path.clone(), n.clone());
                    let mangled = resolver.name_of(&key);
                    if mangled != *n && !resolver.renamed.contains_key(&key) {
                        self.sources
                            .qualified
                            .insert(mangled.clone(), resolver.shown(&key));
                    }
                    names.insert(
                        n.clone(),
                        BoundName {
                            definition: resolver.identity(key),
                            lowered: mangled,
                            kind: *kind,
                        },
                    );
                }
                let mut exported = vec![];
                let mut groups: BTreeMap<String, BTreeSet<DefinitionId<'_>>> = BTreeMap::new();
                for u in &m.parsed.uses {
                    let (target_pkg, target_path, module_shown) =
                        match resolver.use_module(p, &m.path, u) {
                            Ok(t) => t,
                            Err(d) => {
                                self.diagnostics.push(PackageDiagnostic {
                                    file: Some(file),
                                    diagnostic: d,
                                });
                                continue;
                            }
                        };
                    let same_module = target_pkg == p && target_path == m.path;
                    for n in &u.names {
                        // A value enum imports each member `E::M` as a
                        // constant.
                        if let Some(members) = resolver.group(
                            target_pkg,
                            &target_path,
                            &n.name,
                            same_module,
                            &module_shown,
                            n.span.clone(),
                        ) {
                            match members {
                                Ok(members) => {
                                    let local = n.local();
                                    let prefix = format!("{CONST_PREFIX}{local}::");
                                    if own.contains_key(local)
                                        || own.keys().any(|k| k.starts_with(&prefix))
                                    {
                                        self.error(
                                            file,
                                            AMBIGUOUS,
                                            format!("'{local}' is both declared in this module and imported"),
                                            n.span.clone(),
                                        );
                                        continue;
                                    }
                                    let targets = members
                                        .into_iter()
                                        .map(|(member, key)| {
                                            (
                                                format!("{local}::{member}"),
                                                BoundName {
                                                    lowered: resolver.name_of(&key),
                                                    definition: resolver.identity(key),
                                                    kind: Kind::Value,
                                                },
                                            )
                                        })
                                        .collect::<Vec<_>>();
                                    // Two imports of one local enum name must
                                    // be the same enum: no member may differ
                                    // and the member sets must agree.
                                    let source = targets
                                        .iter()
                                        .map(|(_, target)| target.definition.clone())
                                        .collect::<BTreeSet<_>>();
                                    match groups.get(local) {
                                        Some(existing) if *existing != source => {
                                            self.error(
                                                file,
                                                AMBIGUOUS,
                                                format!("'{local}' is imported twice from different items"),
                                                n.span.clone(),
                                            );
                                            continue;
                                        }
                                        _ => {}
                                    }
                                    if targets.iter().any(|(m, t)| {
                                        names.get(m).is_some_and(|existing| {
                                            existing.definition != t.definition
                                        })
                                    }) {
                                        self.error(
                                            file,
                                            AMBIGUOUS,
                                            format!(
                                                "'{local}' is imported twice from different items"
                                            ),
                                            n.span.clone(),
                                        );
                                        continue;
                                    }
                                    groups.insert(local.to_owned(), source);
                                    for (member, target) in targets {
                                        if u.public {
                                            exported.push(target.lowered.clone());
                                        }
                                        names.insert(member, target);
                                    }
                                }
                                Err(d) => self.diagnostics.push(PackageDiagnostic {
                                    file: Some(file),
                                    diagnostic: d,
                                }),
                            }
                            continue;
                        }
                        let (key, kind) = match resolver.lookup(
                            target_pkg,
                            &target_path,
                            &n.name,
                            same_module,
                            &module_shown,
                            n.span.clone(),
                        ) {
                            Ok(found) => found,
                            Err(d)
                                if d.code == UNKNOWN_IMPORT
                                    && resolver
                                        .imported_module(target_pkg, &target_path, u, n)
                                        .is_some() =>
                            {
                                continue;
                            }
                            Err(d) => {
                                self.diagnostics.push(PackageDiagnostic {
                                    file: Some(file),
                                    diagnostic: d,
                                });
                                continue;
                            }
                        };
                        let local = n.local().to_owned();
                        if own.contains_key(&local) {
                            self.error(
                                file,
                                AMBIGUOUS,
                                format!("'{local}' is both declared in this module and imported"),
                                n.span.clone(),
                            );
                            continue;
                        }
                        let target = resolver.name_of(&key);
                        let foreign = resolver.is_foreign(&key);
                        let definition = resolver.identity(key);
                        match names.get(&local) {
                            Some(existing) if existing.definition != definition => {
                                self.error(
                                    file,
                                    AMBIGUOUS,
                                    format!("'{local}' is imported twice from different items"),
                                    n.span.clone(),
                                );
                            }
                            _ => {
                                // A `.vsys` type is not a source item, so a
                                // root module does not export it.
                                if u.public && kind != Kind::Sugar && !foreign {
                                    exported.push(target.clone());
                                }
                                names.insert(
                                    local,
                                    BoundName {
                                        definition,
                                        lowered: target,
                                        kind,
                                    },
                                );
                            }
                        }
                    }
                }
                let is_root_module = p == root && m.path.is_empty();
                let mut renamer = Renamer {
                    names: &names,
                    hidden: if is_root_module { None } else { Some(&hidden) },
                    variants: &variants,
                    literals: &literals,
                    untyped: &untyped,
                    resolver: &resolver,
                    package: p,
                    module: &m.path,
                    sugar: &m.sugar,
                    regions: &m.parsed.sugar_origins,
                    effect_scope: None,
                    own,

                    shift: base,
                    values: vec![],
                    types: vec![],
                    array_nodes_remaining: crate::parser::ARRAY_EXPANSION_LIMIT,
                    diagnostics: vec![],
                };
                for (region, (definition, rule)) in
                    m.parsed.sugar_origins.iter().zip(&m.sugar.origins)
                {
                    let mut region = region.clone();
                    renamer.effect_scope = Some(definition);
                    renamer.effects(&mut region.emits, &region.expanded);
                    renamer.effect_scope = None;
                    renamer.span(&mut region.expanded);
                    for hole in &mut region.holes {
                        renamer.span(hole);
                    }
                    for (place, _) in &mut region.places {
                        renamer.span(place);
                    }
                    let owner = packages[definition.0]
                        .modules
                        .iter()
                        .find(|m| m.path == definition.1)
                        .expect("resolved sugar definition");
                    let rule_base =
                        self.sources.files[owner.sugar.original.unwrap_or(owner.file)].base;
                    let call_base = self.sources.files[m.sugar.original.unwrap_or(file)].base;
                    region.rule = rule_base + rule.start..rule_base + rule.end;
                    region.call = call_base + region.call.start..call_base + region.call.end;
                    out.sugar_origins.push(region);
                }
                for alias in &m.parsed.type_aliases {
                    let mut alias = alias.clone();
                    let mark = renamer.types.len();
                    renamer.types.extend(alias.params.iter().cloned());
                    renamer.ty(&mut alias.ty, &alias.span);
                    renamer.types.truncate(mark);
                    renamer.type_name(&mut alias.name, &alias.span);
                    renamer.span(&mut alias.span);
                    out.type_aliases.push(alias);
                }
                for item in &m.parsed.items {
                    let mut item = item.clone();
                    renamer.item(&mut item);
                    for (name, span) in global_names(&item) {
                        if let Some((owner, other_file, _)) = globals.get(&name) {
                            if *other_file != file {
                                renamer.diagnostics.push(Diagnostic::new(
                                    AMBIGUOUS,
                                    format!(
                                        "'{name}' is also declared in {owner}; enum variants and effect operations share one namespace"
                                    ),
                                    span.start - base..span.end - base,
                                ));
                            }
                        } else {
                            globals.insert(
                                name,
                                (self.sources.files[file].display.clone(), file, span),
                            );
                        }
                    }
                    out.items.push(item);
                }
                // Trait bounds and `use model` scopes are side tables keyed by
                // owner name and span: rename the owner and shift the spans.
                // A bound's arguments see its owner's generic parameters.
                let scopes = crate::type_aliases::generic_scopes(&m.parsed.items);
                for b in &m.parsed.trait_bounds {
                    let mut b = b.clone();
                    let mark = renamer.types.len();
                    if let Some(params) = scopes.get(&b.owner) {
                        renamer.types.extend(params.iter().cloned());
                    }
                    b.owner = renamer.owner(&b.owner);
                    renamer.trait_ref(&mut b.trait_ref);
                    renamer.types.truncate(mark);
                    renamer.span(&mut b.span);
                    out.trait_bounds.push(b);
                }
                for u in &m.parsed.model_uses {
                    let mut u = u.clone();
                    renamer.scoped_name(&mut u.model, &u.span, Kind::Model);
                    renamer.span(&mut u.span);
                    renamer.span(&mut u.scope);
                    out.model_uses.push(u);
                }
                for d in renamer.diagnostics {
                    self.diagnostics.push(PackageDiagnostic {
                        file: Some(file),
                        diagnostic: d,
                    });
                }
                out.public_items.extend(
                    m.parsed
                        .public_items
                        .iter()
                        .filter_map(|n| names.get(n).map(|binding| binding.lowered.clone())),
                );
                // A root module's `pub use` names are its exports too
                // (manuscript ch 11.3, "Re-exports").
                if is_root_module {
                    out.public_items.extend(exported);
                }
            }
        }
        self.packages = packages;
        out
    }
}

/// Which namespaces an item's name lives in. Functions are values, effects
/// are types, and a struct or enum is both (its name is a type and, for a
/// struct, its constructor; `E::V` paths start at the type). A function
/// import never shadows a type of the same spelling (`use self::r::u64`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Sugar,
    Value,
    Type,
    Both,
    Trait,
    Model,
    Associated,
}
impl Kind {
    fn of(item: &Item) -> Option<(String, Kind)> {
        match item {
            Item::Adt(a) => Some((a.name.clone(), Kind::Both)),
            Item::Function(f) => Some((f.name.clone(), Kind::Value)),
            Item::Effect(e) => Some((e.name.clone(), Kind::Type)),
            Item::Trait(t) => Some((t.name.clone(), Kind::Trait)),
            Item::Conformance(Conformance {
                kind: ConformanceKind::Model { name, .. },
                ..
            }) => Some((name.clone(), Kind::Model)),
            Item::Impl { .. } | Item::Conformance(_) => None,
        }
    }
    fn has(self, ns: Kind) -> bool {
        self == ns
            || (self == Kind::Both && matches!(ns, Kind::Type | Kind::Value))
            || (ns == Kind::Associated
                && matches!(self, Kind::Type | Kind::Both | Kind::Trait | Kind::Model))
    }
}

/// One module's declared names.
struct Table {
    items: BTreeMap<String, Kind>,
    constants: BTreeMap<String, String>,
    public: BTreeSet<String>,
}
impl Table {
    /// The names and backend symbols of a value enum's members.
    fn group(&self, group: &str) -> Option<Vec<(&str, &str)>> {
        let prefix = format!("{group}::");
        let members = self
            .constants
            .range(prefix.clone()..)
            .take_while(|(n, _)| n.starts_with(&prefix))
            .map(|(n, symbol)| (&n[prefix.len()..], symbol.as_str()))
            .filter(|(m, _)| !m.contains("::"))
            .collect::<Vec<_>>();
        (!members.is_empty()).then_some(members)
    }
}

/// A location used to walk this resolver's package graph.
type ItemKey = (usize, Vec<String>, String);

/// The declaration reached after walking the graph. Package traversal and
/// the choice of root export name do not affect this identity.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
enum DefinitionId<'a> {
    Source {
        package: &'a str,
        module: Vec<String>,
        name: String,
    },
    Foreign(String),
}

struct BoundName<'a> {
    definition: DefinitionId<'a>,
    /// Spelling used when emitting the flat AST for backend consumers.
    lowered: String,
    kind: Kind,
}

/// Module and item lookup over the whole package graph: `use` targets,
/// qualified paths, re-exports and the internal name of every item.
struct Resolver<'a> {
    packages: &'a [Package],
    root: usize,
    streaming: Option<usize>,
    tables: BTreeMap<ModuleKey, Table>,
    /// `pub use` names of each module: local name -> the original item.
    reexported: BTreeMap<ModuleKey, BTreeMap<String, (ItemKey, Kind)>>,
    aliases: BTreeMap<ModuleKey, BTreeMap<String, ModuleKey>>,
    /// Items the root module re-exports, renamed to the root's local name
    /// so the export path sees them as root items (`pub use self::m::f;`).
    renamed: BTreeMap<ItemKey, String>,
}
impl<'a> Resolver<'a> {
    fn new(packages: &'a [Package], root: usize) -> Self {
        let mut tables = BTreeMap::new();
        for (p, package) in packages.iter().enumerate() {
            for m in &package.modules {
                tables.insert(
                    (p, m.path.clone()),
                    Table {
                        items: m
                            .parsed
                            .items
                            .iter()
                            .filter_map(Kind::of)
                            .chain(
                                m.parsed
                                    .type_aliases
                                    .iter()
                                    .map(|alias| (alias.name.clone(), Kind::Type)),
                            )
                            .chain(
                                m.sugar
                                    .declarations
                                    .keys()
                                    .map(|n| (n.clone(), Kind::Sugar)),
                            )
                            .collect(),
                        constants: m
                            .constants
                            .iter()
                            .filter_map(|declaration| {
                                let f = declaration.adapter(&m.parsed)?;
                                Some((declaration.name.clone(), f.name.clone()))
                            })
                            .collect(),
                        public: m
                            .parsed
                            .public_items
                            .iter()
                            .filter(|name| !name.starts_with(CONST_PREFIX))
                            .cloned()
                            .chain(
                                m.constants
                                    .iter()
                                    .filter(|c| c.public)
                                    .filter_map(|c| c.adapter(&m.parsed).map(|f| f.name.clone())),
                            )
                            .chain(m.parsed.items.iter().filter_map(|item| match item {
                                Item::Trait(t) if t.public => Some(t.name.clone()),
                                Item::Conformance(Conformance {
                                    kind: ConformanceKind::Model { name, public: true },
                                    ..
                                }) => Some(name.clone()),
                                _ => None,
                            }))
                            .chain(
                                m.sugar
                                    .declarations
                                    .iter()
                                    .filter(|(_, d)| d.public)
                                    .map(|(n, _)| n.clone()),
                            )
                            .collect(),
                    },
                );
            }
        }
        Resolver {
            packages,
            root,
            streaming: packages
                .iter()
                .position(|p| p.name.as_str() == crate::stream_effects::PACKAGE),
            tables,
            reexported: BTreeMap::new(),
            aliases: BTreeMap::new(),
            renamed: BTreeMap::new(),
        }
    }
    /// The internal name of an item: its root re-export name, its plain
    /// name in the root package's root module, else the mangled name.
    fn name_of(&self, key: &ItemKey) -> String {
        if self.is_foreign(key) {
            return key.2.clone();
        }
        if let Some(n) = self.renamed.get(key) {
            return n.clone();
        }
        let (pkg, path, item) = key;
        if *pkg == self.root && path.is_empty() {
            return item.clone();
        }
        mangled(self.packages[*pkg].name.as_str(), path, item)
    }

    /// A stream package already in the graph supplies the same declaration
    /// for implicit references and explicit imports.
    fn streaming_name(&self, name: &str, namespace: Kind) -> Option<String> {
        let package = self.streaming?;
        if !crate::stream_effects::is_name(name) {
            return None;
        }
        let table = self.tables.get(&(package, vec![]))?;
        let kind = *table.items.get(name)?;
        let expected = if name == crate::stream_effects::EMIT {
            Kind::Type
        } else {
            Kind::Trait
        };
        (kind == expected && kind.has(namespace) && table.public.contains(name))
            .then(|| self.name_of(&(package, vec![], name.to_owned())))
    }
    /// Whether `key` names a type of one of its package's `.vsys`
    /// libraries rather than a source item: it keeps its global name.
    fn is_foreign(&self, (pkg, path, item): &ItemKey) -> bool {
        path.is_empty()
            && self.packages[*pkg].foreign_types.contains_key(item)
            && !self
                .tables
                .get(&(*pkg, vec![]))
                .is_some_and(|t| t.items.contains_key(item))
    }

    fn identity(&self, key: ItemKey) -> DefinitionId<'a> {
        if self.is_foreign(&key) {
            return DefinitionId::Foreign(key.2);
        }
        let (pkg, module, name) = key;
        DefinitionId::Source {
            package: self.packages[pkg].name.as_str(),
            module,
            name,
        }
    }
    /// The display name `@scope/name::m::item`.
    fn shown(&self, (pkg, path, item): &ItemKey) -> String {
        let mut out = self.packages[*pkg].name.as_str().to_owned();
        for segment in path {
            out.push_str("::");
            out.push_str(segment);
        }
        out.push_str("::");
        out.push_str(item);
        out
    }
    /// The module a `use` names: (package, module path, display name).
    fn use_module(
        &self,
        p: usize,
        current: &[String],
        u: &UseDecl,
    ) -> Result<(usize, Vec<String>, String), Diagnostic> {
        let (target_pkg, base, shown) =
            self.root_of(p, current, u.package.as_deref(), u.supers, u.span.clone())?;
        let mut path = base;
        path.extend(u.path.iter().cloned());
        let module_shown = std::iter::once(shown)
            .chain(u.path.iter().cloned())
            .collect::<Vec<_>>()
            .join("::");
        if !self.tables.contains_key(&(target_pkg, path.clone())) {
            return Err(Diagnostic::new(
                UNKNOWN_IMPORT,
                format!("no module {module_shown}"),
                u.span.clone(),
            ));
        }
        Ok((target_pkg, path, module_shown))
    }
    fn imported_module(
        &self,
        package: usize,
        parent: &[String],
        import: &UseDecl,
        name: &UseName,
    ) -> Option<ModuleKey> {
        if import.public
            || !name
                .alias
                .as_deref()
                .is_some_and(|alias| alias.starts_with(|c: char| c.is_ascii_lowercase()))
        {
            return None;
        }
        let mut path = parent.to_vec();
        path.push(name.name.clone());
        let key = (package, path);
        self.tables.contains_key(&key).then_some(key)
    }

    fn module_aliases(&mut self, diagnostics: &mut Vec<(usize, Diagnostic)>) {
        for (package, source) in self.packages.iter().enumerate() {
            for module in &source.modules {
                let mut aliases = BTreeMap::new();
                for import in &module.parsed.uses {
                    if import.public || import.names.iter().all(|name| name.alias.is_none()) {
                        continue;
                    }
                    let Ok((target, path, shown)) = self.use_module(package, &module.path, import)
                    else {
                        continue;
                    };
                    let same = target == package && path == module.path;
                    for name in &import.names {
                        let Some(key) = self.imported_module(target, &path, import, name) else {
                            continue;
                        };
                        let lookup =
                            self.lookup(target, &path, &name.name, same, &shown, name.span.clone());
                        if !lookup.is_err_and(|d| d.code == UNKNOWN_IMPORT)
                            || self
                                .group(target, &path, &name.name, same, &shown, name.span.clone())
                                .is_some()
                        {
                            continue;
                        }
                        let local = name.local().to_owned();
                        match aliases.entry(local) {
                            std::collections::btree_map::Entry::Vacant(entry) => {
                                entry.insert(key);
                            }
                            std::collections::btree_map::Entry::Occupied(entry)
                                if *entry.get() != key =>
                            {
                                diagnostics.push((
                                    module.file,
                                    Diagnostic::new(
                                        AMBIGUOUS,
                                        format!(
                                            "module alias '{}' is imported from different modules",
                                            entry.key()
                                        ),
                                        name.span.clone(),
                                    ),
                                ));
                            }
                            _ => {}
                        }
                    }
                }
                if !aliases.is_empty() {
                    self.aliases.insert((package, module.path.clone()), aliases);
                }
            }
        }
    }

    fn module_alias(&self, package: usize, path: &[String], alias: &str) -> Option<&ModuleKey> {
        self.aliases.get(&(package, path.to_vec()))?.get(alias)
    }
    /// A path root: `self` (the package root), `super` repeated `supers`
    /// times (ancestors of `current`) or a dependency `@scope/name`.
    fn root_of(
        &self,
        p: usize,
        current: &[String],
        package: Option<&str>,
        supers: usize,
        span: Span,
    ) -> Result<(usize, Vec<String>, String), Diagnostic> {
        if let Some(dep) = package {
            let owner = &self.packages[p];
            return match owner.deps.get(dep) {
                Some(&d) => Ok((d, vec![], self.packages[d].name.as_str().to_owned())),
                None => {
                    let optional = owner
                        .manifest
                        .dependencies
                        .iter()
                        .any(|(n, d)| n.as_str() == dep && d.optional);
                    Err(Diagnostic::new(
                        UNKNOWN_IMPORT,
                        if optional {
                            format!(
                                "{dep} is an optional dependency of {}, and package checking does not enable optional dependencies yet",
                                owner.name.as_str()
                            )
                        } else {
                            format!(
                                "{dep} is not a dependency of {}; add it to [dependencies] in Loom.toml",
                                owner.name.as_str()
                            )
                        },
                        span,
                    ))
                }
            };
        }
        if supers == 0 {
            return Ok((p, vec![], "self".to_owned()));
        }
        if supers > current.len() {
            return Err(Diagnostic::new(
                UNKNOWN_IMPORT,
                format!(
                    "`super` goes above the package root: module {} has {} ancestor module(s)",
                    if current.is_empty() {
                        "self".to_owned()
                    } else {
                        format!("self::{}", current.join("::"))
                    },
                    current.len()
                ),
                span,
            ));
        }
        let base = current[..current.len() - supers].to_vec();
        let shown = std::iter::once("self".to_owned())
            .chain(base.iter().cloned())
            .collect::<Vec<_>>()
            .join("::");
        Ok((p, base, shown))
    }
    /// Item `name` of a module: declared there (and `pub`, unless the
    /// lookup comes from that module), or one of its `pub use` names.
    fn lookup(
        &self,
        pkg: usize,
        path: &[String],
        name: &str,
        same_module: bool,
        module_shown: &str,
        span: Span,
    ) -> Result<(ItemKey, Kind), Diagnostic> {
        let key = (pkg, path.to_vec());
        if let Some(table) = self.tables.get(&key)
            && let Some((item, kind)) =
                table.items.get(name).map(|kind| (name, *kind)).or_else(|| {
                    table
                        .constants
                        .get(name)
                        .map(|symbol| (symbol.as_str(), Kind::Value))
                })
        {
            if !same_module && !table.public.contains(item) {
                return Err(Diagnostic::new(
                    PRIVATE_ITEM,
                    format!("'{name}' is private to module {module_shown}"),
                    span,
                )
                .with_help("mark the item `pub` to export it"));
            }
            return Ok(((pkg, path.to_vec(), item.to_owned()), kind));
        }
        if let Some((target, kind)) = self.reexported.get(&key).and_then(|r| r.get(name)) {
            return Ok((target.clone(), *kind));
        }
        // A type a `.vsys` library of the package declares (manuscript
        // §16.3): its name is global, so every importer names one type.
        if path.is_empty() && self.packages[pkg].foreign_types.contains_key(name) {
            // Generated as a struct or enum, so a type and a constructor,
            // like a source struct or enum.
            return Ok(((pkg, vec![], name.to_owned()), Kind::Both));
        }
        let d = Diagnostic::new(
            UNKNOWN_IMPORT,
            format!("module {module_shown} has no item '{name}'"),
            span,
        );
        Err(
            if name.starts_with(|c: char| c.is_ascii_uppercase()) && path.is_empty() {
                d.with_help(
                    "a `.vsys` library is not an item: every module names it directly, as `Lib::f(..)` and `eff [Ffi[Lib]]`, with no import",
                )
            } else {
                d
            },
        )
    }
    /// The members of a value enum `name` of a module, declared there (and
    /// `pub`, unless the lookup comes from that module) or re-exported by
    /// it: each member `M` with the item of its constant. `None` when the
    /// module has no value enum of that name.
    fn group(
        &self,
        pkg: usize,
        path: &[String],
        name: &str,
        same_module: bool,
        module_shown: &str,
        span: Span,
    ) -> Option<Result<Vec<(String, ItemKey)>, Diagnostic>> {
        let key = (pkg, path.to_vec());
        if let Some(table) = self.tables.get(&key)
            && let Some(members) = table.group(name)
        {
            let mut out = vec![];
            for (member, item) in members {
                if !same_module && !table.public.contains(item) {
                    return Some(Err(Diagnostic::new(
                        PRIVATE_ITEM,
                        format!("value enum '{name}' is private to module {module_shown}"),
                        span,
                    )
                    .with_help("mark the enum `pub` to export it")));
                }
                out.push((member.to_owned(), (pkg, path.to_vec(), item.to_owned())));
            }
            return Some(Ok(out));
        }
        let prefix = format!("{name}::");
        let members = self
            .reexported
            .get(&key)?
            .iter()
            .filter_map(|(local, (target, _))| {
                local
                    .strip_prefix(&prefix)
                    .map(|m| (m.to_owned(), target.clone()))
            })
            .collect::<Vec<_>>();
        (!members.is_empty()).then_some(Ok(members))
    }
    /// Resolve every module's `pub use` names to the items they re-export,
    /// following chains of re-exports to a fixed point. Names that do not
    /// resolve are reported when the module's imports are bound.
    fn reexports(&mut self) {
        loop {
            let mut changed = false;
            for (p, package) in self.packages.iter().enumerate() {
                for m in &package.modules {
                    for u in m.parsed.uses.iter().filter(|u| u.public) {
                        let Ok((tp, tpath, shown)) = self.use_module(p, &m.path, u) else {
                            continue;
                        };
                        let same = tp == p && tpath == m.path;
                        for n in &u.names {
                            let key = (p, m.path.clone());
                            if self
                                .reexported
                                .get(&key)
                                .is_some_and(|r| r.contains_key(n.local()))
                            {
                                continue;
                            }
                            if let Some(Ok(members)) =
                                self.group(tp, &tpath, &n.name, same, &shown, n.span.clone())
                            {
                                let r = self.reexported.entry(key).or_default();
                                for (m, target) in members {
                                    let local = format!("{}::{m}", n.local());
                                    if let std::collections::btree_map::Entry::Vacant(slot) =
                                        r.entry(local)
                                    {
                                        slot.insert((target, Kind::Value));
                                        changed = true;
                                    }
                                }
                            } else if let Ok(found) =
                                self.lookup(tp, &tpath, &n.name, same, &shown, n.span.clone())
                            {
                                self.reexported
                                    .entry(key)
                                    .or_default()
                                    .insert(n.local().to_owned(), found);
                                changed = true;
                            }
                        }
                    }
                }
            }
            if !changed {
                break;
            }
        }
    }
    /// Rename the items the root package's root module re-exports to their
    /// root names: `pub use self::m::f as g;` exports `m::f` as `g`.
    fn overrides(&mut self, diagnostics: &mut Vec<(usize, Diagnostic)>) {
        let key = (self.root, vec![]);
        let Some(reexported) = self.reexported.get(&key) else {
            return;
        };
        let file = self.packages[self.root]
            .modules
            .iter()
            .find(|m| m.path.is_empty())
            .map(|m| m.file)
            .unwrap_or(0);
        let mut renamed: BTreeMap<ItemKey, String> = BTreeMap::new();
        for (local, (item, kind)) in reexported {
            if *kind == Kind::Sugar {
                continue;
            }
            // `pub use self::f;` in the root module re-exports a root item
            // under its own name: nothing to rename. `pub use self::f as g;`
            // renames the root item `f` to `g` like any other re-export.
            // A constant keeps its function prefix under its new name.
            let local = &if item.2.starts_with(CONST_PREFIX) {
                format!("{CONST_PREFIX}{local}")
            } else {
                local.clone()
            };
            if item.0 == self.root && item.1.is_empty() && item.2 == *local {
                continue;
            }
            if let Some(first) = renamed.get(item) {
                let span = self.packages[self.root]
                    .modules
                    .iter()
                    .find(|m| m.path.is_empty())
                    .and_then(|m| {
                        m.parsed
                            .uses
                            .iter()
                            .flat_map(|u| &u.names)
                            .find(|n| n.local() == local)
                    })
                    .map(|n| n.span.clone())
                    .unwrap_or(0..0);
                diagnostics.push((
                    file,
                    Diagnostic::new(
                        AMBIGUOUS,
                        format!(
                            "{} is re-exported by the root module as both '{first}' and '{local}'",
                            self.shown(item)
                        ),
                        span,
                    )
                    .with_help("an item has one exported name; keep one `pub use`"),
                ));
                continue;
            }
            renamed.insert(item.clone(), local.clone());
        }
        self.renamed = renamed;
    }
    /// Resolve an initializer reference through the declaration's lexical
    /// module. Ordinary package renaming still reports bad imports.
    fn constant_dependency(
        &self,
        package: usize,
        module: &ModuleSource,
        written: &str,
    ) -> Option<String> {
        let name = written.strip_prefix(CONST_PREFIX).unwrap_or(written);
        let module_key = (package, module.path.clone());
        if let Some(local) = self.tables[&module_key].constants.get(name) {
            return Some(self.name_of(&(package, module.path.clone(), local.clone())));
        }
        if is_qualified(name)
            || name
                .split_once("::")
                .is_some_and(|(head, _)| self.module_alias(package, &module.path, head).is_some())
        {
            return self.qualified(package, &module.path, name, 0..0).ok();
        }
        for usage in &module.parsed.uses {
            let Ok((target, path, shown)) = self.use_module(package, &module.path, usage) else {
                continue;
            };
            let local = target == package && path == module.path;
            for import in &usage.names {
                if let Some(member) = name
                    .strip_prefix(import.local())
                    .and_then(|s| s.strip_prefix("::"))
                    && let Some(Ok(members)) = self.group(
                        target,
                        &path,
                        &import.name,
                        local,
                        &shown,
                        import.span.clone(),
                    )
                    && let Some((_, key)) = members.into_iter().find(|(n, _)| n == member)
                {
                    return Some(self.name_of(&key));
                }
                if import.local() == name
                    && let Ok((key, _)) = self.lookup(
                        target,
                        &path,
                        &import.name,
                        local,
                        &shown,
                        import.span.clone(),
                    )
                    && key.2.starts_with(CONST_PREFIX)
                {
                    return Some(self.name_of(&key));
                }
            }
        }
        None
    }

    /// A qualified path `self::m::f`, `super::m::T::new` or
    /// `@scope/name::m::E::V`: its root, the longest module path that
    /// leaves an item, the item, then any `::rest` (an associated name or
    /// variant), as the item's internal name followed by `::rest`.
    fn qualified(
        &self,
        p: usize,
        current: &[String],
        path: &str,
        span: Span,
    ) -> Result<String, Diagnostic> {
        let segments: Vec<&str> = path.split("::").collect();
        let (package, supers, rest) = if segments[0].starts_with('@') {
            (Some(segments[0]), 0, &segments[1..])
        } else if segments[0] == "super" {
            let n = segments.iter().take_while(|s| **s == "super").count();
            (None, n, &segments[n..])
        } else {
            (None, 0, &segments[1..])
        };
        let (pkg, base, shown) =
            if let Some((pkg, path)) = self.module_alias(p, current, segments[0]) {
                let shown = std::iter::once(self.packages[*pkg].name.as_str())
                    .chain(path.iter().map(String::as_str))
                    .collect::<Vec<_>>()
                    .join("::");
                (*pkg, path.clone(), shown)
            } else {
                self.root_of(p, current, package, supers, span.clone())?
            };
        if rest.is_empty() {
            return Err(Diagnostic::new(
                UNKNOWN_IMPORT,
                format!("the path `{path}` names a module, not an item"),
                span,
            ));
        }
        // The longest prefix of `rest` that is a module, leaving an item.
        let mut split = None;
        for j in (0..rest.len()).rev() {
            let mut module = base.clone();
            module.extend(rest[..j].iter().map(|s| (*s).to_owned()));
            if self.tables.contains_key(&(pkg, module.clone())) {
                split = Some((j, module));
                break;
            }
        }
        let Some((j, module)) = split else {
            return Err(Diagnostic::new(
                UNKNOWN_IMPORT,
                format!("no module {shown}"),
                span,
            ));
        };
        let module_shown = std::iter::once(shown)
            .chain(rest[..j].iter().map(|s| (*s).to_owned()))
            .collect::<Vec<_>>()
            .join("::");
        let same = pkg == p && module == current;
        // `m::E::M` names the member `M` of the value enum `E` of `m`.
        if j + 2 == rest.len()
            && let Some(Ok(members)) =
                self.group(pkg, &module, rest[j], same, &module_shown, span.clone())
            && let Some((_, key)) = members.into_iter().find(|(m, _)| m == rest[j + 1])
        {
            return Ok(self.name_of(&key));
        }
        let found = self.lookup(pkg, &module, rest[j], same, &module_shown, span.clone());
        let (key, _) = match found {
            // `self::nope::f`: a lower-case segment followed by more is a
            // module the path names, not a missing item.
            Err(d)
                if d.code == UNKNOWN_IMPORT
                    && j + 1 < rest.len()
                    && rest[j].starts_with(|c: char| c.is_ascii_lowercase()) =>
            {
                return Err(Diagnostic::new(
                    UNKNOWN_IMPORT,
                    format!("no module {module_shown}::{}", rest[j]),
                    span,
                ));
            }
            other => other?,
        };
        let mut out = self.name_of(&key);
        for r in &rest[j + 1..] {
            out.push_str("::");
            out.push_str(r);
        }
        Ok(out)
    }
}

/// A qualified path written in source: `self::..`, `super::..`, `@scope/name::..`.
fn is_qualified(name: &str) -> bool {
    name.starts_with("self::") || name.starts_with("super::") || name.starts_with('@')
}

/// Enum variants and effect operations: names that stay global.
fn global_names(item: &Item) -> Vec<(String, Span)> {
    match item {
        Item::Adt(a) if a.is_enum => a
            .variants
            .iter()
            .map(|v| (v.name.clone(), a.span.clone()))
            .collect(),
        Item::Effect(e) => e
            .ops
            .iter()
            .map(|o| (o.name.clone(), o.span.clone()))
            .collect(),
        _ => vec![],
    }
}

/// Renames a module's references to their internal names and shifts its
/// spans to the module's base offset.
struct Renamer<'a> {
    /// Names bound by the module: own items and imports, with the
    /// namespaces each one lives in.
    names: &'a BTreeMap<String, BoundName<'a>>,
    /// Root-module names this module must not see unimported.
    hidden: Option<&'a BTreeMap<String, Kind>>,
    /// Enum variant -> the owning enum's declaration.
    variants: &'a BTreeMap<String, (DefinitionId<'a>, String)>,
    /// Constant function (internal name) -> its literal value.
    literals: &'a BTreeMap<String, Literal>,
    /// Untyped value enum members (internal names), used as literals.
    untyped: &'a BTreeSet<String>,
    /// Qualified paths resolve against the whole package graph.
    resolver: &'a Resolver<'a>,
    package: usize,
    module: &'a [String],
    shift: usize,
    sugar: &'a sugar::ModuleSugar,
    regions: &'a [SugarEffectRegion],
    effect_scope: Option<&'a ModuleKey>,
    own: &'a BTreeMap<String, Kind>,
    /// Value bindings in scope.
    values: Vec<String>,
    /// Type and row parameters in scope.
    types: Vec<String>,
    array_nodes_remaining: usize,
    diagnostics: Vec<Diagnostic>,
}
fn sugar_definition<'a>(
    regions: &[SugarEffectRegion],
    sugar: &'a sugar::ModuleSugar,
    span: &Span,
) -> Option<&'a ModuleKey> {
    regions
        .iter()
        .zip(&sugar.origins)
        .rev()
        .filter(|(r, _)| {
            r.expanded.start <= span.start
                && span.end <= r.expanded.end
                && !r
                    .holes
                    .iter()
                    .any(|h| h.start <= span.start && span.end <= h.end)
        })
        .min_by_key(|(r, _)| r.expanded.len())
        .map(|(_, (scope, _))| scope)
}

impl Renamer<'_> {
    fn definition(&self, span: &Span) -> Option<&ModuleKey> {
        let scope = self
            .effect_scope
            .or_else(|| sugar_definition(self.regions, self.sugar, span))?;
        (scope.0 != self.package || scope.1 != self.module).then_some(scope)
    }
    fn span(&self, s: &mut Span) {
        *s = s.start + self.shift..s.end + self.shift;
    }
    /// A free name in namespace `ns`: imported/own item, else left for the
    /// checker. A root module item reached without an import is reported
    /// (local span).
    fn resolve(&mut self, n: &str, span: &Span, ns: Kind) -> Option<String> {
        if let Some(scope) = self.definition(span) {
            if let Some(target) = self.resolver.sugar_name(scope, n, ns) {
                return Some(target);
            }
            if let Some(target) = self.resolver.streaming_name(n, ns) {
                return Some(target);
            }
            if !n.starts_with(&self.sugar.fresh_prefix)
                && (self.names.get(n).is_some_and(|name| name.kind.has(ns))
                    || self
                        .hidden
                        .is_some_and(|h| h.get(n).is_some_and(|k| k.has(ns)))
                    || (ns == Kind::Value && self.values.iter().any(|bound| bound == n))
                    || (ns == Kind::Type && self.types.iter().any(|bound| bound == n)))
            {
                self.diagnostics.push(Diagnostic::new(
                    UNKNOWN_IMPORT,
                    format!(
                        "'{n}' is not declared or imported in the module that defines this sugar"
                    ),
                    span.clone(),
                ));
            }
            return None;
        }
        if let Some(binding) = self.names.get(n)
            && binding.kind.has(ns)
        {
            return Some(binding.lowered.clone());
        }
        // Variants are values: a type such as `String` is never one, even
        // when some package's enum has a variant of that spelling.
        if ns == Kind::Value
            && let Some((owner, shown)) = self.variants.get(n)
            && !self
                .names
                .values()
                .any(|binding| &binding.definition == owner)
        {
            self.diagnostics.push(
                Diagnostic::new(
                    UNKNOWN_IMPORT,
                    format!("variant '{n}' belongs to enum {shown}, which is not declared or imported in this module"),
                    span.clone(),
                )
                .with_help("import the enum to use its variants"),
            );
            return None;
        }
        if self
            .hidden
            .is_some_and(|h| h.get(n).is_some_and(|k| k.has(ns)))
        {
            self.diagnostics.push(
                Diagnostic::new(
                    UNKNOWN_IMPORT,
                    format!("'{n}' is not declared or imported in this module"),
                    span.clone(),
                )
                .with_help(format!(
                    "items of other modules need an import such as `use self::{n};` or a path such as `self::{n}`"
                )),
            );
            return None;
        }
        self.resolver.streaming_name(n, ns)
    }
    /// A qualified path, resolved to its internal name (or reported).
    fn qualified(&mut self, n: &mut String, span: &Span) {
        let (package, module) = self
            .definition(span)
            .map_or((self.package, self.module), |(p, m)| (*p, m.as_slice()));
        match self.resolver.qualified(package, module, n, span.clone()) {
            Ok(t) => *n = t,
            Err(d) => self.diagnostics.push(d),
        }
    }
    fn scoped_name(&mut self, name: &mut String, span: &Span, kind: Kind) -> bool {
        let (package, module) = self
            .definition(span)
            .map_or((self.package, self.module), |(p, path)| {
                (*p, path.as_slice())
            });
        if is_qualified(name)
            || name.split_once("::").is_some_and(|(head, _)| {
                self.resolver.module_alias(package, module, head).is_some()
            })
        {
            self.qualified(name, span);
            return true;
        }
        if let Some(target) = self.resolve(name, span, kind) {
            *name = target;
            return true;
        }
        false
    }

    /// A path name `Head::rest` or plain type/effect name.
    fn type_name(&mut self, n: &mut String, span: &Span) {
        self.type_path(n, span, Kind::Type);
    }

    fn type_path(&mut self, n: &mut String, span: &Span, namespace: Kind) {
        // A value enum member `E::M` (own `const$E::M` or imported).
        if n.contains("::")
            && self.definition(span).is_none()
            && let Some(binding) = self.names.get(n.as_str())
        {
            *n = binding.lowered.clone();
            return;
        }
        let (package, module) = self
            .definition(span)
            .map_or((self.package, self.module), |(p, m)| (*p, m.as_slice()));
        if is_qualified(n)
            || n.split_once("::").is_some_and(|(head, _)| {
                self.resolver.module_alias(package, module, head).is_some()
            })
        {
            self.qualified(n, span);
            return;
        }
        let (head, rest) = match n.split_once("::") {
            Some((h, r)) => (h.to_owned(), Some(r.to_owned())),
            None => (n.clone(), None),
        };
        if self.definition(span).is_none() && self.types.contains(&head) {
            return;
        }
        if let Some(t) = self.resolve(&head, span, namespace) {
            *n = match rest {
                Some(r) => format!("{t}::{r}"),
                None => t,
            };
        }
    }
    fn local_constant(&mut self, name: &str, span: &Span) -> Option<String> {
        if !name.as_bytes().first().is_some_and(u8::is_ascii_uppercase) {
            return None;
        }
        let synthetic = format!("{CONST_PREFIX}{name}");
        if let Some(scope) = self.definition(span) {
            self.resolver.sugar_name(scope, &synthetic, Kind::Value)
        } else {
            self.names
                .get(&synthetic)
                .map(|binding| binding.lowered.clone())
        }
    }

    fn value_name(&mut self, n: &mut String, span: &Span) {
        if n.contains("::") {
            self.type_path(n, span, Kind::Associated);
        } else if (self.definition(span).is_some() || !self.values.contains(n))
            && let Some(t) = self.resolve(n, span, Kind::Value)
        {
            *n = t;
        }
    }
    fn ty(&mut self, t: &mut Type, span: &Span) {
        match t {
            Type::Named(name, args)
                if name == crate::parser::ARRAY_LENGTH_MARKER && args.len() == 2 =>
            {
                let [element, length] = args.as_mut_slice() else {
                    unreachable!()
                };
                self.ty(element, span);
                let source = length.to_string();
                let length = match length {
                    Type::Named(source, args) if args.is_empty() => {
                        let mut resolved = source.clone();
                        if source.contains("::") {
                            let local = format!("{CONST_PREFIX}{source}");
                            if self.own.contains_key(&local)
                                && let Some(target) = self.resolve(&local, span, Kind::Value)
                            {
                                resolved = target;
                            } else {
                                self.type_name(&mut resolved, span);
                            }
                        } else if let Some(target) =
                            self.resolve(source, span, Kind::Value).or_else(|| {
                                self.resolve(&format!("{CONST_PREFIX}{source}"), span, Kind::Value)
                            })
                        {
                            resolved = target;
                        }
                        self.literals
                            .get(&resolved)
                            .and_then(|literal| match literal {
                                Literal::Int(n) => usize::try_from(*n).ok(),
                                _ => None,
                            })
                    }
                    Type::IntLiteral(n) => usize::try_from(*n).ok(),
                    _ => None,
                };
                let max = crate::parser::MAX_ARRAY_LENGTH;
                if let Some(length) = length.filter(|n| {
                    *n <= max && crate::parser::type_leaves(element).saturating_mul(*n) <= max
                }) {
                    let copies =
                        crate::parser::type_expansion_nodes(element).saturating_mul(length);
                    if copies <= self.array_nodes_remaining {
                        self.array_nodes_remaining -= copies;
                        *t = Type::Tuple(vec![element.clone(); length]);
                    } else {
                        self.diagnostics.push(Diagnostic::new(
                            "E0221",
                            "symbolic arrays exceed the per-module expansion limit",
                            span.clone(),
                        ));
                        *t = Type::Infer;
                    }
                } else {
                    self.diagnostics.push(Diagnostic::new(
                        "E0221",
                        format!("array length '{source}' must be a compile-time integer within the {max}-element limit"),
                        span.clone(),
                    ));
                    *t = Type::Infer;
                }
            }
            Type::Named(n, args) if is_effect_grade(n) || n == GHOST_INDEX_EXPR => {
                args.visit_spans(&mut |span| self.span(span));
            }
            Type::Named(n, args) if n == QUOTIENT_TYPE => {
                if let [_, repr, ..] = args.as_mut_slice() {
                    self.ty(repr, span);
                }
            }
            Type::Named(n, args)
                if matches!(
                    n.as_str(),
                    SUBSET_REFINEMENT_TYPE
                        | PATTERN_REFINEMENT_TYPE
                        | ENSURES_TYPE
                        | PARAM_INDEX_SELECTOR
                ) =>
            {
                if let Some((base, terms)) = args.split_first_mut() {
                    self.ty(base, span);
                    for term in terms {
                        term.visit_spans(&mut |span| self.span(span));
                    }
                }
            }
            Type::Named(n, args) if n == LATER_TYPE => {
                if let [_, payload] = args.as_mut_slice() {
                    self.ty(payload, span);
                }
            }
            Type::Named(n, args)
                if matches!(
                    n.as_str(),
                    STRONG_UPDATE_TYPE | GHOST_TYPE | GHOST_MEASURE_TYPE | MODE_SPEC_TYPE
                ) =>
            {
                for argument in args {
                    self.ty(argument, span);
                }
            }
            Type::Named(n, args) if n == PROJECTION_TYPE && args.len() == PROJECTION_ARITY => {
                self.ty(&mut args[PROJECTION_SUBJECT], span);
                if let Type::Named(trait_name, trait_args) = &mut args[PROJECTION_TRAIT] {
                    if trait_name != PROJECTION_ANY_TRAIT {
                        self.scoped_name(trait_name, span, Kind::Trait);
                    }
                    for arg in trait_args {
                        self.ty(arg, span);
                    }
                }
            }
            Type::Named(n, args) if n == DYN_TYPE && args.len() == 1 => {
                if let Type::Named(trait_name, trait_args) = &mut args[0] {
                    self.scoped_name(trait_name, span, Kind::Trait);
                    for arg in trait_args {
                        self.ty(arg, span);
                    }
                }
            }
            Type::Named(n, args) => {
                if self.definition(span).is_none() && args.is_empty() && self.types.contains(n) {
                    return;
                }
                self.type_name(n, span);
                for a in args {
                    self.ty(a, span);
                }
            }
            Type::Tuple(ts) => {
                for t in ts {
                    self.ty(t, span);
                }
            }
            Type::Function {
                params,
                result,
                effects,
                ..
            } => {
                for (_, p) in params {
                    self.ty(p, span);
                }
                self.ty(result, span);
                self.effects(effects, span);
            }
            Type::Row(e) => self.effects(e, span),
            Type::PartITerm(_) => t.visit_spans(&mut |span| self.span(span)),
            Type::IntLiteral(_) | Type::Infer => {}
        }
    }
    fn effects(&mut self, e: &mut Effects, span: &Span) {
        for i in &mut e.instances {
            self.effect(i, span);
        }
    }
    fn effect(&mut self, e: &mut Effect, span: &Span) {
        if self.definition(span).is_some() || !self.types.contains(&e.name) {
            self.type_name(&mut e.name, span);
        }
        for a in &mut e.args {
            self.ty(a, span);
        }
    }
    /// Capability labels of an effect row (`eff [c: Counter]`) are value
    /// names for operation receivers (`c.next()`), never item references.
    fn labels(&mut self, e: &Effects) {
        self.values
            .extend(e.instances.iter().filter_map(|i| i.label.clone()));
    }
    fn generics(&mut self, gs: &[Generic]) {
        self.types.extend(gs.iter().map(|g| g.name.clone()));
    }
    fn item(&mut self, item: &mut Item) {
        match item {
            Item::Adt(a) => {
                let span = a.span.clone();
                let old = a.name.clone();
                if let Some(binding) = self.names.get(&old) {
                    a.name = binding.lowered.clone();
                }
                let mark = self.types.len();
                self.generics(&a.generics);
                for v in &mut a.variants {
                    if !a.is_enum && v.name == old {
                        v.name = a.name.clone();
                    }
                    for f in &mut v.fields {
                        self.ty(&mut f.ty, &span);
                    }
                }
                self.types.truncate(mark);
                self.span(&mut a.span);
            }
            Item::Function(f) => {
                if let Some(binding) = self.names.get(&f.name) {
                    f.name = binding.lowered.clone();
                }
                self.function(f, &[]);
                if let Some(literal) = self.literals.get(&f.name) {
                    crate::parser::fold_constant_body(f, literal);
                }
            }
            Item::Effect(e) => {
                if let Some(binding) = self.names.get(&e.name) {
                    e.name = binding.lowered.clone();
                }
                let mark = self.types.len();
                self.generics(&e.generics);
                for op in &mut e.ops {
                    self.function(op, &[]);
                }
                self.types.truncate(mark);
                self.span(&mut e.span);
            }
            Item::Impl {
                ty,
                generics,
                methods,
            } => {
                let mark = self.types.len();
                self.generics(generics);
                let span = methods.first().map(|m| m.span.clone()).unwrap_or(0..0);
                self.ty(ty, &span);
                let outer = generics.clone();
                for m in methods {
                    self.function(m, &outer);
                }
                self.types.truncate(mark);
            }
            Item::Trait(t) => {
                if let Some(binding) = self.names.get(&t.name) {
                    t.name = binding.lowered.clone();
                }
                let mark = self.types.len();
                self.types.push("Self".into());
                self.generics(&t.generics);
                self.types.extend(t.assoc.iter().map(|a| a.name.clone()));
                for m in &mut t.methods {
                    self.function(m, &[]);
                }
                for a in &mut t.assoc {
                    self.span(&mut a.span);
                }
                self.types.truncate(mark);
                self.span(&mut t.span);
            }
            Item::Conformance(c) => {
                if let ConformanceKind::Model { name, .. } = &mut c.kind
                    && let Some(binding) = self.names.get(name)
                {
                    *name = binding.lowered.clone();
                }
                let mark = self.types.len();
                self.types.push("Self".into());
                self.generics(&c.generics);
                let span = c.span.clone();
                self.trait_ref(&mut c.trait_ref);
                self.ty(&mut c.self_ty, &span);
                for w in &mut c.where_clauses {
                    self.ty(&mut w.ty, &span);
                    self.trait_ref(&mut w.trait_ref);
                    self.span(&mut w.span);
                }
                for a in &mut c.assoc {
                    self.ty(&mut a.ty, &span);
                    self.span(&mut a.span);
                }
                for m in &mut c.methods {
                    self.function(m, &[]);
                }
                self.types.truncate(mark);
                self.span(&mut c.span);
            }
        }
    }
    /// Resolve a trait reference in the scope of the occurrence.
    fn trait_ref(&mut self, t: &mut TraitRef) {
        if matches!(
            t.name.as_str(),
            CLOCK_BOUND_TYPE | WHERE_PREDICATE | GHOST_DECL | GHOST_INDEX_BOUND | MODE_SPEC_TYPE
        ) {
            t.args.visit_spans(&mut |span| self.span(span));
            self.span(&mut t.span);
            return;
        }
        let span = t.span.clone();
        if let Some(streaming_trait) = crate::stream_effects::generator_stream_trait(t) {
            if let Some(name) = self.resolver.streaming_name(streaming_trait, Kind::Trait) {
                t.name = name;
                t.package = None;
            }
        } else if let Some(package) = &t.package {
            let mut path = format!("{package}::{}", t.name);
            if self.scoped_name(&mut path, &span, Kind::Trait) {
                t.name = path;
                t.package = None;
            }
        } else {
            self.scoped_name(&mut t.name, &span, Kind::Trait);
        }
        for a in &mut t.args {
            self.ty(a, &span);
        }
        self.span(&mut t.span);
    }
    /// The owner of a trait bound: `f`, `Type::method` or `Type`.
    fn owner(&self, owner: &str) -> String {
        let (head, rest) = match owner.split_once("::") {
            Some((h, r)) => (h, Some(r)),
            None => (owner, None),
        };
        let Some(binding) = self.names.get(head) else {
            return owner.to_owned();
        };
        let t = &binding.lowered;
        match rest {
            Some(r) => format!("{t}::{r}"),
            None => t.clone(),
        }
    }
    fn function(&mut self, f: &mut Function, outer: &[Generic]) {
        let span = f.span.clone();
        let (tmark, vmark) = (self.types.len(), self.values.len());
        self.generics(outer);
        self.generics(&f.generics);
        for p in &mut f.params {
            self.ty(&mut p.ty, &p.span.clone());
            self.values.push(p.name.clone());
            self.span(&mut p.span);
        }
        self.ty(&mut f.result, &span);
        self.effects(&mut f.effects, &span);
        self.labels(&f.effects);
        if let Some(body) = &mut f.body {
            self.expr(body);
        }
        self.types.truncate(tmark);
        self.values.truncate(vmark);
        self.span(&mut f.span);
    }
    /// Rename a pattern and bind its variables (the caller restores scope).
    fn pattern(&mut self, p: &mut Pattern) {
        let span = p.span.clone();
        let mut literal = None;
        match &mut p.kind {
            PatternKind::Wild | PatternKind::Literal(_) => {}
            PatternKind::Bind(n) => self.values.push(n.clone()),
            PatternKind::Range { first, last } => {
                let mark = self.values.len();
                self.pattern(first);
                self.pattern(last);
                self.values.truncate(mark);
            }
            PatternKind::Tuple(ps) => {
                for p in ps {
                    self.pattern(p);
                }
            }
            PatternKind::Constructor {
                name,
                fields,
                named,
            } => {
                let foreign = self.definition(&span);
                let explicit = format!("{CONST_PREFIX}{name}");
                let local = match foreign {
                    Some(scope) => self
                        .resolver
                        .sugar_name(scope, &explicit, Kind::Value)
                        .or_else(|| self.resolver.sugar_name(scope, name, Kind::Value)),
                    None => self
                        .names
                        .get(&explicit)
                        .or_else(|| self.names.get(name.as_str()))
                        .map(|binding| binding.lowered.clone()),
                };
                if let Some(t) = local.filter(|t| crate::arrays::is_const_function(t)) {
                    *name = t;
                } else {
                    self.type_name(name, &span);
                }
                if fields.is_empty()
                    && !*named
                    && let Some(l) = self.literals.get(name.as_str())
                {
                    literal = Some(l.clone());
                } else {
                    for (_, p) in fields {
                        self.pattern(p);
                    }
                }
            }
        }
        if let Some(l) = literal {
            p.kind = PatternKind::Literal(l);
        }
        self.span(&mut p.span);
    }
    fn clause(&mut self, c: &mut Clause) {
        let mark = self.values.len();
        for p in &mut c.pats {
            self.pattern(p);
        }
        self.expr(&mut c.body);
        self.values.truncate(mark);
    }
    fn expr(&mut self, e: &mut Expr) {
        let span = e.span.clone();
        match &mut e.kind {
            ExprKind::Literal(_) => {}
            ExprKind::Name(n) => {
                let written = n.contains(CONST_PREFIX);
                if let Some(target) = self.local_constant(n, &span) {
                    *n = target;
                } else {
                    self.value_name(n, &span);
                }
                // An imported constant or a path to one is a call of its
                // function, as the parser makes a module's own (empty
                // callee span: see `parser::lower_const_names`).
                if !written
                    && self.untyped.contains(n.as_str())
                    && let Some(l) = self.literals.get(n.as_str())
                {
                    e.kind = ExprKind::Literal(l.clone());
                } else if !written && crate::arrays::is_const_function(n) {
                    let callee = Expr {
                        kind: ExprKind::Name(std::mem::take(n)),
                        span: span.start + self.shift..span.start + self.shift,
                    };
                    e.kind = ExprKind::Call {
                        callee: Box::new(callee),
                        types: vec![],
                        args: vec![],
                    };
                }
            }
            ExprKind::Tuple(es) => {
                for e in es {
                    self.expr(e);
                }
            }
            ExprKind::Struct { name, fields } => {
                self.type_name(name, &span);
                for (_, e) in fields {
                    self.expr(e);
                }
            }
            ExprKind::Block { statements, tail } => {
                let mark = self.values.len();
                for s in statements {
                    match s {
                        Statement::Let { pat, ty, value, .. } => {
                            self.expr(value);
                            self.ty(ty, &pat.span.clone());
                            self.pattern(pat);
                        }
                        Statement::Expr(e) => self.expr(e),
                    }
                }
                if let Some(t) = tail {
                    self.expr(t);
                }
                self.values.truncate(mark);
            }
            ExprKind::Call {
                callee,
                types,
                args,
            } => {
                self.expr(callee);
                for t in types {
                    self.ty(t, &span);
                }
                for a in args {
                    self.expr(&mut a.expr);
                }
            }
            ExprKind::Field(e, _) | ExprKind::Try(e) | ExprKind::Unary(_, e) => self.expr(e),
            ExprKind::Index(a, b) | ExprKind::Binary(_, a, b) | ExprKind::Assign(_, a, b) => {
                self.expr(a);
                self.expr(b);
            }
            ExprKind::If {
                condition,
                then,
                otherwise,
            } => {
                self.expr(condition);
                self.expr(then);
                if let Some(o) = otherwise {
                    self.expr(o);
                }
            }
            ExprKind::Match { value, arms } => {
                self.expr(value);
                for (p, e) in arms {
                    let mark = self.values.len();
                    self.pattern(p);
                    self.expr(e);
                    self.values.truncate(mark);
                }
            }
            ExprKind::Closure {
                params,
                result,
                effects,
                body,
                ..
            } => {
                let mark = self.values.len();
                for p in params.iter_mut() {
                    self.ty(&mut p.ty, &p.span.clone());
                    self.values.push(p.name.clone());
                    self.span(&mut p.span);
                }
                self.ty(result, &span);
                self.effects(effects, &span);
                self.labels(effects);
                self.expr(body);
                self.values.truncate(mark);
            }
            ExprKind::Handle {
                effect,
                state,
                body,
                ret,
                ops,
            } => {
                self.effect(effect, &span);
                let mark = self.values.len();
                // A capability label (`handle c: E`) names the handler.
                if let Some(label) = &effect.label {
                    self.values.push(label.clone());
                }
                // The state pattern binds only through the clause patterns;
                // the body is checked in the outer environment.
                if let Some((pat, init)) = state {
                    self.expr(init);
                    let state_mark = self.values.len();
                    self.pattern(pat);
                    self.values.truncate(state_mark);
                }
                self.expr(body);
                self.clause(ret);
                for c in ops {
                    self.clause(c);
                }
                self.values.truncate(mark);
            }
            ExprKind::Loop(body) => self.expr(body),
            ExprKind::For { pat, iter, body } => {
                // The iterable is evaluated outside the pattern's scope.
                self.expr(iter);
                let mark = self.values.len();
                self.pattern(pat);
                self.expr(body);
                self.values.truncate(mark);
            }
            ExprKind::Range { start, end, .. } => {
                self.expr(start);
                self.expr(end);
            }
            ExprKind::Break(value) | ExprKind::Return(value) => {
                if let Some(v) = value {
                    self.expr(v);
                }
            }
            ExprKind::Continue => {}
        }
        self.span(&mut e.span);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mangling_is_injective_across_separator_characters() {
        let s = |v: &[&str]| v.iter().map(|c| (*c).to_owned()).collect::<Vec<_>>();
        assert_eq!(
            mangled("@demo/geometry", &s(&["util"]), "abs"),
            "demo__geometry__util__abs"
        );
        assert_ne!(
            mangled("@foo-bar/baz", &[], "x"),
            mangled("@foo/bar-baz", &[], "x")
        );
        assert_ne!(
            mangled("@a/b", &s(&["c__d"]), "x"),
            mangled("@a/b", &s(&["c", "d"]), "x")
        );
        assert_ne!(
            mangled("@a/b", &[], "c__x"),
            mangled("@a/b", &s(&["c"]), "x")
        );
        assert_ne!(
            mangled("@a/b_c", &[], "x"),
            mangled("@a/b", &s(&["c"]), "x")
        );
    }

    fn included(text: &str, files: &[(&str, &str)]) -> Result<String, String> {
        let dir = std::env::temp_dir().join(format!(
            "vesper-include-str-{}-{}",
            std::process::id(),
            text.len()
        ));
        for (path, contents) in files {
            let file = dir.join(path);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, contents).unwrap();
        }
        let out = expand_includes(text, &dir);
        let _ = fs::remove_dir_all(&dir);
        out
    }

    #[test]
    fn include_str_embeds_a_package_file_as_a_literal() {
        let files = [("data/a.txt", "one \"two\"\\\n\tthree\u{1}é\n")];
        let out = included(
            "fn f() -> Str {\n    include_str( \"data/a.txt\" )\n}\nfn g() {}\n",
            &files,
        )
        .unwrap();
        assert_eq!(
            out,
            "fn f() -> Str {\n    \"one \\\"two\\\"\\\\\\n\\tthree\\u{1}é\\n\"\n}\nfn g() {}\n"
        );
        let parsed = crate::parser::parse(&out);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let Item::Function(f) = &parsed.module.items[0] else {
            panic!("{:?}", parsed.module.items)
        };
        let ExprKind::Block { tail: Some(t), .. } = &f.body.as_ref().unwrap().kind else {
            panic!("{f:?}")
        };
        assert_eq!(
            t.kind,
            ExprKind::Literal(Literal::String(files[0].1.into()))
        );
    }

    #[test]
    fn include_str_works_as_a_field_value_and_over_several_lines() {
        let files = [("a.txt", "x")];
        let out = included(
            "fn f() -> C { C { text: include_str(\"a.txt\") } }\n\
             fn g() -> Str { include_str(\n    \"a.txt\"\n) }\nfn h() {}\n",
            &files,
        )
        .unwrap();
        assert_eq!(
            out,
            "fn f() -> C { C { text: \"x\" } }\nfn g() -> Str { \"x\"\n\n }\nfn h() {}\n"
        );
    }

    #[test]
    fn include_str_leaves_other_text_alone() {
        let text = "// include_str(\"x\")\n/* /* include_str(\"x\") */ */\n\
                    fn f() { s.include_str(\"x\"); m::include_str(\"x\"); \
                    my_include_str(\"x\"); \"include_str(\\\"x\\\")\"; include_str(n); }\n\
                    fn include_str(p: Str) -> Str { p }\n";
        assert_eq!(included(text, &[]).unwrap(), text);
    }

    #[test]
    fn include_str_paths_stay_inside_the_package() {
        for path in [
            "",
            "/etc/passwd",
            "../x",
            "a/../../x",
            "a//b",
            "./a",
            "a\\\\b",
            "c:/x",
        ] {
            let text = format!("fn f() -> Str {{ include_str(\"{path}\") }}");
            let error = included(&text, &[]).unwrap_err();
            assert!(
                error.starts_with("line 1: include_str: "),
                "{path}: {error}"
            );
        }
        let error = included("fn f() -> Str {\n include_str(\"missing.txt\") }", &[]).unwrap_err();
        assert!(error.starts_with("line 2: include_str: "), "{error}");
        let error = included("fn f() -> Str { include_str(\"a\" \"b\") }", &[("a", "")]);
        assert!(error.unwrap_err().contains("expected `)`"));
    }
}
