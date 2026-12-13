//! Salsa-backed revisioned source inputs and memoized frontend queries.
//!
//! Semantic editor consumers must use [`guarded_analysis`]. Recovery inputs
//! support diagnostic-only analysis; the original parse/check/diagnostics queries
//! below retain their historical batch behavior. Explicit [`macro_preview`]
//! results describe checked expanded source, never original-source semantics.
pub mod macro_preview;

use crate::{
    ast::{self, Diagnostic},
    check::{self, Checked},
    parser::{self, Parse},
    tooling::frontend::{AnalysisFailure, AnalysisLimits, CheckedSource, check_source},
};
use serde::Serialize;
use std::{collections::BTreeMap, io::Write, sync::Arc};
#[salsa::input]
pub struct SourceFile {
    #[returns(ref)]
    pub text: String,
}
#[salsa::db]
#[derive(Clone, Default)]
pub struct Database {
    storage: salsa::Storage<Self>,
}
#[salsa::db]
impl salsa::Database for Database {}
#[salsa::tracked(returns(ref), no_eq)]
pub fn parse_file(db: &dyn salsa::Database, file: SourceFile) -> Parse {
    parser::parse(file.text(db))
}
#[salsa::tracked(returns(ref), no_eq)]
pub fn check_file(db: &dyn salsa::Database, file: SourceFile) -> Checked {
    check::check(&parse_file(db, file).module)
}
#[salsa::tracked(returns(ref))]
pub fn diagnostics(db: &dyn salsa::Database, file: SourceFile) -> Vec<Diagnostic> {
    let p = parse_file(db, file);
    if p.diagnostics.is_empty() {
        check_file(db, file).diagnostics.clone()
    } else {
        p.diagnostics.clone()
    }
}

/// Identity of the actual input observed by a guarded query. Oversized legacy
/// inputs deliberately have no hash: hashing them would bypass the work guard.
/// Such failures receive a distinct opaque identity on every query execution.
#[derive(Clone, Debug)]
pub struct SourceIdentity {
    byte_len: usize,
    blake3: Option<[u8; 32]>,
    opaque: Option<Arc<()>>,
}
impl SourceIdentity {
    pub fn byte_len(&self) -> usize {
        self.byte_len
    }
    pub fn blake3(&self) -> Option<[u8; 32]> {
        self.blake3
    }
}
impl PartialEq for SourceIdentity {
    fn eq(&self, other: &Self) -> bool {
        self.byte_len == other.byte_len
            && match (self.blake3, other.blake3) {
                (Some(a), Some(b)) => a == b,
                (None, None) => match (&self.opaque, &other.opaque) {
                    (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                    _ => false,
                },
                _ => false,
            }
    }
}
impl Eq for SourceIdentity {}

/// A current-source checked snapshot or structured refusal. Construction is
/// private; neither a caller-supplied World nor a completeness flag is accepted.
#[derive(Debug)]
pub struct AnalysisSnapshot {
    identity: SourceIdentity,
    result: Result<Arc<CheckedSource>, AnalysisFailure>,
}
// Salsa's value-update machinery requires PartialEq even for a no_eq query.
// Successful snapshots compare allocation identity, never deep Worlds or spans.
impl PartialEq for AnalysisSnapshot {
    fn eq(&self, other: &Self) -> bool {
        self.identity == other.identity
            && match (&self.result, &other.result) {
                (Ok(a), Ok(b)) => Arc::ptr_eq(a, b),
                (Err(a), Err(b)) => a == b,
                _ => false,
            }
    }
}
impl AnalysisSnapshot {
    pub fn source_identity(&self) -> &SourceIdentity {
        &self.identity
    }
    pub fn checked(&self) -> Result<&CheckedSource, &AnalysisFailure> {
        self.result.as_deref()
    }
    /// Retain a validated snapshot beyond a database borrow without deep cloning.
    pub fn checked_arc(&self) -> Result<Arc<CheckedSource>, &AnalysisFailure> {
        self.result.as_ref().map(Arc::clone)
    }
}

/// Bounded editor frontend, independent of the legacy unchecked query chain.
/// Always observes raw source text, including edits with equivalent signatures.
#[salsa::tracked(returns(ref), no_eq)]
pub fn guarded_analysis(db: &dyn salsa::Database, file: SourceFile) -> AnalysisSnapshot {
    let source = file.text(db);
    let limits = AnalysisLimits::default();
    let result = check_source(source, limits).map(Arc::new);
    let hash = result
        .as_ref()
        .ok()
        .map(|checked| checked.source_hash())
        .or_else(|| {
            (source.len() <= limits.max_source_bytes)
                .then(|| *blake3::hash(source.as_bytes()).as_bytes())
        });
    AnalysisSnapshot {
        identity: SourceIdentity {
            byte_len: source.len(),
            blake3: hash,
            opaque: hash.is_none().then(|| Arc::new(())),
        },
        result,
    }
}

/// The semantic signature schema is deliberately separate from ABI/cache
/// certificates. Completeness applies only to the supported headers described
/// here, never to generated code, current ownership, positions, or body proofs.
pub const SIGNATURE_SCHEMA: &str = "vesper.editor.checked-signature/2";
pub const MAX_SIGNATURE_BYTES: usize = 1024 * 1024;
const MAX_HEADER_DECLARATIONS: usize = 4096;
/// Most type nodes visited while checking a header type for inference holes;
/// a larger type counts as unresolved.
const MAX_TYPE_NODES: usize = 8192;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SignatureAvailability {
    Complete,
    Unavailable { reason: &'static str },
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum SignatureIdentity {
    // Equality compares the full bounded canonical DTO bytes, not only a hash.
    Semantic(Arc<[u8]>),
    Source(SourceIdentity),
}

/// A range-free signature result. Successful equality intentionally excludes
/// current source identity; position providers must use guarded_analysis.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignatureSnapshot {
    availability: SignatureAvailability,
    digest: Option<[u8; 32]>,
    identity: SignatureIdentity,
    declarations: Vec<String>,
}
impl SignatureSnapshot {
    pub fn availability(&self) -> SignatureAvailability {
        self.availability
    }
    /// Present only when complete supported semantic extraction succeeded.
    pub fn digest(&self) -> Option<[u8; 32]> {
        self.digest
    }
    /// The full input identity is retained for unavailable extraction only.
    pub fn fallback_source_identity(&self) -> Option<&SourceIdentity> {
        match &self.identity {
            SignatureIdentity::Source(source) => Some(source),
            SignatureIdentity::Semantic(_) => None,
        }
    }
}

/// Signature-dependent consumers get a real Salsa equality cutoff here. A body
/// edit still reruns guarded checking, then equal supported DTOs stop propagation.
#[salsa::tracked(returns(ref))]
pub fn signature_snapshot(db: &dyn salsa::Database, file: SourceFile) -> SignatureSnapshot {
    let analysis = guarded_analysis(db, file);
    let extraction = analysis
        .checked()
        .map_err(|_| "source analysis unavailable")
        .and_then(extract_signature);
    match extraction {
        Ok((bytes, declarations)) => SignatureSnapshot {
            availability: SignatureAvailability::Complete,
            digest: Some(*blake3::hash(&bytes).as_bytes()),
            identity: SignatureIdentity::Semantic(bytes.into()),
            declarations,
        },
        Err(reason) => SignatureSnapshot {
            availability: SignatureAvailability::Unavailable { reason },
            digest: None,
            identity: SignatureIdentity::Source(analysis.identity.clone()),
            declarations: vec![],
        },
    }
}

/// A signature-dependent declaration inventory with no ranges. Complete results
/// omit current source identity; unavailable results retain the raw fallback.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignatureInventory {
    availability: SignatureAvailability,
    digest: Option<[u8; 32]>,
    declarations: Vec<String>,
    fallback_source: Option<SourceIdentity>,
}
impl SignatureInventory {
    pub fn availability(&self) -> SignatureAvailability {
        self.availability
    }
    pub fn digest(&self) -> Option<[u8; 32]> {
        self.digest
    }
    pub fn declarations(&self) -> &[String] {
        &self.declarations
    }
    pub fn fallback_source_identity(&self) -> Option<&SourceIdentity> {
        self.fallback_source.as_ref()
    }
}
#[salsa::tracked(returns(ref))]
pub fn signature_inventory(db: &dyn salsa::Database, file: SourceFile) -> SignatureInventory {
    let signature = signature_snapshot(db, file);
    SignatureInventory {
        availability: signature.availability,
        digest: signature.digest,
        declarations: signature.declarations.clone(),
        fallback_source: signature.fallback_source_identity().cloned(),
    }
}

#[derive(Serialize)]
struct ParameterHeader<'a> {
    name: &'a str,
    pass: ast::Pass,
    projections: &'a [Vec<String>],
    projection_passes: Vec<ast::Pass>,
    ty: &'a ast::Type,
}
#[derive(Serialize)]
struct FunctionHeader<'a> {
    name: &'a str,
    fip: bool,
    generics: &'a [ast::Generic],
    parameters: Vec<ParameterHeader<'a>>,
    declared_result: &'a ast::Type,
    effects: &'a ast::Effects,
    has_body: bool,
}
impl<'a> From<&'a ast::Function> for FunctionHeader<'a> {
    fn from(function: &'a ast::Function) -> Self {
        Self {
            name: &function.name,
            fip: function.fip,
            generics: &function.generics,
            parameters: function
                .params
                .iter()
                .map(|p| ParameterHeader {
                    name: &p.name,
                    pass: p.pass,
                    projections: &p.projections,
                    projection_passes: (0..p.projections.len())
                        .map(|i| p.projection_pass(i))
                        .collect(),
                    ty: &p.ty,
                })
                .collect(),
            declared_result: &function.result,
            effects: &function.effects,
            has_body: function.body.is_some(),
        }
    }
}
#[derive(Serialize)]
struct AdtHeader<'a> {
    name: &'a str,
    mode: ast::Mode,
    generics: &'a [ast::Generic],
    variants: &'a [ast::Variant],
    is_enum: bool,
    tile_width: Option<u32>,
}
#[derive(Serialize)]
struct EffectHeader<'a> {
    name: &'a str,
    linear: bool,
    generics: &'a [ast::Generic],
    operations: Vec<FunctionHeader<'a>>,
}
#[derive(Serialize)]
struct SemanticHeaders<'a> {
    schema: &'static str,
    adts: BTreeMap<&'a str, AdtHeader<'a>>,
    functions: BTreeMap<&'a str, FunctionHeader<'a>>,
    effects: BTreeMap<&'a str, EffectHeader<'a>>,
    // These contain actual inferred latent capability/type refinements which
    // the source declaration alone does not expose.
    function_results: &'a BTreeMap<String, ast::Type>,
    string_capacity: usize,
}

fn extract_signature(checked: &CheckedSource) -> Result<(Vec<u8>, Vec<String>), &'static str> {
    let world = checked.world();
    let module = &checked.parsed().module;
    if !module.model_uses.is_empty()
        || !module.trait_bounds.is_empty()
        || module
            .items
            .iter()
            .any(|item| matches!(item, ast::Item::Trait(_) | ast::Item::Conformance(_)))
        || !world.elaboration.traits.is_empty()
        || !world.elaboration.conformances.is_empty()
        || !world.elaboration.generated.is_empty()
        || world.elaboration.package.is_some()
        || world.elaboration.revision.is_some()
    {
        return Err("trait/model headers are outside supported signature extraction");
    }
    let count = world
        .adts
        .len()
        .checked_add(world.functions.len())
        .and_then(|n| n.checked_add(world.effects.len()))
        .ok_or("signature declaration count overflow")?;
    if count > MAX_HEADER_DECLARATIONS {
        return Err("signature declaration limit");
    }
    // Successful checking may still leave an unresolved result annotation in
    // today's compiler. Such a World is usable for diagnostics, but cannot
    // establish a complete semantic header identity.
    for (name, function) in &world.functions {
        if function.body.is_some() && world.function_results.get(name).is_none_or(unresolved_type) {
            return Err("actual function result is unresolved or unavailable");
        }
        if function.params.iter().any(|p| unresolved_type(&p.ty)) {
            return Err("function parameter type is unresolved");
        }
        if unresolved_effects(&function.effects) {
            return Err("function effect argument type is unresolved");
        }
    }
    for adt in world.adts.values() {
        if adt
            .variants
            .iter()
            .flat_map(|v| &v.fields)
            .any(|f| unresolved_type(&f.ty))
        {
            return Err("ADT field type is unresolved");
        }
    }
    for effect in world.effects.values() {
        if effect.ops.iter().any(|op| {
            op.body.is_some()
                || unresolved_type(&op.result)
                || op.params.iter().any(|p| unresolved_type(&p.ty))
                || unresolved_effects(&op.effects)
        }) {
            return Err("effect operation header is unresolved or unsupported");
        }
    }
    let headers = SemanticHeaders {
        schema: SIGNATURE_SCHEMA,
        adts: world
            .adts
            .iter()
            .map(|(name, a)| {
                (
                    name.as_str(),
                    AdtHeader {
                        name: &a.name,
                        mode: a.mode,
                        generics: &a.generics,
                        variants: &a.variants,
                        is_enum: a.is_enum,
                        tile_width: a.tile_width,
                    },
                )
            })
            .collect(),
        functions: world
            .functions
            .iter()
            .map(|(name, f)| (name.as_str(), f.into()))
            .collect(),
        effects: world
            .effects
            .iter()
            .map(|(name, e)| {
                (
                    name.as_str(),
                    EffectHeader {
                        name: &e.name,
                        linear: e.linear,
                        generics: &e.generics,
                        operations: e.ops.iter().map(FunctionHeader::from).collect(),
                    },
                )
            })
            .collect(),
        function_results: &world.function_results,
        string_capacity: world.string_capacity,
    };
    let mut output = HeaderOutput(Vec::new());
    serde_json::to_writer(&mut output, &headers)
        .map_err(|_| "signature serialization limit or failure")?;
    let declarations = world
        .adts
        .keys()
        .map(|name| format!("type::{name}"))
        .chain(world.functions.keys().map(|name| format!("fn::{name}")))
        .chain(world.effects.keys().map(|name| format!("effect::{name}")))
        .collect();
    Ok((output.0, declarations))
}

fn unresolved_effects(effects: &ast::Effects) -> bool {
    effects
        .instances
        .iter()
        .flat_map(|e| &e.args)
        .any(unresolved_type)
}

fn unresolved_type(root: &ast::Type) -> bool {
    let mut stack = vec![root];
    let mut remaining = MAX_TYPE_NODES;
    while let Some(ty) = stack.pop() {
        let Some(next) = remaining.checked_sub(1) else {
            return true;
        };
        remaining = next;
        match ty {
            ast::Type::Infer | ast::Type::PartITerm(_) => return true,
            ast::Type::Named(_, args) | ast::Type::Tuple(args) => {
                if args.len() > remaining {
                    return true;
                }
                stack.extend(args);
            }
            ast::Type::Function {
                params,
                result,
                effects,
                ..
            } => {
                if params.len() > remaining {
                    return true;
                }
                stack.extend(params.iter().map(|(_, ty)| ty));
                stack.push(result);
                for effect in &effects.instances {
                    if effect.args.len() > remaining {
                        return true;
                    }
                    stack.extend(&effect.args);
                }
            }
            ast::Type::Row(effects) => {
                for effect in &effects.instances {
                    if effect.args.len() > remaining {
                        return true;
                    }
                    stack.extend(&effect.args);
                }
            }
            ast::Type::IntLiteral(_) => (),
        }
        if stack.len() > remaining {
            return true;
        }
    }
    false
}

struct HeaderOutput(Vec<u8>);
impl Write for HeaderOutput {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        if bytes.len() > MAX_SIGNATURE_BYTES.saturating_sub(self.0.len()) {
            return Err(std::io::Error::other("signature byte limit"));
        }
        self.0.extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// The tags of the world headers in [`signature_words`] (the order
/// `@vesper/lsp-features` signature.ves reads).
#[doc(hidden)]
pub mod signature_tags {
    pub const TYPE_INT_LITERAL: u64 = 0;
    pub const TYPE_NAMED: u64 = 1;
    pub const TYPE_TUPLE: u64 = 2;
    pub const TYPE_FUNCTION: u64 = 3;
    pub const TYPE_ROW: u64 = 4;
    pub const TYPE_INFER: u64 = 5;
    pub const MODE_COPY: u64 = 0;
    pub const MODE_AFFINE: u64 = 1;
    pub const MODE_LINEAR: u64 = 2;
    pub const PASS_IN: u64 = 0;
    pub const PASS_INOUT: u64 = 1;
    pub const PASS_SINK: u64 = 2;
    pub const TEMPERATURE_HOT: u64 = 0;
    pub const TEMPERATURE_COLD: u64 = 1;
    /// Bytes per word, where a type writes its byte length (after its tag)
    /// and the width of each half of a 128-bit integer literal.
    pub const WORD_BYTES: usize = 8;
    pub const TYPE_LENGTH_AT: usize = WORD_BYTES;
    pub const LIMB_BITS: u32 = 64;
}

/// [`signature_snapshot`]'s extraction and digest over `checked` (`None`
/// when guarded analysis failed), `rounds` times (at least once), as the
/// text the Vesper port writes: `E <reason>`, or `C <BLAKE3 hex>`, the
/// declarations one per line, then the header bytes.
#[doc(hidden)]
pub fn signature_answer(checked: Option<&CheckedSource>, rounds: u64) -> String {
    // The header bytes, declarations and digest.
    type Extracted = (Vec<u8>, Vec<String>, [u8; 32]);
    let run = || -> Result<Extracted, &'static str> {
        let (bytes, declarations) = checked
            .ok_or("source analysis unavailable")
            .and_then(extract_signature)?;
        let digest = *blake3::hash(&bytes).as_bytes();
        Ok((bytes, declarations, digest))
    };
    let mut result = run();
    for _ in 1..rounds {
        result = run();
    }
    match result {
        Err(reason) => format!("E {reason}"),
        Ok((bytes, declarations, digest)) => {
            let mut out = String::from("C ");
            for b in digest {
                out.push_str(&format!("{b:02x}"));
            }
            for d in declarations {
                out.push('\n');
                out.push_str(&d);
            }
            out.push('\n');
            out.push_str(std::str::from_utf8(&bytes).expect("serde_json writes UTF-8"));
            out
        }
    }
}

/// Little-endian words and texts for [`signature_words`].
struct SignatureWords(Vec<u8>);
impl SignatureWords {
    fn word(&mut self, n: u64) {
        self.0.extend_from_slice(&n.to_le_bytes());
    }
    fn flag(&mut self, b: bool) {
        self.word(u64::from(b));
    }
    fn text(&mut self, s: &str) {
        self.word(s.len() as u64);
        self.0.extend_from_slice(s.as_bytes());
    }
    fn option_text(&mut self, s: Option<&str>) {
        self.flag(s.is_some());
        self.text(s.unwrap_or(""));
    }
    fn mode(&mut self, m: ast::Mode) {
        use signature_tags::*;
        self.word(match m {
            ast::Mode::Copy => MODE_COPY,
            ast::Mode::Affine => MODE_AFFINE,
            ast::Mode::Linear => MODE_LINEAR,
        });
    }
    fn pass(&mut self, p: ast::Pass) {
        use signature_tags::*;
        self.word(match p {
            ast::Pass::In => PASS_IN,
            ast::Pass::Inout => PASS_INOUT,
            ast::Pass::Sink => PASS_SINK,
            ast::Pass::Escrow => ast::Pass::ESCROW_WIRE_TAG as _,
            ast::Pass::Out => ast::Pass::OUT_WIRE_TAG as _,
        });
    }
    /// A type: its tag, its byte length (tag word included), then its payload.
    fn ty(&mut self, t: &ast::Type) {
        use signature_tags::*;
        let at = self.0.len();
        let tag = match t {
            ast::Type::IntLiteral(_) => TYPE_INT_LITERAL,
            ast::Type::Named(..) => TYPE_NAMED,
            ast::Type::Tuple(_) => TYPE_TUPLE,
            ast::Type::Function { .. } => TYPE_FUNCTION,
            ast::Type::Row(_) => TYPE_ROW,
            ast::Type::Infer | ast::Type::PartITerm(_) => TYPE_INFER,
        };
        self.word(tag);
        self.word(0);
        match t {
            ast::Type::IntLiteral(n) => {
                let bits = *n as u128;
                self.word(bits as u64);
                self.word((bits >> signature_tags::LIMB_BITS) as u64);
            }
            ast::Type::Named(name, args) => {
                self.text(name);
                self.word(args.len() as u64);
                args.iter().for_each(|a| self.ty(a));
            }
            ast::Type::Tuple(items) => {
                self.word(items.len() as u64);
                items.iter().for_each(|a| self.ty(a));
            }
            ast::Type::Function {
                params,
                result,
                effects,
                mode,
            } => {
                self.word(params.len() as u64);
                for (pass, ty) in params {
                    self.pass(*pass);
                    self.ty(ty);
                }
                self.ty(result);
                self.effects(effects);
                self.mode(*mode);
            }
            ast::Type::Row(effects) => self.effects(effects),
            ast::Type::Infer | ast::Type::PartITerm(_) => {}
        }
        let len = (self.0.len() - at) as u64;
        let length_at = at + signature_tags::TYPE_LENGTH_AT;
        self.0[length_at..length_at + signature_tags::WORD_BYTES]
            .copy_from_slice(&len.to_le_bytes());
    }
    fn effects(&mut self, e: &ast::Effects) {
        self.word(e.instances.len() as u64);
        for instance in &e.instances {
            self.option_text(instance.label.as_deref());
            self.text(&instance.name);
            self.word(instance.args.len() as u64);
            instance.args.iter().for_each(|a| self.ty(a));
        }
        self.option_text(e.tail.as_deref());
    }
    fn generics(&mut self, generics: &[ast::Generic]) {
        self.word(generics.len() as u64);
        for g in generics {
            self.text(&g.name);
            self.mode(g.bound);
            self.flag(g.row);
        }
    }
    /// A function header under map key `key` (empty for an operation).
    fn function(&mut self, key: &str, f: &ast::Function) {
        self.text(key);
        self.text(&f.name);
        self.flag(f.fip);
        self.generics(&f.generics);
        self.word(f.params.len() as u64);
        for p in &f.params {
            self.text(&p.name);
            self.pass(p.pass);
            self.word(p.projections.len() as u64);
            for projection in &p.projections {
                self.word(projection.len() as u64);
                projection.iter().for_each(|s| self.text(s));
            }
            for i in 0..p.projections.len() {
                self.pass(p.projection_pass(i));
            }
            self.ty(&p.ty);
        }
        self.ty(&f.result);
        self.effects(&f.effects);
        self.flag(f.body.is_some());
    }
    /// A section: its byte length, then its records.
    fn section(&mut self, build: impl FnOnce(&mut Self)) {
        let at = self.0.len();
        self.word(0);
        build(self);
        let len = (self.0.len() - at - signature_tags::WORD_BYTES) as u64;
        self.0[at..at + signature_tags::WORD_BYTES].copy_from_slice(&len.to_le_bytes());
    }
}

/// The words `lsp_signature` reads for [`signature_answer`]: `rounds`,
/// whether analysis succeeded, the nine unsupported-header counts, the
/// declaration counts, whether the port hashes the header bytes itself,
/// then the ADT, function, effect and function-result sections in the
/// world's key order and `string_capacity`.
#[doc(hidden)]
pub fn signature_words(checked: Option<&CheckedSource>, port_digest: bool, rounds: u64) -> Vec<u8> {
    use signature_tags::*;
    let mut w = SignatureWords(Vec::new());
    w.word(rounds);
    w.flag(checked.is_some());
    let Some(checked) = checked else {
        return w.0;
    };
    let world = checked.world();
    let module = &checked.parsed().module;
    let items = |f: fn(&ast::Item) -> bool| module.items.iter().filter(|i| f(i)).count() as u64;
    for n in [
        module.model_uses.len() as u64,
        module.trait_bounds.len() as u64,
        items(|i| matches!(i, ast::Item::Trait(_))),
        items(|i| matches!(i, ast::Item::Conformance(_))),
        world.elaboration.traits.len() as u64,
        world.elaboration.conformances.len() as u64,
        world.elaboration.generated.len() as u64,
        u64::from(world.elaboration.package.is_some()),
        u64::from(world.elaboration.revision.is_some()),
        world.adts.len() as u64,
        world.functions.len() as u64,
        world.effects.len() as u64,
    ] {
        w.word(n);
    }
    w.flag(port_digest);
    w.section(|w| {
        for (key, a) in &world.adts {
            w.text(key);
            w.text(&a.name);
            w.mode(a.mode);
            w.generics(&a.generics);
            w.word(a.variants.len() as u64);
            for v in &a.variants {
                w.text(&v.name);
                w.word(v.fields.len() as u64);
                for f in &v.fields {
                    w.text(&f.name);
                    w.ty(&f.ty);
                    w.flag(f.modality.is_some());
                    w.mode(f.modality.unwrap_or_default());
                    w.flag(f.temperature.is_some());
                    w.word(match f.temperature {
                        Some(ast::FieldTemperature::Cold) => TEMPERATURE_COLD,
                        _ => TEMPERATURE_HOT,
                    });
                }
                w.flag(v.named);
            }
            w.flag(a.is_enum);
            w.flag(a.tile_width.is_some());
            if let Some(width) = a.tile_width {
                w.word(u64::from(width));
            }
        }
    });
    w.section(|w| {
        for (key, f) in &world.functions {
            w.function(key, f);
        }
    });
    w.section(|w| {
        for (key, e) in &world.effects {
            w.text(key);
            w.text(&e.name);
            w.flag(e.linear);
            w.generics(&e.generics);
            w.word(e.ops.len() as u64);
            e.ops.iter().for_each(|op| w.function("", op));
            // An operation with a body is unsupported; the port only
            // needs to know whether each one has one.
        }
    });
    w.section(|w| {
        for (key, t) in &world.function_results {
            w.text(key);
            w.ty(t);
        }
    });
    w.word(world.string_capacity as u64);
    w.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use salsa::Setter;
    #[test]
    fn memoization_and_invalidation() {
        let mut db = Database::default();
        let file = SourceFile::new(&db, "fn main() {}".into());
        let first = parse_file(&db, file) as *const Parse;
        assert_eq!(first, parse_file(&db, file) as *const Parse);
        assert!(diagnostics(&db, file).is_empty());
        file.set_text(&mut db).to("fn main() { unknown }".into());
        assert!(diagnostics(&db, file).iter().any(|d| d.code == "E0201"));
    }
}

/// A sealed AST-free recovery snapshot. Equality is allocation identity, keeping
/// Salsa input updates bounded and preventing accidental deep CST comparisons.
#[derive(Clone, Debug)]
pub struct SyntaxSnapshot(Arc<vesper_syntax::recovery::RecoverySyntax>);
impl SyntaxSnapshot {
    pub fn new(syntax: Arc<vesper_syntax::recovery::RecoverySyntax>) -> Self {
        Self(syntax)
    }
    pub fn syntax(&self) -> &vesper_syntax::recovery::RecoverySyntax {
        &self.0
    }
}
impl PartialEq for SyntaxSnapshot {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}
impl Eq for SyntaxSnapshot {}
#[salsa::input]
pub struct RecoveryFile {
    #[returns(ref)]
    pub snapshot: SyntaxSnapshot,
}
#[derive(Debug)]
struct RecoveryQuery {
    input: SyntaxSnapshot,
    result: Result<
        Arc<crate::tooling::recovery::RecoveryDiagnostics>,
        crate::tooling::recovery::RecoveryFailure,
    >,
}
impl PartialEq for RecoveryQuery {
    fn eq(&self, other: &Self) -> bool {
        self.input == other.input
            && match (&self.result, &other.result) {
                (Ok(a), Ok(b)) => Arc::ptr_eq(a, b),
                (Err(a), Err(b)) => a == b,
                _ => false,
            }
    }
}
// Salsa input setters invalidate unconditionally. This actual tracked identity
// boundary backdates identical sealed Arc values without comparing source/CSTs.
#[salsa::tracked(returns(ref))]
fn recovery_input(db: &dyn salsa::Database, file: RecoveryFile) -> SyntaxSnapshot {
    file.snapshot(db).clone()
}
#[salsa::tracked(returns(ref), no_eq)]
fn recovery_query(db: &dyn salsa::Database, file: RecoveryFile) -> RecoveryQuery {
    let input = recovery_input(db, file);
    let result = crate::tooling::recovery::analyze(
        input.syntax(),
        crate::tooling::recovery::RecoveryLimits::default(),
    )
    .map(Arc::new);
    RecoveryQuery {
        input: input.clone(),
        result,
    }
}
/// Diagnostic-only analysis of the actual sealed snapshot carried by this input.
/// Consumers must match its exact source/hash to their current document. Neither
/// this query nor RecoverySyntax can authorize semantic editor operations.
pub fn recovery_diagnostics(
    db: &dyn salsa::Database,
    file: RecoveryFile,
) -> &Result<
    Arc<crate::tooling::recovery::RecoveryDiagnostics>,
    crate::tooling::recovery::RecoveryFailure,
> {
    &recovery_query(db, file).result
}
