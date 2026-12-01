//! Rust crate front end over `syn`.
//!
//! Public free functions and public inherent methods are lifted:
//!
//! * `&T` / `&self` become `in`, `&mut T` / `&mut self` become `inout`, owned
//!   non-`Copy` values become `sink`, and `Copy` scalars stay plain values;
//! * when a borrowed parameter's type is a crate struct and the body only
//!   reaches it through field projections, the parameter gets a FieldTree
//!   footprint (`inout state.{last_crc, record_count}: DecoderStats`). A body
//!   scan is a conservative syntactic summary: a method call on a field of a
//!   unique borrow counts as a write, any whole-value use, shadowing or macro
//!   mention drops the footprint.
//!
//! Refused with a typed reason: raw pointers without a `vesper-migrate:`
//! annotation, interior mutability (`Cell`, `RefCell`, atomics, locks and
//! structs containing them), self-referential lifetimes (`&'a mut T<'a>`),
//! returned borrows, types that carry lifetimes, generics, `impl`/`dyn`
//! traits, function pointers and data-carrying enums.
//!
//! Only `#[no_mangle] pub extern "C" fn` items get `.vsys` entries; other
//! functions get Vesper declarations and a [`RefusalReason::NotCAbi`] note.
//!
//! Raw-pointer annotation (a doc line on the function, valid Rust):
//! `/// vesper-migrate: <param> in|out|inout [len <len_param>] [nullable]`.
//! `len` folds the following `usize` parameter into a slice (`in`/`inout`
//! only) of integers or wire structs; without it the pointer is a single
//! element, lifted to `nocapture in|out|inout name: T` for an integer or
//! wire-struct pointee. Annotated pointers are non-null unless the annotation
//! ends in `nullable`, which lifts them to `Option[T]` / `Option[CSlice[T]]`.
//! Two annotated raw pointers to the same type, one of them written, are
//! refused as [`RefusalReason::AliasingPointers`]. In C-ABI functions,
//! `&T`/`&mut T` of an integer or struct lift to `nocapture in|inout`
//! single pointers (Rust references are non-null and never alias a `&mut`).
//! Static references, including through aliases, and references whose named
//! lifetimes have explicit bounds are conservatively refused as `nocapture`.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use proc_macro2::{TokenStream, TokenTree};
use syn::visit::Visit;
use syn::{
    Attribute, BinOp, Expr, Fields, FnArg, GenericArgument, ImplItem, Item, Member, Pat,
    PathArguments, ReturnType, Signature, Type, Visibility,
};
use vesper_ffi::{Declaration, Endian, Field, Integer, WireType};

use crate::{
    Access, ErrorKind, LiftedEnum, LiftedField, LiftedFunction, LiftedParam, LiftedStruct, Limits,
    MigrateError, Migration, Mode, Origin, PointerAccess, Refusal, RefusalReason, Scalar, SysParam,
    SysPointee, SysSignature, SysValue, lift::LegacyRustParamSummary,
};

#[cfg(not(feature = "vesper-port"))]
const INTERIOR: &[&str] = &[
    "Cell",
    "RefCell",
    "UnsafeCell",
    "OnceCell",
    "LazyCell",
    "SyncUnsafeCell",
    "Mutex",
    "RwLock",
    "OnceLock",
    "LazyLock",
    "Rc",
    "Arc",
    "Weak",
];

type Why = (RefusalReason, String);

#[derive(Debug, Clone, PartialEq, Eq)]
enum RTy {
    Unit,
    Scalar(Scalar),
    Bool,
    /// Vesper-only primitive (`isize`, `u128`, `char`, `f32`, ...).
    Prim(String, RefusalReason),
    Named(String),
    Str,
    Ref {
        mutable: bool,
        inner: Box<RTy>,
    },
    Slice(Box<RTy>),
    Array(Box<RTy>, u64),
    Raw {
        mutable: bool,
        inner: Box<RTy>,
    },
    Std(String, Vec<RTy>),
    Tuple(Vec<RTy>),
}

impl RTy {
    #[cfg(feature = "vesper-port")]
    fn vesper(&self) -> String {
        let mut args_buf = Vec::new();
        let mut args_starts = Vec::new();
        let mut args_lens = Vec::new();
        let mut pack_args = |items: &[RTy]| -> usize {
            let mut total = 0usize;
            for item in items {
                let s = item.vesper();
                args_starts.push(args_buf.len() as u64);
                args_lens.push(s.len() as u64);
                args_buf.extend_from_slice(s.as_bytes());
                total += s.len();
            }
            total + items.len().saturating_sub(1) * 2
        };
        let (kind, array_len, head, extra): (u8, u64, String, usize) = match self {
            Self::Unit => (0, 0, String::new(), 4),
            Self::Bool => (1, 0, String::new(), 4),
            Self::Str => (2, 0, String::new(), 3),
            Self::Slice(e) if **e == Self::Scalar(Scalar::U8) => (3, 0, String::new(), 9),
            Self::Scalar(s) => (4, 0, s.name().to_owned(), 0),
            Self::Prim(p, _) => (4, 0, p.clone(), 0),
            Self::Named(n) => (4, 0, n.clone(), 0),
            Self::Ref { inner, .. } | Self::Raw { inner, .. } => return inner.vesper(),
            Self::Slice(e) => (5, 0, e.vesper(), 7),
            Self::Array(e, n) => (6, *n, e.vesper(), 32),
            Self::Std(n, args) if args.is_empty() => (4, 0, n.clone(), 0),
            Self::Std(n, args) => {
                let joined = pack_args(args);
                (7, 0, n.clone(), joined + 2)
            }
            Self::Tuple(ts) => {
                let joined = pack_args(ts);
                (8, 0, String::new(), joined + 2)
            }
        };
        let mut out = vec![0u8; head.len() + extra];
        let written = crate::binding::migrate_render_rty_vesper(
            kind,
            array_len,
            head.as_bytes(),
            &args_buf,
            &args_starts,
            &args_lens,
            &mut out,
        ) as usize;
        out.truncate(written);
        String::from_utf8(out).unwrap_or_default()
    }

    #[cfg(not(feature = "vesper-port"))]
    fn vesper(&self) -> String {
        match self {
            Self::Unit => "Unit".into(),
            Self::Scalar(s) => s.name().into(),
            Self::Bool => "bool".into(),
            Self::Prim(p, _) => p.clone(),
            Self::Named(n) => n.clone(),
            Self::Str => "Str".into(),
            Self::Ref { inner, .. } | Self::Raw { inner, .. } => inner.vesper(),
            Self::Slice(e) if **e == Self::Scalar(Scalar::U8) => "ByteSlice".into(),
            Self::Slice(e) => format!("Slice[{}]", e.vesper()),
            Self::Array(e, n) => format!("[{}; {n}]", e.vesper()),
            Self::Std(n, args) if args.is_empty() => n.clone(),
            Self::Std(n, args) => format!(
                "{n}[{}]",
                args.iter().map(Self::vesper).collect::<Vec<_>>().join(", ")
            ),
            Self::Tuple(ts) => format!(
                "({})",
                ts.iter().map(Self::vesper).collect::<Vec<_>>().join(", ")
            ),
        }
    }
    fn rty_kind(&self) -> u8 {
        match self {
            Self::Ref { .. } | Self::Raw { .. } => 0,
            Self::Slice(_) | Self::Array(_, _) => 1,
            Self::Std(_, _) | Self::Tuple(_) => 2,
            Self::Scalar(_) | Self::Bool | Self::Unit | Self::Prim(..) => 3,
            Self::Named(_) | Self::Str => 4,
        }
    }
    fn contains_borrow(&self) -> bool {
        let kind = self.rty_kind();
        let child_has_borrow = match self {
            Self::Slice(e) | Self::Array(e, _) => e.contains_borrow(),
            Self::Std(_, a) | Self::Tuple(a) => a.iter().any(Self::contains_borrow),
            _ => false,
        };
        #[cfg(feature = "vesper-port")]
        {
            crate::binding::migrate_rust_rty_contains_borrow(kind, child_has_borrow)
        }
        #[cfg(not(feature = "vesper-port"))]
        {
            kind == 0 || ((kind == 1 || kind == 2) && child_has_borrow)
        }
    }
    fn is_copy_value(&self) -> bool {
        let kind = self.rty_kind();
        #[cfg(feature = "vesper-port")]
        {
            crate::binding::migrate_rust_rty_is_copy_value(kind)
        }
        #[cfg(not(feature = "vesper-port"))]
        {
            kind == 3
        }
    }
}

/// One module's items, with the module path for messages.
struct ModuleItems {
    items: Vec<Item>,
}

struct Crate {
    name: String,
    modules: Vec<ModuleItems>,
    notes: Vec<Refusal>,
}

fn file_error(path: &Path, e: syn::Error) -> MigrateError {
    let raw_line = e.span().start().line as u64;
    #[cfg(feature = "vesper-port")]
    let line = crate::binding::migrate_clamp_line_1based(raw_line) as usize;
    #[cfg(not(feature = "vesper-port"))]
    let line = (raw_line as usize).max(1);
    MigrateError::new(
        ErrorKind::Syntax,
        Some(line),
        format!("{}: {e}", path.display()),
    )
}

fn parse_file(path: &Path, source: &str, limits: Limits) -> Result<syn::File, MigrateError> {
    if crate::exceeds_budget(source.len() as u64, limits.source_bytes as u64) {
        return Err(MigrateError::new(
            ErrorKind::Limit,
            None,
            format!("{}: source byte budget exceeded", path.display()),
        ));
    }
    crate::check_nesting(source, limits.nesting)?;
    syn::parse_file(source).map_err(|e| file_error(path, e))
}

fn is_pub(v: &Visibility) -> bool {
    matches!(v, Visibility::Public(_))
}

fn has_attr(attrs: &[Attribute], name: &str) -> bool {
    attrs.iter().any(|a| a.path().is_ident(name))
}

/// `#[cfg]` / `#[cfg_attr]` items depend on a build configuration that this
/// front end does not evaluate, so they are refused rather than treated as
/// unconditional exports.
fn conditional(attrs: &[Attribute]) -> bool {
    attrs.iter().any(|a| {
        let Some(ident) = a.path().get_ident() else {
            return false;
        };
        let s = ident.to_string();
        #[cfg(feature = "vesper-port")]
        {
            crate::binding::migrate_rust_is_cfg_attr(s.as_bytes())
        }
        #[cfg(not(feature = "vesper-port"))]
        {
            s == "cfg" || s == "cfg_attr"
        }
    })
}

fn cfg_refusal(item: String) -> Refusal {
    Refusal::new(
        item,
        RefusalReason::UnsupportedItem,
        "conditional (#[cfg]/#[cfg_attr]) item: target and feature configuration is not evaluated",
    )
}

fn item_attrs(item: &Item) -> Option<(&[Attribute], String)> {
    Some(match item {
        Item::Struct(s) => (&s.attrs, format!("struct {}", s.ident)),
        Item::Enum(e) => (&e.attrs, format!("enum {}", e.ident)),
        Item::Type(x) => (&x.attrs, format!("type {}", x.ident)),
        Item::Fn(f) => (&f.attrs, format!("fn {}", f.sig.ident)),
        Item::Impl(i) => (
            &i.attrs,
            format!("impl {}", quote::ToTokens::to_token_stream(&i.self_ty)),
        ),
        Item::Trait(x) => (&x.attrs, format!("trait {}", x.ident)),
        Item::Const(x) => (&x.attrs, format!("const {}", x.ident)),
        Item::Static(x) => (&x.attrs, format!("static {}", x.ident)),
        Item::Union(x) => (&x.attrs, format!("union {}", x.ident)),
        _ => return None,
    })
}

fn no_mangle(attrs: &[Attribute]) -> bool {
    attrs.iter().any(|a| {
        let Some(ident) = a.path().get_ident() else {
            return false;
        };
        let path_s = ident.to_string();
        let inner = a
            .meta
            .require_list()
            .ok()
            .map(|l| l.tokens.to_string().trim().to_owned());
        let has_inner = inner.is_some();
        let inner_s = inner.as_deref().unwrap_or("");
        #[cfg(feature = "vesper-port")]
        {
            crate::binding::migrate_rust_is_no_mangle_attr(
                path_s.as_bytes(),
                inner_s.as_bytes(),
                has_inner,
            )
        }
        #[cfg(not(feature = "vesper-port"))]
        {
            path_s == "no_mangle" || (path_s == "unsafe" && has_inner && inner_s == "no_mangle")
        }
    })
}

fn repr(attrs: &[Attribute]) -> Vec<String> {
    let mut out = vec![];
    for a in attrs.iter().filter(|a| a.path().is_ident("repr")) {
        let parsed = a.parse_nested_meta(|m| {
            out.push(
                m.path
                    .get_ident()
                    .map_or_else(|| "<path>".to_string(), |i| i.to_string()),
            );
            if m.input.peek(syn::token::Paren) {
                let content;
                syn::parenthesized!(content in m.input);
                let _: TokenStream = content.parse()?;
            }
            Ok(())
        });
        if parsed.is_err() {
            // Unknown syntax is never mistaken for a plain `repr(C)`.
            out.push("<unparsed>".into());
        }
    }
    out
}

fn doc_lines(attrs: &[Attribute]) -> Vec<String> {
    attrs
        .iter()
        .filter(|a| a.path().is_ident("doc"))
        .filter_map(|a| match &a.meta {
            syn::Meta::NameValue(nv) => match &nv.value {
                Expr::Lit(l) => match &l.lit {
                    syn::Lit::Str(s) => Some(s.value()),
                    _ => None,
                },
                _ => None,
            },
            _ => None,
        })
        .collect()
}

/// Load a crate rooted at `dir` (reads `Cargo.toml` for the package name and
/// follows `pub mod x;` from `src/lib.rs`).
fn load_dir(dir: &Path, limits: Limits) -> Result<Crate, MigrateError> {
    let io = |p: &Path, e: std::io::Error| {
        MigrateError::new(ErrorKind::Io, None, format!("{}: {e}", p.display()))
    };
    let manifest = dir.join("Cargo.toml");
    let name = match fs::read_to_string(&manifest) {
        Ok(text) => package_name(&text).ok_or_else(|| {
            MigrateError::new(ErrorKind::Syntax, None, "Cargo.toml has no [package] name")
        })?,
        Err(e) => return Err(io(&manifest, e)),
    };
    let mut modules = vec![];
    let mut notes = vec![];
    let mut total = 0usize;
    let mut files = 0usize;
    // (file, directory for child modules)
    let mut queue: Vec<(PathBuf, PathBuf, String)> = vec![(
        dir.join("src").join("lib.rs"),
        dir.join("src"),
        "crate".into(),
    )];
    while let Some((file, child_dir, _)) = queue.pop() {
        #[cfg(feature = "vesper-port")]
        let files_exceeded = {
            let mut c = [files as u64];
            let res = crate::binding::migrate_bump_exceeds_budget(&mut c, limits.files as u64);
            files = c[0] as usize;
            res
        };
        #[cfg(not(feature = "vesper-port"))]
        let files_exceeded = {
            files += 1;
            crate::exceeds_budget(files as u64, limits.files as u64)
        };
        if files_exceeded {
            return Err(MigrateError::new(
                ErrorKind::Limit,
                None,
                "crate file budget exceeded",
            ));
        }
        let meta = fs::metadata(&file).map_err(|e| io(&file, e))?;
        if crate::exceeds_budget(meta.len(), limits.source_bytes as u64) {
            return Err(MigrateError::new(
                ErrorKind::Limit,
                None,
                format!("{}: source byte budget exceeded", file.display()),
            ));
        }
        let source = fs::read_to_string(&file).map_err(|e| io(&file, e))?;
        #[cfg(feature = "vesper-port")]
        {
            total = crate::binding::migrate_saturating_add_u64(total as u64, source.len() as u64)
                as usize;
        }
        #[cfg(not(feature = "vesper-port"))]
        {
            total = total.saturating_add(source.len());
        }
        if crate::exceeds_budget(total as u64, limits.total_bytes as u64) {
            return Err(MigrateError::new(
                ErrorKind::Limit,
                None,
                "crate byte budget exceeded",
            ));
        }
        let parsed = parse_file(&file, &source, limits)?;
        let mut items = vec![];
        collect_items(
            parsed.items,
            &child_dir,
            &mut items,
            &mut queue,
            &mut modules,
            true,
            &mut notes,
        )?;
        modules.push(ModuleItems { items });
    }
    Ok(Crate {
        name,
        modules,
        notes,
    })
}

fn collect_items(
    items: Vec<Item>,
    child_dir: &Path,
    out: &mut Vec<Item>,
    queue: &mut Vec<(PathBuf, PathBuf, String)>,
    modules: &mut Vec<ModuleItems>,
    resolve: bool,
    notes: &mut Vec<Refusal>,
) -> Result<(), MigrateError> {
    for item in items {
        let (is_pub_mod, has_path, is_cond, has_inline, flat_path, mod_name) = match &item {
            Item::Mod(m) if is_pub(&m.vis) => {
                let name = m.ident.to_string();
                let flat = child_dir.join(format!("{name}.rs"));
                (
                    true,
                    has_attr(&m.attrs, "path"),
                    conditional(&m.attrs),
                    m.content.is_some(),
                    Some(flat),
                    name,
                )
            }
            _ => (false, false, false, false, None, String::new()),
        };
        let flat_is_file = flat_path.as_ref().is_some_and(|f| f.is_file());
        #[cfg(feature = "vesper-port")]
        let mod_action = crate::binding::migrate_rust_mod_action(
            is_pub_mod,
            has_path,
            is_cond,
            has_inline,
            resolve,
            flat_is_file,
        );
        #[cfg(not(feature = "vesper-port"))]
        let mod_action = if !is_pub_mod {
            0u8
        } else if has_path {
            1
        } else if is_cond {
            2
        } else if has_inline {
            3
        } else if !resolve || flat_is_file {
            4
        } else {
            5
        };
        match mod_action {
            1 => {
                notes.push(Refusal::new(
                    format!("mod {mod_name}"),
                    RefusalReason::UnsupportedItem,
                    "`#[path]` modules are not followed",
                ));
            }
            2 => {
                notes.push(cfg_refusal(format!("mod {mod_name}")));
            }
            3 => {
                let Item::Mod(m) = item else {
                    unreachable!();
                };
                let Some((_, inner)) = m.content else {
                    unreachable!();
                };
                let mut sub = vec![];
                collect_items(
                    inner,
                    &child_dir.join(&mod_name),
                    &mut sub,
                    queue,
                    modules,
                    resolve,
                    notes,
                )?;
                modules.push(ModuleItems { items: sub });
            }
            4 => {
                queue.push((
                    flat_path.expect("action 4 has flat path"),
                    child_dir.join(&mod_name),
                    mod_name,
                ));
            }
            5 => {
                let nested = child_dir.join(&mod_name).join("mod.rs");
                queue.push((nested, child_dir.join(&mod_name), mod_name));
            }
            _ => out.push(item),
        }
    }
    Ok(())
}

#[cfg(feature = "vesper-port")]
fn package_name(manifest: &str) -> Option<String> {
    let mut out = vec![0u8; manifest.len()];
    let len = crate::binding::migrate_package_name(manifest.as_bytes(), &mut out) as usize;
    if len == 0 {
        return None;
    }
    out.truncate(len);
    String::from_utf8(out).ok()
}

#[cfg(not(feature = "vesper-port"))]
fn package_name(manifest: &str) -> Option<String> {
    let mut in_package = false;
    for line in manifest.lines() {
        let l = line.trim();
        if l.starts_with('[') {
            in_package = l == "[package]";
            continue;
        }
        if in_package && let Some(rest) = l.strip_prefix("name") {
            {
                let v = rest
                    .trim_start()
                    .strip_prefix('=')?
                    .trim()
                    .trim_matches('"');
                if !v.is_empty()
                    && v.bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
                {
                    return Some(v.replace('-', "_"));
                }
                return None;
            }
        }
    }
    None
}

/// Analyse a crate directory containing `Cargo.toml` and `src/lib.rs`.
pub fn analyze_crate_dir(dir: &Path, limits: Limits) -> Result<Migration, MigrateError> {
    let krate = load_dir(dir, limits)?;
    analyze(krate, limits)
}

/// Analyse a single Rust source file as the root of crate `crate_name`.
/// Out-of-line `pub mod x;` declarations are refused (use
/// [`analyze_crate_dir`] to follow them).
pub fn analyze_source(
    crate_name: &str,
    source: &str,
    limits: Limits,
) -> Result<Migration, MigrateError> {
    let parsed = parse_file(Path::new("<source>"), source, limits)?;
    let mut items = vec![];
    let mut modules = vec![];
    let mut queue = vec![];
    let mut notes = vec![];
    collect_items(
        parsed.items,
        Path::new(""),
        &mut items,
        &mut queue,
        &mut modules,
        false,
        &mut notes,
    )?;
    let mut krate = Crate {
        name: crate_name.to_owned(),
        modules,
        notes,
    };
    krate.modules.push(ModuleItems { items });
    let mut m = analyze(krate, limits)?;
    for (_, _, name) in queue {
        m.refusals.push(Refusal::new(
            format!("mod {name}"),
            RefusalReason::UnsupportedItem,
            "out-of-line module not followed from a single source; analyse the crate directory",
        ));
    }
    m.refusals.sort();
    Ok(m)
}

struct Analyzer {
    structs: BTreeMap<String, syn::ItemStruct>,
    enums: BTreeMap<String, syn::ItemEnum>,
    aliases: BTreeMap<String, Type>,
    /// Types refused entirely; anything mentioning them is refused too.
    refused: BTreeMap<String, Why>,
    enum_carriers: BTreeMap<String, Result<Scalar, Refusal>>,
}

impl Analyzer {
    /// Resolve the outer reference through the same non-generic alias forms
    /// supported by `rty`. Bounded lifetimes are conservatively treated as
    /// potentially static, including chains of lifetime bounds.
    fn reference_may_be_retained(
        &self,
        ty: &Type,
        bounded: &BTreeSet<String>,
        depth: usize,
    ) -> bool {
        let (ty_kind, elem, lt_static_or_bounded, is_local_path, alias) = match ty {
            Type::Paren(p) => (1u8, Some(&*p.elem), false, false, None),
            Type::Group(g) => (1u8, Some(&*g.elem), false, false, None),
            Type::Reference(r) => (
                2u8,
                None,
                r.lifetime.as_ref().is_some_and(|l| {
                    let lname = l.ident.to_string();
                    let in_bounded = bounded.contains(&lname);
                    #[cfg(feature = "vesper-port")]
                    {
                        crate::binding::migrate_rust_lifetime_may_retain(
                            lname.as_bytes(),
                            in_bounded,
                        )
                    }
                    #[cfg(not(feature = "vesper-port"))]
                    {
                        lname == "static" || in_bounded
                    }
                }),
                false,
                None,
            ),
            Type::Path(p) if p.qself.is_none() => {
                #[cfg(feature = "vesper-port")]
                let local = {
                    let first = p
                        .path
                        .segments
                        .first()
                        .map(|s| s.ident.to_string())
                        .unwrap_or_default();
                    crate::binding::migrate_rust_is_local_path(
                        p.path.segments.len() as u64,
                        first.as_bytes(),
                    )
                };
                #[cfg(not(feature = "vesper-port"))]
                let local = p.path.segments.len() == 1
                    || p.path.segments.first().is_some_and(|s| {
                        s.ident == "crate" || s.ident == "self" || s.ident == "super"
                    });
                let found = p
                    .path
                    .segments
                    .last()
                    .and_then(|segment| self.aliases.get(&segment.ident.to_string()));
                (3u8, None, false, local, found)
            }
            _ => (0u8, None, false, false, None),
        };
        #[cfg(feature = "vesper-port")]
        let step = crate::binding::migrate_rust_ref_retention_step(
            depth,
            ty_kind,
            lt_static_or_bounded,
            is_local_path,
            alias.is_some(),
        );
        #[cfg(not(feature = "vesper-port"))]
        let step = if depth > 32 {
            1u8
        } else {
            match ty_kind {
                1 => 2,
                2 => u8::from(lt_static_or_bounded),
                3 if is_local_path && alias.is_some() => 3,
                _ => 0,
            }
        };
        match step {
            1 => true,
            2 => self.reference_may_be_retained(elem.expect("step 2 has elem"), bounded, depth + 1),
            3 => {
                self.reference_may_be_retained(alias.expect("step 3 has alias"), bounded, depth + 1)
            }
            _ => false,
        }
    }

    fn rty(&self, ty: &Type, self_ty: Option<&str>, depth: usize) -> Result<RTy, Why> {
        let type_kind = match ty {
            Type::ImplTrait(_) | Type::TraitObject(_) => 1u8,
            Type::BareFn(_) => 2u8,
            _ => 0u8,
        };
        #[cfg(feature = "vesper-port")]
        let gate = crate::binding::migrate_rust_rty_gate(depth, type_kind);
        #[cfg(not(feature = "vesper-port"))]
        let gate = if depth > 32 {
            1u8
        } else if type_kind == 1 {
            2u8
        } else if type_kind == 2 {
            3u8
        } else {
            0u8
        };
        match gate {
            1 => {
                return Err((
                    RefusalReason::UnsupportedType,
                    "type nesting too deep".into(),
                ));
            }
            2 => {
                return Err((
                    RefusalReason::Generic,
                    "`impl Trait`/`dyn Trait` has no concrete layout".into(),
                ));
            }
            3 => {
                return Err((
                    RefusalReason::FunctionPointer,
                    "function pointers are unsupported".into(),
                ));
            }
            _ => {}
        }
        Ok(match ty {
            Type::Paren(p) => self.rty(&p.elem, self_ty, depth + 1)?,
            Type::Group(g) => self.rty(&g.elem, self_ty, depth + 1)?,
            Type::Tuple(t) if t.elems.is_empty() => RTy::Unit,
            Type::Tuple(t) => RTy::Tuple(
                t.elems
                    .iter()
                    .map(|e| self.rty(e, self_ty, depth + 1))
                    .collect::<Result<_, _>>()?,
            ),
            Type::Reference(r) => {
                #[cfg(feature = "vesper-port")]
                let non_static_lt = r.lifetime.as_ref().filter(|lt| {
                    let lname = lt.ident.to_string();
                    !crate::binding::migrate_rust_lifetime_may_retain(lname.as_bytes(), false)
                });
                #[cfg(not(feature = "vesper-port"))]
                let non_static_lt = r.lifetime.as_ref().filter(|lt| lt.ident != "static");
                let elem_mentions = non_static_lt
                    .is_some_and(|lt| mentions_lifetime(&r.elem, &lt.ident.to_string()));
                #[cfg(feature = "vesper-port")]
                let pre_status = crate::binding::migrate_rust_ref_check(
                    non_static_lt.is_some(),
                    elem_mentions,
                    false,
                );
                #[cfg(not(feature = "vesper-port"))]
                let pre_status = if non_static_lt.is_some() && elem_mentions {
                    1u8
                } else {
                    0
                };
                if pre_status == 1 {
                    let lt = non_static_lt.expect("status 1 requires non_static_lt");
                    return Err((
                        RefusalReason::SelfReferentialLifetime,
                        format!(
                            "`&'{}` borrows a referent that is itself parameterized by `'{}`",
                            lt.ident, lt.ident
                        ),
                    ));
                }
                let inner = self.rty(&r.elem, self_ty, depth + 1)?;
                #[cfg(feature = "vesper-port")]
                let post_status =
                    crate::binding::migrate_rust_ref_check(false, false, inner.contains_borrow());
                #[cfg(not(feature = "vesper-port"))]
                let post_status = if inner.contains_borrow() { 2u8 } else { 0 };
                if post_status == 2 {
                    return Err((
                        RefusalReason::BorrowingType,
                        "a borrow of a borrow cannot be made lifetime-free".into(),
                    ));
                }
                RTy::Ref {
                    mutable: r.mutability.is_some(),
                    inner: Box::new(inner),
                }
            }
            Type::Ptr(p) => RTy::Raw {
                mutable: p.mutability.is_some(),
                inner: Box::new(self.rty(&p.elem, self_ty, depth + 1)?),
            },
            Type::Slice(s) => RTy::Slice(Box::new(self.rty(&s.elem, self_ty, depth + 1)?)),
            Type::Array(a) => {
                #[cfg(feature = "vesper-port")]
                let len = {
                    let (is_lit_int, digits) = match &a.len {
                        Expr::Lit(l) => match &l.lit {
                            syn::Lit::Int(i) => (true, i.base10_digits()),
                            _ => (false, ""),
                        },
                        _ => (false, ""),
                    };
                    let mut out = [0u64; 1];
                    crate::binding::migrate_rust_parse_array_len(
                        is_lit_int,
                        digits.as_bytes(),
                        &mut out,
                    )
                    .then_some(out[0])
                };
                #[cfg(not(feature = "vesper-port"))]
                let len = match &a.len {
                    Expr::Lit(l) => match &l.lit {
                        syn::Lit::Int(i) => i.base10_parse::<u64>().ok(),
                        _ => None,
                    },
                    _ => None,
                };
                let len = len.ok_or((
                    RefusalReason::UnsupportedType,
                    "array length is not an integer literal".into(),
                ))?;
                RTy::Array(Box::new(self.rty(&a.elem, self_ty, depth + 1)?), len)
            }
            Type::Path(p) if p.qself.is_none() => {
                let seg = p
                    .path
                    .segments
                    .last()
                    .ok_or((RefusalReason::UnsupportedType, "empty path".into()))?;
                let name = seg.ident.to_string();
                let mut args = vec![];
                if let PathArguments::AngleBracketed(a) = &seg.arguments {
                    for g in &a.args {
                        let (arg_kind, ty_arg) = match g {
                            GenericArgument::Type(t) => (0u8, Some(t)),
                            GenericArgument::Lifetime(_) => (1u8, None),
                            _ => (2u8, None),
                        };
                        #[cfg(feature = "vesper-port")]
                        let arg_status = crate::binding::migrate_rust_generic_arg_kind(arg_kind);
                        #[cfg(not(feature = "vesper-port"))]
                        let arg_status = arg_kind;
                        match arg_status {
                            0 => args.push(self.rty(
                                ty_arg.expect("status 0 requires GenericArgument::Type"),
                                self_ty,
                                depth + 1,
                            )?),
                            1 => {
                                return Err((
                                    RefusalReason::BorrowingType,
                                    format!("`{name}` carries a lifetime, so it stores borrows"),
                                ));
                            }
                            _ => {
                                return Err((
                                    RefusalReason::Generic,
                                    format!("unsupported generic argument on `{name}`"),
                                ));
                            }
                        }
                    }
                } else if !matches!(seg.arguments, PathArguments::None) {
                    #[cfg(feature = "vesper-port")]
                    let arg_gate = crate::binding::migrate_rust_rty_gate(depth, 3);
                    #[cfg(not(feature = "vesper-port"))]
                    let arg_gate = 4u8;
                    if arg_gate == 4 {
                        return Err((
                            RefusalReason::FunctionPointer,
                            format!("`{name}(..)` closure trait types are unsupported"),
                        ));
                    }
                }
                #[cfg(feature = "vesper-port")]
                let path_tag = crate::binding::migrate_rust_path_type_tag(name.as_bytes());
                #[cfg(not(feature = "vesper-port"))]
                let path_tag = {
                    if INTERIOR.contains(&name.as_str()) || name.starts_with("Atomic") {
                        0u8
                    } else {
                        match name.as_str() {
                            "u8" => 1,
                            "i8" => 2,
                            "u16" => 3,
                            "i16" => 4,
                            "u32" => 5,
                            "i32" => 6,
                            "u64" => 7,
                            "i64" => 8,
                            "usize" => 9,
                            "bool" => 10,
                            "str" => 11,
                            "isize" => 12,
                            "u128" | "i128" | "char" => 13,
                            "f32" | "f64" => 14,
                            "String" => 15,
                            "Vec" | "Option" | "Box" => 16,
                            "Result" => 17,
                            "Self" => 18,
                            _ => 19,
                        }
                    }
                };
                let args_contain_borrow = args.iter().any(RTy::contains_borrow);
                #[cfg(feature = "vesper-port")]
                let arity_status = crate::binding::migrate_rust_path_arity_check(
                    path_tag,
                    args.len() as u64,
                    args_contain_borrow,
                    self_ty.is_some(),
                );
                #[cfg(not(feature = "vesper-port"))]
                let arity_status = if args_contain_borrow {
                    1u8
                } else if (1..=9).contains(&path_tag) && !args.is_empty() {
                    2
                } else if (path_tag == 15 && !args.is_empty())
                    || (path_tag == 16 && args.len() != 1)
                    || (path_tag == 17 && args.len() != 2)
                {
                    4
                } else if path_tag == 18 && self_ty.is_none() {
                    3
                } else {
                    0
                };
                match arity_status {
                    1 => {
                        return Err((
                            RefusalReason::BorrowingType,
                            format!("`{name}` holds a borrow"),
                        ));
                    }
                    2 => {
                        return Err((RefusalReason::UnsupportedType, "generic scalar".to_string()));
                    }
                    3 => {
                        return Err((
                            RefusalReason::UnsupportedType,
                            "`Self` outside an impl".into(),
                        ));
                    }
                    _ => {}
                }
                let effective_tag = if arity_status == 4 { 19 } else { path_tag };
                match effective_tag {
                    0 => {
                        return Err((
                            RefusalReason::InteriorMutability,
                            format!("`{name}` permits mutation through a shared reference"),
                        ));
                    }
                    1 => RTy::Scalar(Scalar::U8),
                    2 => RTy::Scalar(Scalar::I8),
                    3 => RTy::Scalar(Scalar::U16),
                    4 => RTy::Scalar(Scalar::I16),
                    5 => RTy::Scalar(Scalar::U32),
                    6 => RTy::Scalar(Scalar::I32),
                    7 => RTy::Scalar(Scalar::U64),
                    8 => RTy::Scalar(Scalar::I64),
                    9 => RTy::Scalar(Scalar::Usize),
                    10 => RTy::Bool,
                    11 => RTy::Str,
                    12 => RTy::Prim("isize".into(), RefusalReason::PlatformDependentWidth),
                    13 => RTy::Prim(name.clone(), RefusalReason::UnsupportedType),
                    14 => RTy::Prim(name.clone(), RefusalReason::Floating),
                    15 => RTy::Std("String".into(), vec![]),
                    16 | 17 => RTy::Std(name.clone(), args),
                    18 => RTy::Named(self_ty.expect("arity_status checked self_ty").to_owned()),
                    _ => {
                        #[cfg(feature = "vesper-port")]
                        let is_local_path = {
                            let first = p
                                .path
                                .segments
                                .first()
                                .map(|s| s.ident.to_string())
                                .unwrap_or_default();
                            crate::binding::migrate_rust_is_local_path(
                                p.path.segments.len() as u64,
                                first.as_bytes(),
                            )
                        };
                        #[cfg(not(feature = "vesper-port"))]
                        let is_local_path = p.path.segments.len() == 1
                            || p.path.segments.first().is_some_and(|s| {
                                s.ident == "crate" || s.ident == "self" || s.ident == "super"
                            });
                        let is_refused = self.refused.contains_key(&name);
                        let is_alias = self.aliases.contains_key(&name);
                        let is_known_item =
                            self.structs.contains_key(&name) || self.enums.contains_key(&name);
                        let has_args = !args.is_empty();
                        #[cfg(feature = "vesper-port")]
                        let path_action = crate::binding::migrate_rust_local_path_action(
                            is_local_path,
                            is_refused,
                            is_alias,
                            is_known_item,
                            has_args,
                        );
                        #[cfg(not(feature = "vesper-port"))]
                        let path_action = if !is_local_path {
                            0u8
                        } else if is_refused {
                            1
                        } else if is_alias {
                            2
                        } else if is_known_item {
                            if has_args { 3 } else { 4 }
                        } else {
                            5
                        };
                        match path_action {
                            0 => {
                                return Err((
                                    RefusalReason::UnsupportedType,
                                    format!(
                                        "unsupported external type `{}`",
                                        quote::ToTokens::to_token_stream(&p.path)
                                    ),
                                ));
                            }
                            1 => {
                                let (r, d) = &self.refused[&name];
                                return Err((*r, format!("uses `{name}`, which was refused: {d}")));
                            }
                            2 => {
                                let t = self.aliases[&name].clone();
                                return self.rty(&t, self_ty, depth + 1);
                            }
                            3 => {
                                return Err((
                                    RefusalReason::Generic,
                                    format!("generic use of `{name}`"),
                                ));
                            }
                            4 => RTy::Named(name),
                            _ => {
                                return Err((
                                    RefusalReason::UnsupportedType,
                                    format!(
                                        "unknown type `{name}` (not a public crate item or supported std type)"
                                    ),
                                ));
                            }
                        }
                    }
                }
            }
            _ => {
                return Err((
                    RefusalReason::UnsupportedType,
                    "unsupported type form".into(),
                ));
            }
        })
    }
}

fn mentions_lifetime(ty: &Type, name: &str) -> bool {
    struct V<'a>(&'a str, bool);
    impl<'ast> Visit<'ast> for V<'_> {
        fn visit_lifetime(&mut self, l: &'ast syn::Lifetime) {
            if l.ident == self.0 {
                self.1 = true;
            }
        }
    }
    let mut v = V(name, false);
    v.visit_type(ty);
    v.1
}

fn tokens_mention(ts: &TokenStream, name: &str) -> bool {
    ts.clone().into_iter().any(|t| match t {
        TokenTree::Ident(i) => i == name,
        TokenTree::Group(g) => tokens_mention(&g.stream(), name),
        _ => false,
    })
}

/// Field path of `name.a.b` (looking through parens, derefs and indexing).
fn field_path(e: &Expr, name: &str) -> Option<String> {
    match e {
        Expr::Paren(p) => field_path(&p.expr, name),
        Expr::Index(i) => field_path(&i.expr, name),
        Expr::Field(f) => {
            let member = match &f.member {
                Member::Named(i) => i.to_string(),
                Member::Unnamed(i) => i.index.to_string(),
            };
            if is_name(&f.base, name) {
                Some(member)
            } else {
                field_path(&f.base, name).map(|p| format!("{p}.{member}"))
            }
        }
        _ => None,
    }
}

fn is_name(e: &Expr, name: &str) -> bool {
    match e {
        Expr::Path(p) => p.qself.is_none() && p.path.is_ident(name),
        Expr::Paren(p) => is_name(&p.expr, name),
        Expr::Unary(u) if matches!(u.op, syn::UnOp::Deref(_)) => is_name(&u.expr, name),
        _ => false,
    }
}

struct Scan<'a> {
    name: &'a str,
    unique: bool,
    reads: BTreeSet<String>,
    writes: BTreeSet<String>,
    whole: bool,
}

fn compound(op: &BinOp) -> bool {
    matches!(
        op,
        BinOp::AddAssign(_)
            | BinOp::SubAssign(_)
            | BinOp::MulAssign(_)
            | BinOp::DivAssign(_)
            | BinOp::RemAssign(_)
            | BinOp::BitXorAssign(_)
            | BinOp::BitAndAssign(_)
            | BinOp::BitOrAssign(_)
            | BinOp::ShlAssign(_)
            | BinOp::ShrAssign(_)
    )
}

impl<'ast> Visit<'ast> for Scan<'_> {
    fn visit_expr(&mut self, e: &'ast Expr) {
        let (expr_kind, place_expr, right_expr, args, is_compound_binop, is_ref_mut) = match e {
            Expr::Assign(a) => (1u8, Some(&*a.left), Some(&*a.right), None, false, false),
            Expr::Binary(b) => (
                2u8,
                Some(&*b.left),
                Some(&*b.right),
                None,
                compound(&b.op),
                false,
            ),
            Expr::Reference(r) => (
                3u8,
                Some(&*r.expr),
                None,
                None,
                false,
                r.mutability.is_some(),
            ),
            Expr::MethodCall(m) => (4u8, Some(&*m.receiver), None, Some(&m.args), false, false),
            Expr::Field(_) => (5u8, Some(e), None, None, false, false),
            Expr::Path(_) if is_name(e, self.name) => (6u8, None, None, None, false, false),
            _ => (0u8, None, None, None, false, false),
        };
        #[cfg(feature = "vesper-port")]
        let action = crate::binding::migrate_rust_scan_action(
            expr_kind,
            is_compound_binop,
            is_ref_mut,
            self.unique,
        );
        #[cfg(not(feature = "vesper-port"))]
        let action = match expr_kind {
            1 => 2u8,
            2 => {
                if is_compound_binop {
                    2u8
                } else {
                    0u8
                }
            }
            3 => {
                if is_ref_mut {
                    2u8
                } else {
                    1u8
                }
            }
            4 => {
                if self.unique {
                    2u8
                } else {
                    1u8
                }
            }
            5 => 1u8,
            6 => 3u8,
            _ => 0u8,
        };
        match action {
            3 => {
                self.whole = true;
                return;
            }
            1 | 2 => {
                if let Some(target) = place_expr
                    && let Some(p) = field_path(target, self.name)
                {
                    if action == 2 {
                        self.writes.insert(p);
                    } else {
                        self.reads.insert(p);
                    }
                    self.visit_place_indices(target);
                    if let Some(rhs) = right_expr {
                        self.visit_expr(rhs);
                    }
                    if let Some(method_args) = args {
                        for a in method_args {
                            self.visit_expr(a);
                        }
                    }
                    return;
                }
            }
            _ => {}
        }
        syn::visit::visit_expr(self, e);
    }
    fn visit_macro(&mut self, m: &'ast syn::Macro) {
        if tokens_mention(&m.tokens, self.name) {
            self.whole = true;
        }
    }
    fn visit_pat_ident(&mut self, p: &'ast syn::PatIdent) {
        if p.ident == self.name {
            self.whole = true;
        }
        syn::visit::visit_pat_ident(self, p);
    }
    fn visit_item(&mut self, _: &'ast Item) {}
}

impl Scan<'_> {
    /// Visit the index expressions inside a projected place
    /// (`s.items[s.cursor].x`): they are evaluated, so their accesses count.
    fn visit_place_indices(&mut self, e: &Expr) {
        match e {
            Expr::Paren(p) => self.visit_place_indices(&p.expr),
            Expr::Unary(u) => self.visit_place_indices(&u.expr),
            Expr::Field(f) => self.visit_place_indices(&f.base),
            Expr::Index(i) => {
                self.visit_place_indices(&i.expr);
                self.visit_expr(&i.index);
            }
            _ => {}
        }
    }
}

struct PtrAnnotation {
    access: PointerAccess,
    len: Option<String>,
    /// `nullable`: the pointer may be null (`Option[...]` in `.vsys`).
    nullable: bool,
}

#[cfg(feature = "vesper-port")]
fn annotations(
    attrs: &[Attribute],
    item: &str,
) -> Result<BTreeMap<String, PtrAnnotation>, Refusal> {
    let mut out = BTreeMap::new();
    for line in doc_lines(attrs) {
        let mut spans = [0u64; 6];
        let status = crate::binding::migrate_parse_annotation_line(line.as_bytes(), &mut spans);
        if status == 0 {
            continue;
        }
        let bad = || {
            Refusal::new(
                item,
                RefusalReason::BadAnnotation,
                format!(
                    "expected `vesper-migrate: <param> in|out|inout [len <param>] [nullable]`, got `{}`",
                    line.trim()
                ),
            )
        };
        if status != 2 {
            return Err(bad());
        }
        let p_s = spans[0] as usize;
        let p_l = spans[1] as usize;
        let param = &line[p_s..p_s + p_l];
        let access = match spans[2] {
            1 => PointerAccess::In,
            2 => PointerAccess::Out,
            3 => PointerAccess::Inout,
            _ => return Err(bad()),
        };
        let nullable = spans[3] != 0;
        let len = if spans[5] > 0 {
            let l_s = spans[4] as usize;
            let l_l = spans[5] as usize;
            Some(line[l_s..l_s + l_l].to_string())
        } else {
            None
        };
        if out
            .insert(
                param.to_string(),
                PtrAnnotation {
                    access,
                    len,
                    nullable,
                },
            )
            .is_some()
        {
            return Err(bad());
        }
    }
    Ok(out)
}

#[cfg(not(feature = "vesper-port"))]
fn annotations(
    attrs: &[Attribute],
    item: &str,
) -> Result<BTreeMap<String, PtrAnnotation>, Refusal> {
    let mut out = BTreeMap::new();
    for line in doc_lines(attrs) {
        let Some(rest) = line.trim().strip_prefix("vesper-migrate:") else {
            continue;
        };
        let words: Vec<&str> = rest.split_whitespace().collect();
        let bad = || {
            Refusal::new(
                item,
                RefusalReason::BadAnnotation,
                format!(
                    "expected `vesper-migrate: <param> in|out|inout [len <param>] [nullable]`, got `{}`",
                    line.trim()
                ),
            )
        };
        let (words, nullable) = match words.split_last() {
            Some((&"nullable", rest)) => (rest, true),
            _ => (words.as_slice(), false),
        };
        let (param, access, len) = match words {
            [p, a] => (p, a, None),
            [p, a, "len", l] => (p, a, Some(l.to_string())),
            _ => return Err(bad()),
        };
        let access = match *access {
            "in" => PointerAccess::In,
            "out" => PointerAccess::Out,
            "inout" => PointerAccess::Inout,
            _ => return Err(bad()),
        };
        if access == PointerAccess::Out && len.is_some() {
            // An out slice would expose uninitialized elements.
            return Err(bad());
        }
        if out
            .insert(
                param.to_string(),
                PtrAnnotation {
                    access,
                    len,
                    nullable,
                },
            )
            .is_some()
        {
            return Err(bad());
        }
    }
    Ok(out)
}

struct RawParam {
    name: String,
    ty: RTy,
    receiver: bool,
    /// A borrow the callee may retain, so it cannot be declared `nocapture`.
    static_ref: bool,
}

impl Analyzer {
    #[allow(clippy::too_many_arguments)]
    fn lift_fn(
        &self,
        display: &str,
        sig: &Signature,
        attrs: &[Attribute],
        body: Option<&syn::Block>,
        self_ty: Option<&str>,
        c_abi: Result<(), Refusal>,
        limits: Limits,
    ) -> Result<LiftedFunction, Refusal> {
        let item = format!("fn {display}");
        let refuse = |(r, d): Why| Refusal::new(&item, r, d);
        #[cfg(feature = "vesper-port")]
        let sig_status = crate::binding::migrate_rust_fn_sig_check(
            sig.asyncness.is_some(),
            sig.variadic.is_some(),
            sig.generics
                .params
                .iter()
                .any(|g| !matches!(g, syn::GenericParam::Lifetime(_))),
            sig.generics.where_clause.is_some(),
            sig.inputs.len() as u64,
            limits.parameters as u64,
        );
        #[cfg(not(feature = "vesper-port"))]
        let sig_status = if sig.asyncness.is_some() {
            1u8
        } else if sig.variadic.is_some() {
            2
        } else if sig
            .generics
            .params
            .iter()
            .any(|g| !matches!(g, syn::GenericParam::Lifetime(_)))
            || sig.generics.where_clause.is_some()
        {
            3
        } else if sig.inputs.len() > limits.parameters {
            4
        } else {
            0
        };
        match sig_status {
            0 => {}
            1 => {
                return Err(refuse((
                    RefusalReason::UnsupportedItem,
                    "async functions return opaque futures".into(),
                )));
            }
            2 => {
                return Err(refuse((
                    RefusalReason::Variadic,
                    "variadic function".into(),
                )));
            }
            3 => {
                return Err(refuse((
                    RefusalReason::Generic,
                    "type and const generics are not lifted".into(),
                )));
            }
            _ => {
                return Err(refuse((
                    RefusalReason::UnsupportedItem,
                    "parameter budget exceeded".into(),
                )));
            }
        }
        let bounded_lifetimes: BTreeSet<String> = sig
            .generics
            .lifetimes()
            .filter(|lifetime| !lifetime.bounds.is_empty())
            .map(|lifetime| lifetime.lifetime.ident.to_string())
            .collect();
        let notes = annotations(attrs, &item)?;
        let mut raw = vec![];
        for input in &sig.inputs {
            match input {
                FnArg::Receiver(r) => {
                    #[cfg(feature = "vesper-port")]
                    let recv_status = crate::binding::migrate_rust_receiver_check(
                        self_ty.is_some(),
                        r.colon_token.is_some(),
                    );
                    #[cfg(not(feature = "vesper-port"))]
                    let recv_status = if self_ty.is_none() {
                        1u8
                    } else if r.colon_token.is_some() {
                        2
                    } else {
                        0
                    };
                    let st = match recv_status {
                        0 => self_ty.expect("status 0 has self_ty"),
                        1 => {
                            return Err(refuse((
                                RefusalReason::UnsupportedItem,
                                "receiver outside impl".into(),
                            )));
                        }
                        _ => {
                            return Err(refuse((
                                RefusalReason::UnsupportedType,
                                "typed `self` receivers are not lifted".into(),
                            )));
                        }
                    };
                    let base = RTy::Named(st.to_owned());
                    let ty = match &r.reference {
                        Some(_) => RTy::Ref {
                            mutable: r.mutability.is_some(),
                            inner: Box::new(base),
                        },
                        None => base,
                    };
                    let static_ref = r
                        .reference
                        .as_ref()
                        .and_then(|(_, l)| l.as_ref())
                        .is_some_and(|l| {
                            let lname = l.ident.to_string();
                            let in_bounded = bounded_lifetimes.contains(&lname);
                            #[cfg(feature = "vesper-port")]
                            {
                                crate::binding::migrate_rust_lifetime_may_retain(
                                    lname.as_bytes(),
                                    in_bounded,
                                )
                            }
                            #[cfg(not(feature = "vesper-port"))]
                            {
                                lname == "static" || in_bounded
                            }
                        });
                    raw.push(RawParam {
                        name: "self".into(),
                        ty,
                        receiver: true,
                        static_ref,
                    });
                }
                FnArg::Typed(t) => {
                    #[cfg(feature = "vesper-port")]
                    let pat_status = match &*t.pat {
                        Pat::Ident(pi) => crate::binding::migrate_rust_pat_check(
                            true,
                            pi.by_ref.is_some(),
                            pi.subpat.is_some(),
                        ),
                        _ => crate::binding::migrate_rust_pat_check(false, false, false),
                    };
                    #[cfg(not(feature = "vesper-port"))]
                    let pat_status = match &*t.pat {
                        Pat::Ident(pi) if pi.by_ref.is_some() || pi.subpat.is_some() => 2u8,
                        Pat::Ident(_) => 0,
                        _ => 1,
                    };
                    let pi = match pat_status {
                        0 => {
                            let Pat::Ident(pi) = &*t.pat else {
                                unreachable!("status 0 requires Pat::Ident");
                            };
                            pi
                        }
                        1 => {
                            return Err(refuse((
                                RefusalReason::UnsupportedItem,
                                "destructuring parameters are not lifted".into(),
                            )));
                        }
                        _ => {
                            return Err(refuse((
                                RefusalReason::UnsupportedItem,
                                "binding-mode parameters are not lifted".into(),
                            )));
                        }
                    };
                    let ty = self
                        .rty(&t.ty, self_ty, 0)
                        .map_err(|(r, d)| refuse((r, format!("parameter `{}`: {d}", pi.ident))))?;
                    let static_ref = self.reference_may_be_retained(&t.ty, &bounded_lifetimes, 0);
                    raw.push(RawParam {
                        name: pi.ident.to_string(),
                        ty,
                        receiver: false,
                        static_ref,
                    });
                }
            }
        }
        for n in notes.keys() {
            let targets_raw = raw.iter().any(|p| {
                let name_matches = &p.name == n;
                let is_raw_ptr = matches!(p.ty, RTy::Raw { .. });
                #[cfg(feature = "vesper-port")]
                {
                    crate::binding::migrate_rust_note_targets_raw_ptr(name_matches, is_raw_ptr)
                }
                #[cfg(not(feature = "vesper-port"))]
                {
                    name_matches && is_raw_ptr
                }
            });
            if !targets_raw {
                return Err(refuse((
                    RefusalReason::BadAnnotation,
                    format!("annotation names `{n}`, which is not a raw-pointer parameter"),
                )));
            }
        }
        let result = match &sig.output {
            ReturnType::Default => RTy::Unit,
            ReturnType::Type(_, t) => self
                .rty(t, self_ty, 0)
                .map_err(|(r, d)| refuse((r, format!("return type: {d}"))))?,
        };
        let is_raw = matches!(result, RTy::Raw { .. });
        let has_borrow = result.contains_borrow();
        #[cfg(feature = "vesper-port")]
        let ret_status = crate::binding::migrate_rust_return_check(is_raw, has_borrow);
        #[cfg(not(feature = "vesper-port"))]
        let ret_status = if is_raw {
            1u8
        } else if has_borrow {
            2
        } else {
            0
        };
        match ret_status {
            1 => {
                return Err(refuse((
                    RefusalReason::RawPointerWithoutAnnotation,
                    "returns a raw pointer; ownership and lifetime of the pointee are unknown"
                        .into(),
                )));
            }
            2 => {
                return Err(refuse((
                    RefusalReason::ReturnedBorrow,
                    "returns a borrow; Vesper signatures are lifetime-free".into(),
                )));
            }
            _ => {}
        }
        let mut lifted = vec![];
        let mut sys_params = vec![];
        let mut sys_err: Option<Refusal> = c_abi.err();
        let sys_refuse = |why: Why, slot: &mut Option<Refusal>| {
            slot.get_or_insert_with(|| Refusal::new(format!("fn {display}: vsys"), why.0, why.1));
        };
        let mut assumptions = vec![];
        let mut raw_pointers: Vec<(String, SysParam)> = vec![];
        let mut skip_len: Option<String> = None;
        let safe = crate::synth::safe_idents(raw.iter().map(|p| p.name.as_str()));
        for (index, p) in raw.iter().enumerate() {
            if skip_len.as_deref() == Some(p.name.as_str()) {
                skip_len = None;
                continue;
            }
            #[cfg(feature = "vesper-port")]
            let use_safe = crate::binding::migrate_rust_param_use_safe_name(p.receiver);
            #[cfg(not(feature = "vesper-port"))]
            let use_safe = !p.receiver;
            let pname = if use_safe {
                safe[index].clone()
            } else {
                p.name.clone()
            };
            match &p.ty {
                RTy::Raw { mutable, inner } => {
                    #[cfg(feature = "vesper-port")]
                    let note = {
                        let note_opt = notes.get(&p.name);
                        let (has_note, note_writes, has_len, next_ok) = match note_opt {
                            Some(n) => (
                                true,
                                n.access.writes(),
                                n.len.is_some(),
                                n.len.as_ref().is_some_and(|len| {
                                    raw.get(index + 1).is_some_and(|nxt| {
                                        &nxt.name == len && nxt.ty == RTy::Scalar(Scalar::Usize)
                                    })
                                }),
                            ),
                            None => (false, false, false, false),
                        };
                        let pointee_kind = match &**inner {
                            RTy::Scalar(_) => 0u8,
                            RTy::Named(n) if self.structs.contains_key(n) => 1,
                            _ => 2,
                        };
                        match crate::binding::migrate_rust_classify_raw_ptr(
                            has_note,
                            note_writes,
                            *mutable,
                            pointee_kind,
                            has_len,
                            next_ok,
                        ) {
                            0 | 1 => note_opt.expect("class 0/1 has note"),
                            2 => {
                                return Err(refuse((
                                    RefusalReason::RawPointerWithoutAnnotation,
                                    format!(
                                        "parameter `{}` is a raw pointer; add `/// vesper-migrate: {} in|inout [len <param>]`",
                                        p.name, p.name
                                    ),
                                )));
                            }
                            3 => {
                                let n = note_opt.expect("class 3 has note");
                                return Err(refuse((
                                    RefusalReason::BadAnnotation,
                                    format!(
                                        "`{}` is `*const` but annotated {}",
                                        p.name,
                                        n.access.keyword()
                                    ),
                                )));
                            }
                            4 => {
                                return Err(refuse((
                                    RefusalReason::OpaquePointer,
                                    format!(
                                        "annotated raw pointer `{}` must point to a fixed-width integer or a crate struct",
                                        p.name
                                    ),
                                )));
                            }
                            _ => {
                                let n = note_opt.expect("class 5 has note");
                                let len = n.len.as_deref().unwrap_or("");
                                return Err(refuse((
                                    RefusalReason::BadAnnotation,
                                    format!(
                                        "`len {len}` must name the `usize` parameter that immediately follows `{}`",
                                        p.name
                                    ),
                                )));
                            }
                        }
                    };
                    #[cfg(not(feature = "vesper-port"))]
                    let note = {
                        let Some(note) = notes.get(&p.name) else {
                            return Err(refuse((
                                RefusalReason::RawPointerWithoutAnnotation,
                                format!(
                                    "parameter `{}` is a raw pointer; add `/// vesper-migrate: {} in|inout [len <param>]`",
                                    p.name, p.name
                                ),
                            )));
                        };
                        if note.access.writes() && !mutable {
                            return Err(refuse((
                                RefusalReason::BadAnnotation,
                                format!(
                                    "`{}` is `*const` but annotated {}",
                                    p.name,
                                    note.access.keyword()
                                ),
                            )));
                        }
                        note
                    };
                    #[cfg(feature = "vesper-port")]
                    let mode =
                        if crate::binding::migrate_borrow_mode_id(note.access != PointerAccess::In)
                            == 1
                        {
                            Mode::In
                        } else {
                            Mode::Inout
                        };
                    #[cfg(not(feature = "vesper-port"))]
                    let mode = if note.access == PointerAccess::In {
                        Mode::In
                    } else {
                        Mode::Inout
                    };
                    let is_scalar = matches!(&**inner, RTy::Scalar(_));
                    let is_known_struct =
                        matches!(&**inner, RTy::Named(n) if self.structs.contains_key(n));
                    #[cfg(feature = "vesper-port")]
                    let pointee_kind =
                        crate::binding::migrate_rust_raw_pointee_kind(is_scalar, is_known_struct);
                    #[cfg(not(feature = "vesper-port"))]
                    let pointee_kind = if is_scalar {
                        0u8
                    } else if is_known_struct {
                        1
                    } else {
                        2
                    };
                    let pointee = match pointee_kind {
                        0 => {
                            let RTy::Scalar(e) = &**inner else {
                                unreachable!("kind 0 requires RTy::Scalar");
                            };
                            SysPointee::Scalar(*e)
                        }
                        1 => {
                            let RTy::Named(n) = &**inner else {
                                unreachable!("kind 1 requires RTy::Named");
                            };
                            SysPointee::Struct(n.clone())
                        }
                        _ => {
                            return Err(refuse((
                                RefusalReason::OpaquePointer,
                                format!(
                                    "annotated raw pointer `{}` must point to a fixed-width integer or a crate struct",
                                    p.name
                                ),
                            )));
                        }
                    };
                    match &note.len {
                        Some(len) => {
                            #[cfg(not(feature = "vesper-port"))]
                            {
                                let next = raw.get(index + 1);
                                if !next.is_some_and(|n| {
                                    &n.name == len && n.ty == RTy::Scalar(Scalar::Usize)
                                }) {
                                    return Err(refuse((
                                        RefusalReason::BadAnnotation,
                                        format!(
                                            "`len {len}` must name the `usize` parameter that immediately follows `{}`",
                                            p.name
                                        ),
                                    )));
                                }
                            }
                            skip_len = Some(len.clone());
                            assumptions.push(format!(
                                "`{}` + `{len}` form a nocapture {}slice (from annotation)",
                                p.name,
                                if note.nullable { "nullable " } else { "" }
                            ));
                            let element_ty = match &pointee {
                                SysPointee::Scalar(e) => RTy::Scalar(*e),
                                SysPointee::Struct(n) => RTy::Named(n.clone()),
                            };
                            #[cfg(feature = "vesper-port")]
                            let slice_access = if crate::binding::migrate_borrow_mode_id(
                                note.access != PointerAccess::In,
                            ) == 1
                            {
                                Access::In
                            } else {
                                Access::Inout
                            };
                            #[cfg(not(feature = "vesper-port"))]
                            let slice_access = if note.access == PointerAccess::In {
                                Access::In
                            } else {
                                Access::Inout
                            };
                            let param = SysParam::slice(pointee, slice_access, note.nullable);
                            raw_pointers.push((pname.clone(), param.clone()));
                            sys_params.push((pname.clone(), param));
                            lifted.push(LiftedParam {
                                name: pname,
                                mode,
                                footprint: None,
                                ty: {
                                    let t = RTy::Slice(Box::new(element_ty)).vesper();
                                    if note.nullable {
                                        format!("Option[{t}]")
                                    } else {
                                        t
                                    }
                                },
                            });
                        }
                        None => {
                            #[cfg(feature = "vesper-port")]
                            let null_id = crate::binding::migrate_ptr_null_note_id(!note.nullable);
                            #[cfg(not(feature = "vesper-port"))]
                            let null_id = if note.nullable { 0u8 } else { 1u8 };
                            assumptions.push(format!(
                                "`{}` is a {} nocapture {} element (from annotation)",
                                p.name,
                                if null_id == 0 { "nullable" } else { "non-null" },
                                note.access.keyword()
                            ));
                            let param = SysParam::Pointer {
                                pointee: pointee.clone(),
                                access: note.access,
                                nullable: note.nullable,
                            };
                            raw_pointers.push((pname.clone(), param.clone()));
                            sys_params.push((pname.clone(), param));
                            lifted.push(LiftedParam {
                                name: pname,
                                mode,
                                footprint: None,
                                ty: if note.nullable {
                                    format!("Option[{}]", pointee.name())
                                } else {
                                    pointee.name().to_owned()
                                },
                            });
                        }
                    }
                    continue;
                }
                RTy::Ref { mutable, inner } => {
                    let footprint_type =
                        matches!(&**inner, RTy::Named(n) if self.structs.contains_key(n));
                    #[cfg(feature = "vesper-port")]
                    let borrow_mode = crate::binding::migrate_borrow_mode_id(*mutable);
                    #[cfg(not(feature = "vesper-port"))]
                    let borrow_mode = if *mutable { 2u8 } else { 1u8 };
                    let lp = if footprint_type {
                        let mut scan = Scan {
                            name: &p.name,
                            unique: *mutable,
                            reads: BTreeSet::new(),
                            writes: BTreeSet::new(),
                            whole: body.is_none(),
                        };
                        if let Some(b) = body {
                            scan.visit_block(b);
                        }
                        LegacyRustParamSummary {
                            param_name: pname.clone(),
                            ty_name: inner.vesper(),
                            is_owned_move: false,
                            is_unique_borrow: *mutable,
                            whole_value_access: scan.whole,
                            read_field_paths: scan.reads.into_iter().collect(),
                            mutated_field_paths: scan.writes.into_iter().collect(),
                        }
                        .lift()
                    } else {
                        LiftedParam {
                            name: pname.clone(),
                            mode: if borrow_mode == 1 {
                                Mode::In
                            } else {
                                Mode::Inout
                            },
                            footprint: None,
                            ty: inner.vesper(),
                        }
                    };
                    let access = if borrow_mode == 1 {
                        PointerAccess::In
                    } else {
                        PointerAccess::Inout
                    };
                    #[cfg(feature = "vesper-port")]
                    {
                        let inner_kind = match &**inner {
                            RTy::Scalar(_) => 0u8,
                            RTy::Named(_) => 1,
                            RTy::Slice(_) | RTy::Str => 2,
                            _ => 3,
                        };
                        let is_known_struct =
                            matches!(&**inner, RTy::Named(n) if self.structs.contains_key(n));
                        match crate::binding::migrate_rust_classify_ref_param(
                            p.static_ref,
                            inner_kind,
                            is_known_struct,
                        ) {
                            0 => sys_refuse(
                                (
                                    RefusalReason::PointerParameter,
                                    format!(
                                        "`{}`: a static or lifetime-bounded borrow may be kept by the callee, so it is not a `nocapture` pointer",
                                        p.name
                                    ),
                                ),
                                &mut sys_err,
                            ),
                            1 => {
                                let RTy::Scalar(e) = &**inner else {
                                    unreachable!("class 1 requires RTy::Scalar");
                                };
                                sys_params.push((
                                    pname.clone(),
                                    SysParam::Pointer {
                                        pointee: SysPointee::Scalar(*e),
                                        access,
                                        nullable: false,
                                    },
                                ));
                            }
                            2 => {
                                let RTy::Named(n) = &**inner else {
                                    unreachable!("class 2 requires RTy::Named");
                                };
                                sys_params.push((
                                    pname.clone(),
                                    SysParam::Pointer {
                                        pointee: SysPointee::Struct(n.clone()),
                                        access,
                                        nullable: false,
                                    },
                                ));
                            }
                            3 => {
                                let RTy::Named(n) = &**inner else {
                                    unreachable!("class 3 requires RTy::Named");
                                };
                                sys_refuse(
                                    (
                                        RefusalReason::PointerParameter,
                                        format!(
                                            "`{}`: borrowed `{n}` is not an integer or wire struct; point to its integer carrier",
                                            p.name
                                        ),
                                    ),
                                    &mut sys_err,
                                );
                            }
                            4 => sys_refuse(
                                (
                                    RefusalReason::NotCAbi,
                                    format!(
                                        "`{}`: Rust slices are fat pointers, not C ABI values; use an annotated pointer and length",
                                        p.name
                                    ),
                                ),
                                &mut sys_err,
                            ),
                            _ => sys_refuse(
                                (
                                    RefusalReason::Aggregate,
                                    format!(
                                        "`{}`: borrowed aggregates are not modelled by .vsys",
                                        p.name
                                    ),
                                ),
                                &mut sys_err,
                            ),
                        }
                    }
                    #[cfg(not(feature = "vesper-port"))]
                    match &**inner {
                        _ if p.static_ref => sys_refuse(
                            (
                                RefusalReason::PointerParameter,
                                format!(
                                    "`{}`: a static or lifetime-bounded borrow may be kept by the callee, so it is not a `nocapture` pointer",
                                    p.name
                                ),
                            ),
                            &mut sys_err,
                        ),
                        RTy::Scalar(e) => sys_params.push((
                            pname.clone(),
                            SysParam::Pointer {
                                pointee: SysPointee::Scalar(*e),
                                access,
                                nullable: false,
                            },
                        )),
                        RTy::Named(n) if self.structs.contains_key(n) => sys_params.push((
                            pname.clone(),
                            SysParam::Pointer {
                                pointee: SysPointee::Struct(n.clone()),
                                access,
                                nullable: false,
                            },
                        )),
                        RTy::Named(n) => sys_refuse(
                            (
                                RefusalReason::PointerParameter,
                                format!(
                                    "`{}`: borrowed `{n}` is not an integer or wire struct; point to its integer carrier",
                                    p.name
                                ),
                            ),
                            &mut sys_err,
                        ),
                        RTy::Slice(_) | RTy::Str => sys_refuse(
                            (
                                RefusalReason::NotCAbi,
                                format!(
                                    "`{}`: Rust slices are fat pointers, not C ABI values; use an annotated pointer and length",
                                    p.name
                                ),
                            ),
                            &mut sys_err,
                        ),
                        _ => sys_refuse(
                            (
                                RefusalReason::Aggregate,
                                format!(
                                    "`{}`: borrowed aggregates are not modelled by .vsys",
                                    p.name
                                ),
                            ),
                            &mut sys_err,
                        ),
                    }
                    lifted.push(lp);
                }
                owned => {
                    #[cfg(feature = "vesper-port")]
                    let mode = if crate::binding::migrate_rust_owned_param_mode(
                        owned.is_copy_value(),
                        self.is_copy_enum(owned),
                    ) == 0
                    {
                        Mode::Value
                    } else {
                        Mode::Sink
                    };
                    #[cfg(not(feature = "vesper-port"))]
                    let mode = if owned.is_copy_value() || self.is_copy_enum(owned) {
                        Mode::Value
                    } else {
                        Mode::Sink
                    };
                    match self.sys_value(owned) {
                        Ok(v) => sys_params.push((pname.clone(), SysParam::Value(v))),
                        Err(why) => {
                            sys_refuse((why.0, format!("`{}`: {}", p.name, why.1)), &mut sys_err)
                        }
                    }
                    lifted.push(LiftedParam {
                        name: pname,
                        mode,
                        footprint: None,
                        ty: owned.vesper(),
                    });
                }
            }
        }
        if let Some(len) = skip_len {
            return Err(refuse((
                RefusalReason::BadAnnotation,
                format!("length parameter `{len}` not found"),
            )));
        }
        if let Some(why) = crate::synth::aliasing_pair(&raw_pointers) {
            sys_refuse((RefusalReason::AliasingPointers, why), &mut sys_err);
        }
        let sys_result = match self.sys_value(&result) {
            Ok(v) => Some(v),
            Err(why) => {
                sys_refuse((why.0, format!("return: {}", why.1)), &mut sys_err);
                None
            }
        };
        #[cfg(feature = "vesper-port")]
        let sys_ok =
            crate::binding::migrate_rust_sys_result_ok(sys_err.is_some(), sys_result.is_some());
        #[cfg(not(feature = "vesper-port"))]
        let sys_ok = sys_err.is_none() && sys_result.is_some();
        let sys = if sys_ok {
            let Some(result) = sys_result else {
                unreachable!("sys_ok requires sys_result");
            };
            Ok(SysSignature {
                params: sys_params,
                result,
            })
        } else if let Some(r) = sys_err {
            Err(r)
        } else {
            unreachable!("sys_result error is recorded in sys_err")
        };
        Ok(LiftedFunction {
            name: display.to_owned(),
            params: lifted,
            result: result.vesper(),
            sys,
            assumptions,
        })
    }

    fn is_copy_enum(&self, t: &RTy) -> bool {
        let (is_named, has_ok_carrier) = match t {
            RTy::Named(n) => (true, self.enum_carriers.get(n).is_some_and(|c| c.is_ok())),
            _ => (false, false),
        };
        #[cfg(feature = "vesper-port")]
        {
            crate::binding::migrate_rust_is_copy_enum(is_named, has_ok_carrier)
        }
        #[cfg(not(feature = "vesper-port"))]
        {
            is_named && has_ok_carrier
        }
    }

    #[cfg(feature = "vesper-port")]
    fn sys_value(&self, t: &RTy) -> Result<SysValue, Why> {
        let (rty_kind, enum_state) = match t {
            RTy::Unit => (0u8, 0u8),
            RTy::Scalar(_) => (1, 0),
            RTy::Bool => (2, 0),
            RTy::Prim(_, _) => (3, 0),
            RTy::Named(n) => match self.enum_carriers.get(n) {
                Some(Ok(_)) => (4, 1),
                Some(Err(_)) => (4, 2),
                None => (4, 0),
            },
            _ => (5, 0),
        };
        Ok(
            match crate::binding::migrate_rust_classify_sys_value(rty_kind, enum_state) {
                0 => SysValue::Unit,
                1 => {
                    let RTy::Scalar(s) = t else {
                        unreachable!("class 1 requires RTy::Scalar");
                    };
                    SysValue::Scalar(*s)
                }
                2 => SysValue::Bool,
                3 => {
                    let RTy::Prim(p, r) = t else {
                        unreachable!("class 3 requires RTy::Prim");
                    };
                    return Err((*r, format!("`{p}` has no .vsys carrier")));
                }
                4 => {
                    let RTy::Named(n) = t else {
                        unreachable!("class 4 requires RTy::Named");
                    };
                    SysValue::Enum(n.clone())
                }
                5 => {
                    let RTy::Named(n) = t else {
                        unreachable!("class 5 requires RTy::Named");
                    };
                    let Some(Err(r)) = self.enum_carriers.get(n) else {
                        unreachable!("class 5 requires Err enum carrier");
                    };
                    return Err((r.reason, format!("enum `{n}`: {}", r.detail)));
                }
                6 => {
                    let RTy::Named(n) = t else {
                        unreachable!("class 6 requires RTy::Named");
                    };
                    return Err((
                        RefusalReason::Aggregate,
                        format!("struct `{n}` by value is not modelled by .vsys"),
                    ));
                }
                _ => {
                    return Err((
                        RefusalReason::NotCAbi,
                        format!("`{}` is not a C ABI value", t.vesper()),
                    ));
                }
            },
        )
    }

    #[cfg(not(feature = "vesper-port"))]
    fn sys_value(&self, t: &RTy) -> Result<SysValue, Why> {
        let ty_kind = match t {
            RTy::Unit => 0u8,
            RTy::Scalar(_) => 1,
            RTy::Bool => 2,
            RTy::Prim(_, _) => 3,
            RTy::Named(_) => 4,
            _ => 5,
        };
        let enum_carrier_state = match t {
            RTy::Named(n) => match self.enum_carriers.get(n) {
                None => 0u8,
                Some(Ok(_)) => 1,
                Some(Err(_)) => 2,
            },
            _ => 0u8,
        };
        #[cfg(feature = "vesper-port")]
        let action = crate::binding::migrate_rust_sys_value_action(ty_kind, enum_carrier_state);
        #[cfg(not(feature = "vesper-port"))]
        let action = match ty_kind {
            0..=3 => ty_kind,
            4 => match enum_carrier_state {
                1 => 4,
                2 => 5,
                _ => 6,
            },
            _ => 7,
        };
        Ok(match (action, t) {
            (0, _) => SysValue::Unit,
            (1, RTy::Scalar(s)) => SysValue::Scalar(*s),
            (2, _) => SysValue::Bool,
            (3, RTy::Prim(p, r)) => return Err((*r, format!("`{p}` has no .vsys carrier"))),
            (4, RTy::Named(n)) => SysValue::Enum(n.clone()),
            (5, RTy::Named(n)) => {
                let Some(Err(r)) = self.enum_carriers.get(n) else {
                    unreachable!("enum_carrier_state == 2 implies Some(Err)")
                };
                return Err((r.reason, format!("enum `{n}`: {}", r.detail)));
            }
            (6, RTy::Named(n)) => {
                return Err((
                    RefusalReason::Aggregate,
                    format!("struct `{n}` by value is not modelled by .vsys"),
                ));
            }
            (_, t) => {
                return Err((
                    RefusalReason::NotCAbi,
                    format!("`{}` is not a C ABI value", t.vesper()),
                ));
            }
        })
    }
}

fn discriminant(e: &Expr) -> Option<i128> {
    match e {
        Expr::Lit(l) => match &l.lit {
            syn::Lit::Int(i) => i.base10_parse::<i128>().ok(),
            _ => None,
        },
        Expr::Unary(u) if matches!(u.op, syn::UnOp::Neg(_)) => discriminant(&u.expr)?.checked_neg(),
        Expr::Paren(p) => discriminant(&p.expr),
        _ => None,
    }
}

fn analyze(krate: Crate, limits: Limits) -> Result<Migration, MigrateError> {
    let mut a = Analyzer {
        structs: BTreeMap::new(),
        enums: BTreeMap::new(),
        aliases: BTreeMap::new(),
        refused: BTreeMap::new(),
        enum_carriers: BTreeMap::new(),
    };
    let mut refusals = krate.notes.clone();
    let mut fns: Vec<(&syn::ItemFn, Option<String>)> = vec![];
    let mut impls: Vec<&syn::ItemImpl> = vec![];
    let mut count = 0usize;
    let dup = |n: &str| {
        MigrateError::new(
            ErrorKind::Duplicate,
            None,
            format!("public item `{n}` defined twice"),
        )
    };
    for m in &krate.modules {
        for item in &m.items {
            #[cfg(feature = "vesper-port")]
            let items_exceeded = {
                let mut c = [count as u64];
                let res = crate::binding::migrate_bump_exceeds_budget(&mut c, limits.items as u64);
                count = c[0] as usize;
                res
            };
            #[cfg(not(feature = "vesper-port"))]
            let items_exceeded = {
                count += 1;
                crate::exceeds_budget(count as u64, limits.items as u64)
            };
            if items_exceeded {
                return Err(MigrateError::new(
                    ErrorKind::Limit,
                    None,
                    "item budget exceeded",
                ));
            }
            let (item_kind, is_public, is_inherent_impl) = match item {
                Item::Struct(x) => (1u8, is_pub(&x.vis), false),
                Item::Enum(x) => (2u8, is_pub(&x.vis), false),
                Item::Type(x) => (3u8, is_pub(&x.vis), false),
                Item::Fn(x) => (4u8, is_pub(&x.vis), false),
                Item::Impl(x) => (5u8, true, x.trait_.is_none()),
                Item::Trait(x) => (6u8, is_pub(&x.vis), false),
                Item::Const(x) => (7u8, is_pub(&x.vis), false),
                Item::Static(x) => (8u8, is_pub(&x.vis), false),
                Item::Union(x) => (9u8, is_pub(&x.vis), false),
                _ => (0u8, false, false),
            };
            let is_conditional = item_attrs(item).is_some_and(|(attrs, _)| conditional(attrs));
            #[cfg(feature = "vesper-port")]
            let action = crate::binding::migrate_rust_item_action(
                item_kind,
                is_public,
                is_conditional,
                is_inherent_impl,
            );
            #[cfg(not(feature = "vesper-port"))]
            let action = if is_conditional {
                if is_public && item_kind != 0 {
                    1u8
                } else {
                    0u8
                }
            } else if item_kind == 5 {
                if is_inherent_impl { 6u8 } else { 0u8 }
            } else if !is_public {
                0u8
            } else {
                match item_kind {
                    1 => 2,
                    2 => 3,
                    3 => 4,
                    4 => 5,
                    6 => 7,
                    7 => 8,
                    8 => 9,
                    9 => 10,
                    _ => 0,
                }
            };
            match action {
                1 => {
                    if let Some((_, label)) = item_attrs(item) {
                        refusals.push(cfg_refusal(label));
                    }
                }
                2 => {
                    let Item::Struct(s) = item else {
                        unreachable!();
                    };
                    if a.structs.insert(s.ident.to_string(), s.clone()).is_some() {
                        return Err(dup(&s.ident.to_string()));
                    }
                }
                3 => {
                    let Item::Enum(e) = item else {
                        unreachable!();
                    };
                    if a.enums.insert(e.ident.to_string(), e.clone()).is_some() {
                        return Err(dup(&e.ident.to_string()));
                    }
                }
                4 => {
                    let Item::Type(t) = item else {
                        unreachable!();
                    };
                    if a.aliases.contains_key(&t.ident.to_string()) {
                        // Aliases are resolved by name without module scope,
                        // so an alias defined twice is refused, never merged.
                        a.refused.insert(
                            t.ident.to_string(),
                            (
                                RefusalReason::UnsupportedType,
                                "type alias defined in more than one module; resolution is not module-scoped".into(),
                            ),
                        );
                    } else if !t.generics.params.is_empty() {
                        a.refused.insert(
                            t.ident.to_string(),
                            (RefusalReason::Generic, "generic type alias".into()),
                        );
                    }
                    a.aliases.insert(t.ident.to_string(), (*t.ty).clone());
                }
                5 => {
                    let Item::Fn(f) = item else {
                        unreachable!();
                    };
                    fns.push((f, None));
                }
                6 => {
                    let Item::Impl(i) = item else {
                        unreachable!();
                    };
                    impls.push(i);
                }
                7 => {
                    let Item::Trait(t) = item else {
                        unreachable!();
                    };
                    refusals.push(Refusal::new(
                        format!("trait {}", t.ident),
                        RefusalReason::UnsupportedItem,
                        "traits are lifted by the Pact bridge, not by vesper migrate",
                    ));
                }
                8 => {
                    let Item::Const(c) = item else {
                        unreachable!();
                    };
                    refusals.push(Refusal::new(
                        format!("const {}", c.ident),
                        RefusalReason::UnsupportedItem,
                        "constants are not part of a migrated signature",
                    ));
                }
                9 => {
                    let Item::Static(s) = item else {
                        unreachable!();
                    };
                    refusals.push(Refusal::new(
                        format!("static {}", s.ident),
                        RefusalReason::UnsupportedItem,
                        "global state is not lifted",
                    ));
                }
                10 => {
                    let Item::Union(u) = item else {
                        unreachable!();
                    };
                    refusals.push(Refusal::new(
                        format!("union {}", u.ident),
                        RefusalReason::Union,
                        "unions have no FieldTree",
                    ));
                }
                _ => {}
            }
        }
    }
    // Structural refusals of types, to a fixpoint (a struct containing a
    // refused type is refused).
    for (name, s) in &a.structs {
        #[cfg(feature = "vesper-port")]
        let status = crate::binding::migrate_rust_struct_shape_check(
            s.generics.lifetimes().next().is_some(),
            !s.generics.params.is_empty(),
            matches!(s.fields, Fields::Unnamed(_)),
        );
        #[cfg(not(feature = "vesper-port"))]
        let status = if s.generics.lifetimes().next().is_some() {
            1u8
        } else if !s.generics.params.is_empty() {
            2
        } else if matches!(s.fields, Fields::Unnamed(_)) {
            3
        } else {
            0
        };
        match status {
            0 => {}
            1 => {
                a.refused.insert(
                    name.clone(),
                    (
                        RefusalReason::BorrowingType,
                        "struct has lifetime parameters, so it stores borrows".into(),
                    ),
                );
            }
            2 => {
                a.refused.insert(
                    name.clone(),
                    (RefusalReason::Generic, "generic struct".into()),
                );
            }
            _ => {
                a.refused.insert(
                    name.clone(),
                    (
                        RefusalReason::UnsupportedItem,
                        "tuple structs have no named FieldTree paths".into(),
                    ),
                );
            }
        }
    }
    for (name, e) in &a.enums {
        #[cfg(feature = "vesper-port")]
        let status = crate::binding::migrate_rust_enum_shape_check(
            !e.generics.params.is_empty(),
            e.variants.iter().any(|v| !matches!(v.fields, Fields::Unit)),
            e.variants.is_empty(),
        );
        #[cfg(not(feature = "vesper-port"))]
        let status = if !e.generics.params.is_empty() {
            1u8
        } else if e.variants.iter().any(|v| !matches!(v.fields, Fields::Unit)) {
            2
        } else if e.variants.is_empty() {
            3
        } else {
            0
        };
        match status {
            0 => {}
            1 => {
                a.refused.insert(
                    name.clone(),
                    (RefusalReason::Generic, "generic enum".into()),
                );
            }
            2 => {
                a.refused.insert(
                    name.clone(),
                    (
                        RefusalReason::UnsupportedItem,
                        "data-carrying enums are not lifted".into(),
                    ),
                );
            }
            _ => {
                a.refused.insert(
                    name.clone(),
                    (RefusalReason::UnsupportedItem, "empty enum".into()),
                );
            }
        }
    }
    loop {
        let mut newly = vec![];
        for (name, s) in &a.structs {
            if a.refused.contains_key(name) {
                continue;
            }
            for f in s.fields.iter() {
                let fname = f.ident.as_ref().map(|i| i.to_string()).unwrap_or_default();
                let rty_res = a.rty(&f.ty, Some(name), 0);
                let contains_borrow = rty_res.as_ref().is_ok_and(RTy::contains_borrow);
                #[cfg(feature = "vesper-port")]
                let field_status = crate::binding::migrate_rust_struct_field_check(
                    rty_res.is_ok(),
                    contains_borrow,
                );
                #[cfg(not(feature = "vesper-port"))]
                let field_status = if rty_res.is_err() {
                    1u8
                } else if contains_borrow {
                    2
                } else {
                    0
                };
                match field_status {
                    1 => {
                        let Err((r, d)) = rty_res else {
                            unreachable!("status 1 requires Err");
                        };
                        newly.push((name.clone(), (r, format!("field `{fname}`: {d}"))));
                        break;
                    }
                    2 => {
                        newly.push((
                            name.clone(),
                            (
                                RefusalReason::BorrowingType,
                                format!("field `{fname}` stores a reference or raw pointer"),
                            ),
                        ));
                        break;
                    }
                    _ => {}
                }
            }
        }
        if newly.is_empty() {
            break;
        }
        a.refused.extend(newly);
    }
    // Enums.
    let mut enums = vec![];
    for (name, e) in &a.enums {
        if a.refused.contains_key(name) {
            continue;
        }
        let item = format!("enum {name}");
        let mut next = 0i128;
        let mut variants = vec![];
        let mut bad = None;
        for v in &e.variants {
            let parsed = v.discriminant.as_ref().and_then(|(_, x)| discriminant(x));
            let has_explicit = v.discriminant.is_some();
            #[cfg(feature = "vesper-port")]
            let discr_action =
                crate::binding::migrate_rust_enum_discr_action(has_explicit, parsed.is_some());
            #[cfg(not(feature = "vesper-port"))]
            let discr_action = if !has_explicit {
                0u8
            } else if parsed.is_some() {
                1
            } else {
                2
            };
            let value = match discr_action {
                0 => next,
                1 => parsed.expect("action 1 requires parsed discriminant"),
                _ => {
                    bad = Some(format!(
                        "discriminant of `{}` is not an integer literal",
                        v.ident
                    ));
                    break;
                }
            };
            variants.push((v.ident.to_string(), value));
            #[cfg(feature = "vesper-port")]
            {
                next = i64::try_from(value)
                    .map(|x| i128::from(crate::binding::migrate_rust_enum_next_value(x)))
                    .unwrap_or_else(|_| value.saturating_add(1));
            }
            #[cfg(not(feature = "vesper-port"))]
            {
                next = value.saturating_add(1);
            }
        }
        let reprs = repr(&e.attrs);
        let carrier = if let Some(d) = bad {
            Err(Refusal::new(&item, RefusalReason::UnsupportedType, d))
        } else {
            #[cfg(feature = "vesper-port")]
            {
                let mut buf = Vec::new();
                let mut starts = Vec::with_capacity(reprs.len());
                let mut lens = Vec::with_capacity(reprs.len());
                for r in &reprs {
                    starts.push(buf.len() as u64);
                    lens.push(r.len() as u64);
                    buf.extend_from_slice(r.as_bytes());
                }
                let mut discr_u64 = Vec::with_capacity(variants.len());
                let mut discr_in_u64 = Vec::with_capacity(variants.len());
                for (_, v) in &variants {
                    match u64::try_from(*v) {
                        Ok(u) => {
                            discr_u64.push(u);
                            discr_in_u64.push(1);
                        }
                        Err(_) => {
                            discr_u64.push(0);
                            discr_in_u64.push(0);
                        }
                    }
                }
                match crate::binding::migrate_rust_enum_carrier(
                    &buf,
                    &starts,
                    &lens,
                    &discr_u64,
                    &discr_in_u64,
                ) {
                    1 => Ok(Scalar::U8),
                    2 => Ok(Scalar::U16),
                    3 => Ok(Scalar::U32),
                    4 => Ok(Scalar::U64),
                    5 => Err(Refusal::new(
                        &item,
                        RefusalReason::UnsupportedType,
                        "discriminant outside the carrier range",
                    )),
                    6 => Err(Refusal::new(
                        &item,
                        RefusalReason::ImplementationDefinedCarrier,
                        "signed #[repr] carriers are not .vsys enum carriers (they must be unsigned)",
                    )),
                    _ => Err(Refusal::new(
                        &item,
                        RefusalReason::ImplementationDefinedCarrier,
                        "a Rust enum without #[repr(u8|u16|u32|u64)] has no stable ABI carrier",
                    )),
                }
            }
            #[cfg(not(feature = "vesper-port"))]
            {
                let unsigned = reprs.iter().find_map(|r| match r.as_str() {
                    "u8" => Some(Scalar::U8),
                    "u16" => Some(Scalar::U16),
                    "u32" => Some(Scalar::U32),
                    "u64" => Some(Scalar::U64),
                    _ => None,
                });
                match unsigned {
                    Some(s) => {
                        let max = if s.bits() == 64 {
                            u64::MAX as i128
                        } else {
                            (1i128 << s.bits()) - 1
                        };
                        if variants.iter().all(|(_, v)| (0..=max).contains(v)) {
                            Ok(s)
                        } else {
                            Err(Refusal::new(
                                &item,
                                RefusalReason::UnsupportedType,
                                "discriminant outside the carrier range",
                            ))
                        }
                    }
                    None if reprs.iter().any(|r| r.starts_with('i')) => Err(Refusal::new(
                        &item,
                        RefusalReason::ImplementationDefinedCarrier,
                        "signed #[repr] carriers are not .vsys enum carriers (they must be unsigned)",
                    )),
                    None => Err(Refusal::new(
                        &item,
                        RefusalReason::ImplementationDefinedCarrier,
                        "a Rust enum without #[repr(u8|u16|u32|u64)] has no stable ABI carrier",
                    )),
                }
            }
        };
        a.enum_carriers.insert(name.clone(), carrier.clone());
        enums.push(LiftedEnum {
            name: name.clone(),
            variants,
            carrier,
        });
    }
    // Structs.
    let mut structs = vec![];
    for (name, s) in &a.structs {
        if a.refused.contains_key(name) {
            continue;
        }
        let item = format!("struct {name}");
        let mut fields = vec![];
        let mut wire_fields = vec![];
        let reprs = repr(&s.attrs);
        #[cfg(feature = "vesper-port")]
        let repr_class = {
            let mut buf = Vec::new();
            let mut starts = Vec::with_capacity(reprs.len());
            let mut lens = Vec::with_capacity(reprs.len());
            for r in &reprs {
                starts.push(buf.len() as u64);
                lens.push(r.len() as u64);
                buf.extend_from_slice(r.as_bytes());
            }
            crate::binding::migrate_rust_classify_repr(&buf, &starts, &lens)
        };
        #[cfg(not(feature = "vesper-port"))]
        let repr_class = if reprs.iter().all(|r| r == "C") && !reprs.is_empty() {
            0u8
        } else if reprs.iter().any(|r| r == "C") {
            1u8
        } else {
            2u8
        };
        let mut wire_err: Option<Refusal> = match repr_class {
            0 => None,
            1 => Some(Refusal::new(
                &item,
                RefusalReason::WireLayout,
                format!(
                    "#[repr({})] modifiers change size or alignment, which the wire declaration does not model",
                    reprs.join(", ")
                ),
            )),
            _ => Some(Refusal::new(
                &item,
                RefusalReason::WireLayout,
                "no #[repr(C)]: Rust struct layout is unspecified",
            )),
        };
        for f in s.fields.iter() {
            let fname = f.ident.as_ref().map(|i| i.to_string()).unwrap_or_default();
            let ty = a
                .rty(&f.ty, Some(name), 0)
                .expect("refused structs were filtered");
            #[cfg(feature = "vesper-port")]
            let wire = {
                let (kind, is_byte_elem, has_len, len_fits_usize) = match &ty {
                    RTy::Scalar(_) => (0u8, false, false, false),
                    RTy::Bool => (1, false, false, false),
                    RTy::Named(n) if a.structs.contains_key(n) => (2, false, false, false),
                    RTy::Array(e, n) => (
                        3,
                        matches!(**e, RTy::Scalar(Scalar::U8 | Scalar::I8)),
                        true,
                        usize::try_from(*n).is_ok(),
                    ),
                    _ => (6, false, false, false),
                };
                match crate::binding::migrate_c_classify_wire_type(
                    kind,
                    is_byte_elem,
                    has_len,
                    len_fits_usize,
                ) {
                    0 => {
                        let RTy::Scalar(sc) = &ty else {
                            unreachable!("class 0 requires RTy::Scalar");
                        };
                        let bits = u16::from(sc.bits());
                        Some(WireType::Integer(if sc.signed() {
                            Integer::signed(bits, Endian::Native)
                        } else {
                            Integer::unsigned(bits, Endian::Native)
                        }))
                    }
                    1 => Some(WireType::Bool),
                    2 => {
                        let RTy::Named(n) = &ty else {
                            unreachable!("class 2 requires RTy::Named");
                        };
                        Some(WireType::Struct(n.clone()))
                    }
                    3 => {
                        let RTy::Array(_, n) = &ty else {
                            unreachable!("class 3 requires RTy::Array");
                        };
                        Some(WireType::ByteArray(
                            usize::try_from(*n).expect("len_fits_usize checked"),
                        ))
                    }
                    _ => None,
                }
            };
            #[cfg(not(feature = "vesper-port"))]
            let wire = match &ty {
                RTy::Scalar(sc) => {
                    let bits = u16::from(sc.bits());
                    Some(WireType::Integer(if sc.signed() {
                        Integer::signed(bits, Endian::Native)
                    } else {
                        Integer::unsigned(bits, Endian::Native)
                    }))
                }
                RTy::Bool => Some(WireType::Bool),
                RTy::Named(n) if a.structs.contains_key(n) => Some(WireType::Struct(n.clone())),
                RTy::Array(e, n) if matches!(**e, RTy::Scalar(Scalar::U8 | Scalar::I8)) => {
                    usize::try_from(*n).ok().map(WireType::ByteArray)
                }
                _ => None,
            };
            match wire {
                Some(w) => wire_fields.push(Field::new(fname.clone(), w)),
                None => {
                    wire_err.get_or_insert_with(|| {
                        Refusal::new(
                            &item,
                            RefusalReason::WireLayout,
                            format!("field `{fname}` ({}) has no wire layout", ty.vesper()),
                        )
                    });
                }
            }
            fields.push(LiftedField {
                name: fname,
                ty: ty.vesper(),
            });
        }
        #[cfg(feature = "vesper-port")]
        let wire_ok = crate::binding::migrate_wire_layout_ok(wire_err.is_some());
        #[cfg(not(feature = "vesper-port"))]
        let wire_ok = wire_err.is_none();
        let wire = if wire_ok {
            Ok(Declaration::new(name.clone(), wire_fields))
        } else {
            Err(wire_err.expect("wire_ok == false requires wire_err"))
        };
        structs.push(LiftedStruct {
            name: name.clone(),
            fields,
            wire,
        });
    }
    crate::synth::check_wire_layouts(&mut structs);
    for (name, (r, d)) in &a.refused {
        let is_enum = a.enums.contains_key(name);
        let is_struct = a.structs.contains_key(name);
        #[cfg(feature = "vesper-port")]
        let kind_id = crate::binding::migrate_rust_refused_item_kind(is_enum, is_struct);
        #[cfg(not(feature = "vesper-port"))]
        let kind_id = if is_enum {
            0u8
        } else if is_struct {
            1
        } else {
            2
        };
        let kind = match kind_id {
            0 => "enum",
            1 => "struct",
            _ => "type",
        };
        refusals.push(Refusal::new(format!("{kind} {name}"), *r, d.clone()));
    }
    // Functions.
    let mut functions = vec![];
    let mut names = BTreeSet::new();
    for (f, _) in &fns {
        #[cfg(feature = "vesper-port")]
        let abi_c = {
            let (has_abi, has_name, abi_name) = match &f.sig.abi {
                Some(abi) => match &abi.name {
                    Some(n) => (true, true, n.value()),
                    None => (true, false, String::new()),
                },
                None => (false, false, String::new()),
            };
            crate::binding::migrate_rust_is_c_abi(has_abi, has_name, abi_name.as_bytes())
        };
        #[cfg(not(feature = "vesper-port"))]
        let abi_c = f
            .sig
            .abi
            .as_ref()
            .is_some_and(|abi| abi.name.as_ref().is_none_or(|n| n.value() == "C"));
        let name = f.sig.ident.to_string();
        #[cfg(feature = "vesper-port")]
        let abi_status = crate::binding::migrate_rust_c_abi_check(abi_c, no_mangle(&f.attrs));
        #[cfg(not(feature = "vesper-port"))]
        let abi_status = if !abi_c {
            1u8
        } else if !no_mangle(&f.attrs) {
            2
        } else {
            0
        };
        let c_abi = match abi_status {
            0 => Ok(()),
            1 => Err(Refusal::new(
                format!("fn {name}: vsys"),
                RefusalReason::NotCAbi,
                "not `extern \"C\"`; a C-ABI shim is needed before a .vsys entry exists",
            )),
            _ => Err(Refusal::new(
                format!("fn {name}: vsys"),
                RefusalReason::NotCAbi,
                "missing #[no_mangle]; the symbol name is mangled",
            )),
        };
        if !names.insert(name.clone()) {
            return Err(dup(&name));
        }
        match a.lift_fn(&name, &f.sig, &f.attrs, Some(&f.block), None, c_abi, limits) {
            Ok(l) => functions.push(l),
            Err(r) => refusals.push(r),
        }
    }
    for i in impls {
        let Type::Path(tp) = &*i.self_ty else {
            continue;
        };
        let Some(seg) = tp.path.segments.last() else {
            continue;
        };
        let ty_name = seg.ident.to_string();
        let methods: Vec<&syn::ImplItemFn> = i
            .items
            .iter()
            .filter_map(|x| match x {
                ImplItem::Fn(f) if is_pub(&f.vis) => Some(f),
                _ => None,
            })
            .collect();
        let has_methods = !methods.is_empty();
        let is_struct = a.structs.contains_key(&ty_name);
        let is_enum = a.enums.contains_key(&ty_name);
        #[cfg(feature = "vesper-port")]
        let target_ok =
            crate::binding::migrate_rust_impl_target_ok(has_methods, is_struct, is_enum);
        #[cfg(not(feature = "vesper-port"))]
        let target_ok = has_methods && (is_struct || is_enum);
        if !target_ok {
            continue;
        }
        for m in methods {
            let display = format!("{ty_name}::{}", m.sig.ident);
            #[cfg(feature = "vesper-port")]
            let method_status = crate::binding::migrate_rust_impl_method_check(
                conditional(&m.attrs),
                a.refused.contains_key(&ty_name),
                !i.generics.params.is_empty(),
            );
            #[cfg(not(feature = "vesper-port"))]
            let method_status = if conditional(&m.attrs) {
                1u8
            } else if a.refused.contains_key(&ty_name) {
                2
            } else if !i.generics.params.is_empty() {
                3
            } else {
                0
            };
            match method_status {
                0 => {}
                1 => {
                    refusals.push(cfg_refusal(format!("fn {display}")));
                    continue;
                }
                2 => {
                    let (r, d) = &a.refused[&ty_name];
                    refusals.push(Refusal::new(
                        format!("fn {display}"),
                        *r,
                        format!("receiver type `{ty_name}` was refused: {d}"),
                    ));
                    continue;
                }
                _ => {
                    refusals.push(Refusal::new(
                        format!("fn {display}"),
                        RefusalReason::Generic,
                        "generic impl block",
                    ));
                    continue;
                }
            }
            if !names.insert(display.clone()) {
                return Err(dup(&display));
            }
            let c_abi = Err(Refusal::new(
                format!("fn {display}: vsys"),
                RefusalReason::NotCAbi,
                "methods are not C-ABI symbols",
            ));
            match a.lift_fn(
                &display,
                &m.sig,
                &m.attrs,
                Some(&m.block),
                Some(&ty_name),
                c_abi,
                limits,
            ) {
                Ok(l) => functions.push(l),
                Err(r) => refusals.push(r),
            }
        }
    }
    functions.sort_by(|x, y| x.name.cmp(&y.name));
    refusals.sort();
    let mut m = Migration {
        origin: Origin::RustCrate { name: krate.name },
        functions,
        structs,
        enums,
        refusals,
    };
    crate::synth::check_pointer_pointees(&mut m);
    Ok(m)
}
