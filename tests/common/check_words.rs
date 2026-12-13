//! The word streams of the checker-side swaps (self-hosting SH2 lane 5,
//! #1177): `Layout::of` from `@vesper/check-layout` and `ir_check::validate`
//! from `@vesper/ir-check`.
//!
//! Compiler data cannot cross the export ABI as Rust types, so each call
//! encodes its input as little-endian words in the format of
//! `@vesper/check-data`'s decoder (`read_ctx` in
//! `packages/vesper-check-data/src/input.ves`, written by the differential
//! harness's `Enc` in `tests/common/check_harness.rs`, which [`Enc`] here
//! copies), and reads the Vesper result back into the Rust types:
//!
//! - [`layout_input`] / [`decode_layout`]: one type and only the ADTs its
//!   layout can reach (a layout reads nothing else of the world), and the
//!   stream `put_layout_words` writes (`packages/vesper-check-layout`).
//! - [`ir_input`] / [`decode_diagnostics`]: the whole world and the lowered
//!   program (the census's IR encoding), and the diagnostics.
//!
//! The hybrid build (crates/vesper-hybrid/src/hybrid.rs) includes this file,
//! and so do `tests/hybrid_layout.rs` and `tests/hybrid_ir_check.rs`, which
//! check both directions against Rust over the corpus. It lives under
//! `tests/common/` so the root package's Bazel tests can compile it (the
//! hybrid crate already reads the root package's files).
#![allow(dead_code)]

use std::collections::{BTreeMap, BTreeSet, HashMap};
use vesper::ast::{
    Diagnostic, DiagnosticLabel, Effect, Effects, Mode, Pass, Pattern, PatternKind, Type,
};
use vesper::check::World;
use vesper::layout::{Layout, LayoutField, LayoutKind, LayoutVariant};

// ------------------------------------------------------------------ encoder

/// The harness encoder (`Enc` in tests/common/check_harness.rs): names and
/// types are interned as they are first written, types in post-order.
#[derive(Default)]
pub struct Enc {
    pub names: HashMap<String, u64, std::hash::BuildHasherDefault<Fx>>,
    pub name_list: Vec<String>,
    /// Interned types by structural hash ([`type_hash`]), each bucket the
    /// types and their indices. Interning by `format!("{t:?}")` was most of
    /// the encoders' time (SH4 lane 2, #1276); the order of first use, and
    /// so every index, is the same.
    pub types: TypeBuckets,
    pub type_words: Vec<u64>,
    pub type_count: u64,
    /// Every interned type by index: answers that name input types by
    /// index (format 2 of the shared checks module, SH5 lane 10, #1333)
    /// are read back from it.
    pub type_list: Vec<Type>,
    /// Whether an interned literal type is past 64 bits (the words carry a
    /// sign and a 64-bit magnitude): such an encoding must be refused.
    pub unfit: bool,
    /// The index [`Enc::ty`] last answered: runs of one type (an IR
    /// block's instructions) compare once instead of hashing.
    last: Option<u64>,
}

/// The type word of an integer literal past 64 bits: a sign, then the
/// magnitude's low and high words (`@vesper/check-data`'s `read_types`).
pub const WIDE_LITERAL_WORD: u64 = 6;

pub fn mode_word(m: Mode) -> u64 {
    match m {
        Mode::Copy => 0,
        Mode::Affine => 1,
        Mode::Linear => 2,
    }
}

pub fn pass_word(p: Pass) -> u64 {
    match p {
        Pass::In => 0,
        Pass::Inout => 1,
        Pass::Sink => 2,
        Pass::Escrow => Pass::ESCROW_WIRE_TAG as _,
        Pass::Out => Pass::OUT_WIRE_TAG as _,
    }
}

impl Enc {
    pub fn name(&mut self, s: &str) -> u64 {
        if let Some(i) = self.names.get(s) {
            return *i;
        }
        let i = self.name_list.len() as u64;
        self.names.insert(s.into(), i);
        self.name_list.push(s.into());
        i
    }

    pub fn opt_name(&mut self, s: &Option<String>) -> u64 {
        s.as_ref().map_or(0, |s| self.name(s) + 1)
    }

    fn row(&mut self, e: &Effects, out: &mut Vec<u64>) {
        let mut words = vec![e.instances.len() as u64];
        for i in &e.instances {
            let args: Vec<u64> = i.args.iter().map(|t| self.ty(t)).collect();
            words.push(self.opt_name(&i.label));
            words.push(self.name(&i.name));
            words.push(args.len() as u64);
            words.extend(args);
        }
        words.push(self.opt_name(&e.tail));
        out.extend(words);
    }

    /// The index of type `t` (its parts are written first). `None` when a
    /// literal does not fit the decoder's sign and 64-bit magnitude.
    pub fn ty(&mut self, t: &Type) -> u64 {
        if let Some(i) = self.last
            && self.type_list[i as usize] == *t
        {
            return i;
        }
        let key = type_hash(t);
        if let Some(&(_, i)) = self
            .types
            .get(&key)
            .and_then(|b| b.iter().find(|(u, _)| u == t))
        {
            self.last = Some(i);
            return i;
        }
        let mut words = vec![];
        match t {
            Type::IntLiteral(n) => {
                let magnitude = n.unsigned_abs();
                if magnitude > u64::MAX as u128 {
                    // Only readers of the wide literal word take it.
                    self.unfit = true;
                    words.extend([
                        WIDE_LITERAL_WORD,
                        (*n < 0) as u64,
                        magnitude as u64,
                        (magnitude >> u64::BITS) as u64,
                    ]);
                } else {
                    words.extend([0, (*n < 0) as u64, magnitude as u64]);
                }
            }
            Type::Named(n, a) => {
                let args: Vec<u64> = a.iter().map(|t| self.ty(t)).collect();
                words.extend([1, self.name(n), args.len() as u64]);
                words.extend(args);
            }
            Type::Tuple(a) => {
                let args: Vec<u64> = a.iter().map(|t| self.ty(t)).collect();
                words.extend([2, args.len() as u64]);
                words.extend(args);
            }
            Type::Function {
                params,
                result,
                effects,
                mode,
            } => {
                let ps: Vec<(u64, u64)> = params
                    .iter()
                    .map(|(p, t)| (pass_word(*p), self.ty(t)))
                    .collect();
                let r = self.ty(result);
                words.extend([3, ps.len() as u64]);
                for (p, t) in ps {
                    words.extend([p, t]);
                }
                words.push(r);
                self.row(effects, &mut words);
                words.push(mode_word(*mode));
            }
            Type::Row(e) => {
                words.push(4);
                self.row(e, &mut words);
            }
            Type::Infer => words.push(5),
            Type::PartITerm(_) => {
                self.unfit = true;
                words.push(5);
            }
        }
        let i = self.type_count;
        self.type_count += 1;
        self.types.entry(key).or_default().push((t.clone(), i));
        self.type_list.push(t.clone());
        self.type_words.extend(words);
        self.last = Some(i);
        i
    }

    fn spans(out: &mut Vec<u64>, spans: &BTreeSet<(usize, usize)>) {
        out.push(spans.len() as u64);
        for (a, b) in spans {
            out.extend([*a as u64, *b as u64]);
        }
    }

    fn adt(&mut self, a: &vesper::ast::Adt, out: &mut Vec<u64>) {
        out.push(self.name(&a.name));
        out.push(mode_word(a.mode));
        out.push(a.generics.len() as u64);
        for g in &a.generics {
            out.push(self.name(&g.name));
            out.push(mode_word(g.bound));
            out.push(g.row as u64);
        }
        out.push(a.is_enum as u64);
        out.push(a.tile_width.map_or(0, |x| x as u64 + 1));
        out.push((a.span == (0..0)) as u64);
        out.push(a.variants.len() as u64);
        for v in &a.variants {
            out.push(self.name(&v.name));
            out.push(v.named as u64);
            out.push(v.fields.len() as u64);
            for f in &v.fields {
                out.push(self.name(&f.name));
                out.push(self.ty(&f.ty));
                out.push(f.modality.map_or(0, |m| mode_word(m) + 1));
            }
        }
    }

    /// The whole world section (`Enc::world` of the harness).
    pub fn world(&mut self, w: &World) -> Vec<u64> {
        let mut out = vec![vesper::fip::active(w) as u64, w.adts.len() as u64];
        for a in w.adts.values() {
            self.adt(a, &mut out);
        }
        out.push(w.effects.len() as u64);
        for (name, d) in &w.effects {
            out.push(self.name(name));
            out.push(d.linear as u64);
        }
        out.push(w.types.len() as u64);
        for ((a, b), t) in &w.types {
            out.extend([a as u64, b as u64]);
            out.push(self.ty(t));
        }
        Self::spans(&mut out, &w.partial_ops);
        Self::spans(&mut out, &w.overflow_ops);
        out
    }

    /// The number of empty table-length words that end `world_lean`: the
    /// expression-type table and the partial and overflow span tables.
    const LEAN_EMPTY_TABLES: usize = 3;

    /// The world section with an empty expression-type table: for a reader
    /// that takes the types of expressions from its own section (the Lean
    /// extractor's AST) and reads only the span tables of the world.
    pub fn world_untyped(&mut self, w: &World) -> Vec<u64> {
        let mut out = self.world_lean(w);
        out.truncate(out.len() - Self::LEAN_EMPTY_TABLES);
        out.push(0);
        Self::spans(&mut out, &w.partial_ops);
        Self::spans(&mut out, &w.overflow_ops);
        out
    }

    /// The world section without the expression-type and span tables:
    /// what the layout and the IR check read (lazy sections, SH4 lane 2,
    /// #1276). The IR check's span facts cross as instruction flags.
    pub fn world_lean(&mut self, w: &World) -> Vec<u64> {
        let mut out = vec![vesper::fip::active(w) as u64, w.adts.len() as u64];
        for a in w.adts.values() {
            self.adt(a, &mut out);
        }
        out.push(w.effects.len() as u64);
        for (name, d) in &w.effects {
            out.push(self.name(name));
            out.push(d.linear as u64);
        }
        out.extend([0; Self::LEAN_EMPTY_TABLES]);
        out
    }

    /// A world section with only the ADTs named in `adts` (in the world's
    /// order) and empty effect, expression-type and span tables.
    pub fn adts_world(&mut self, w: &World, adts: &BTreeSet<&str>) -> Vec<u64> {
        let mut out = vec![vesper::fip::active(w) as u64, adts.len() as u64];
        for name in adts {
            self.adt(&w.adts[*name], &mut out);
        }
        out.extend([0, 0, 0, 0]);
        out
    }

    /// The whole input: names, types, the world section, then `tail`.
    pub fn finish(&self, world: &[u64], tail: &[u64]) -> Vec<u8> {
        let names: usize = self
            .name_list
            .iter()
            .map(|n| 8 + n.len().next_multiple_of(8))
            .sum();
        let words = 2 + self.type_words.len() + world.len() + tail.len();
        let mut out: Vec<u8> = Vec::with_capacity(names + 8 * words);
        let put = |out: &mut Vec<u8>, x: u64| out.extend_from_slice(&x.to_le_bytes());
        put(&mut out, self.name_list.len() as u64);
        for n in &self.name_list {
            put(&mut out, n.len() as u64);
            out.extend_from_slice(n.as_bytes());
            out.resize(out.len().next_multiple_of(8), 0);
        }
        put(&mut out, self.type_count);
        for part in [&self.type_words[..], world, tail] {
            // Little-endian words, a whole slice at a time.
            let at = out.len();
            out.resize(at + 8 * part.len(), 0);
            for (b, x) in out[at..].as_chunks_mut::<8>().0.iter_mut().zip(part) {
                b.copy_from_slice(&x.to_le_bytes());
            }
        }
        out
    }
}

/// Types by [`type_hash`], each with an index.
pub type TypeBuckets = HashMap<u64, Vec<(Type, u64)>, std::hash::BuildHasherDefault<Fx>>;

/// A small multiplicative hasher (the `FxHash` step): the interner hashes
/// every type it is given, so SipHash's cost showed.
#[derive(Default)]
pub struct Fx(u64);

impl std::hash::Hasher for Fx {
    fn finish(&self) -> u64 {
        self.0
    }
    fn write(&mut self, bytes: &[u8]) {
        // Whole words straight from the slice; the tail byte by byte, so no
        // short copy (a `memmove` call per name) is left.
        let (words, rest) = bytes.as_chunks::<8>();
        for w in words {
            self.write_u64(u64::from_le_bytes(*w));
        }
        if !rest.is_empty() {
            let tail = rest
                .iter()
                .rev()
                .fold(0u64, |acc, b| (acc << 8) | u64::from(*b));
            self.write_u64(tail);
        }
    }
    fn write_u8(&mut self, x: u8) {
        self.write_u64(x as u64);
    }
    fn write_usize(&mut self, x: usize) {
        self.write_u64(x as u64);
    }
    fn write_u64(&mut self, x: u64) {
        self.0 = (self.0.rotate_left(5) ^ x).wrapping_mul(0x51_7c_c1_b7_27_22_0a_95);
    }
}

/// A structural hash of `t`: equal types hash equally. It reads `t` down
/// to [`HASH_DEPTH`] levels and only the kind of a part below that, so a
/// deep type costs no more than a shallow one; the interner's buckets
/// compare the types they hold in full.
pub fn type_hash(t: &Type) -> u64 {
    use std::hash::{Hash, Hasher};
    fn row(e: &Effects, h: &mut impl Hasher, depth: u32) {
        e.instances.len().hash(h);
        for i in &e.instances {
            i.label.hash(h);
            i.name.hash(h);
            i.args.len().hash(h);
            for a in &i.args {
                go(a, h, depth);
            }
        }
        e.tail.hash(h);
    }
    fn go(t: &Type, h: &mut impl Hasher, depth: u32) {
        if depth == HASH_DEPTH {
            return std::mem::discriminant(t).hash(h);
        }
        let depth = depth + 1;
        match t {
            Type::IntLiteral(n) => (0u8, n).hash(h),
            Type::Named(n, a) => {
                (1u8, n, a.len()).hash(h);
                a.iter().for_each(|t| go(t, h, depth));
            }
            Type::Tuple(a) => {
                (2u8, a.len()).hash(h);
                a.iter().for_each(|t| go(t, h, depth));
            }
            Type::Function {
                params,
                result,
                effects,
                mode,
            } => {
                (3u8, params.len(), mode_word(*mode)).hash(h);
                for (p, t) in params {
                    pass_word(*p).hash(h);
                    go(t, h, depth);
                }
                go(result, h, depth);
                row(effects, h, depth);
            }
            Type::Row(e) => {
                4u8.hash(h);
                row(e, h, depth);
            }
            Type::Infer => 5u8.hash(h),
            Type::PartITerm(_) => std::mem::discriminant(t).hash(h),
        }
    }
    let mut h = Fx::default();
    go(t, &mut h, 0);
    h.finish()
}

/// How many levels of a type [`type_hash`] reads.
const HASH_DEPTH: u32 = 3;

/// Whether the decoder can read every literal of `t` (a sign and a 64-bit
/// magnitude until 128-bit integers land, SH2 lane 2).
pub fn encodable(t: &Type) -> bool {
    encodable_with(t, false)
}

/// [`encodable`], and with `wide` also `i128` and `u128` (#1174), which
/// `@vesper/check-layout` lays out as two words (SH5 lane 6, #1329). The
/// other Vesper checkers do not handle them yet: Rust answers for them.
pub fn encodable_with(t: &Type, wide: bool) -> bool {
    let all = |ts: &[Type]| ts.iter().all(|t| encodable_with(t, wide));
    match t {
        Type::IntLiteral(n) => n.unsigned_abs() <= u64::MAX as u128,
        Type::Named(n, _) if !wide && vesper::numeric::is_wide_name(n) => false,
        Type::Named(_, a) | Type::Tuple(a) => all(a),
        Type::Function {
            params,
            result,
            effects,
            ..
        } => {
            params.iter().all(|(_, t)| encodable_with(t, wide))
                && encodable_with(result, wide)
                && row_encodable(effects, wide)
        }
        Type::Row(e) => row_encodable(e, wide),
        Type::Infer => true,
        Type::PartITerm(_) => false,
    }
}

fn row_encodable(e: &Effects, wide: bool) -> bool {
    e.instances
        .iter()
        .all(|i| i.args.iter().all(|t| encodable_with(t, wide)))
}

// ------------------------------------------------------------------ layout

/// The ADTs `Layout::of(ty)` can visit: every ADT named in `ty`, and in the
/// field types of those, transitively. Generic parameters are over-
/// approximated (a parameter named like an ADT adds it), which is harmless.
pub fn reachable_adts<'w>(w: &'w World, ty: &Type) -> BTreeSet<&'w str> {
    fn names<'w>(w: &'w World, t: &Type, out: &mut Vec<&'w str>) {
        match t {
            Type::Named(n, a) => {
                if let Some((k, _)) = w.adts.get_key_value(n) {
                    out.push(k.as_str());
                }
                for t in a {
                    names(w, t, out);
                }
            }
            Type::Tuple(a) => a.iter().for_each(|t| names(w, t, out)),
            // Function types are scalars and rows have no layout; their parts
            // are never laid out.
            _ => {}
        }
    }
    let mut seen = BTreeSet::new();
    let mut pending = vec![];
    names(w, ty, &mut pending);
    while let Some(n) = pending.pop() {
        if !seen.insert(n) {
            continue;
        }
        for v in &w.adts[n].variants {
            for f in &v.fields {
                names(w, &f.ty, &mut pending);
            }
        }
    }
    seen
}

/// The input of `layout_words`: the reachable ADTs and one type index.
/// `None` when a literal cannot be encoded.
pub fn layout_input(w: &World, ty: &Type) -> Option<Vec<u8>> {
    let adts = reachable_adts(w, ty);
    if !encodable_with(ty, true)
        || adts.iter().any(|a| {
            w.adts[*a]
                .variants
                .iter()
                .any(|v| v.fields.iter().any(|f| !encodable_with(&f.ty, true)))
        })
    {
        return None;
    }
    let mut e = Enc::default();
    let world = e.adts_world(w, &adts);
    let t = e.ty(ty);
    Some(e.finish(&world, &[t]))
}

/// A cursor over a result stream; reading past the end yields 0, so a
/// corrupt stream decodes to garbage the differential tests catch, never a
/// panic of the compiler.
pub struct Words<'a> {
    words: &'a [u64],
    pos: usize,
}

impl<'a> Words<'a> {
    pub fn new(words: &'a [u64]) -> Self {
        Self { words, pos: 0 }
    }

    pub fn next(&mut self) -> u64 {
        let x = self.words.get(self.pos).copied().unwrap_or(0);
        self.pos += 1;
        x
    }

    pub fn count(&mut self) -> usize {
        // A count never exceeds the words left; clamp a corrupt one.
        (self.next() as usize).min(self.words.len().saturating_sub(self.pos))
    }

    /// A byte length, then the bytes eight per word, little-endian.
    pub fn text(&mut self) -> String {
        let len = (self.next() as usize).min(8 * self.words.len().saturating_sub(self.pos));
        let mut bytes = Vec::with_capacity(len + 8);
        while bytes.len() < len {
            bytes.extend_from_slice(&self.next().to_le_bytes());
        }
        bytes.truncate(len);
        String::from_utf8(bytes)
            .unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned())
    }

    pub fn done(&self) -> bool {
        self.pos == self.words.len()
    }
}

fn pass_of(x: u64) -> Pass {
    match x {
        1 => Pass::Inout,
        2 => Pass::Sink,
        _ => Pass::In,
    }
}

fn mode_of(x: u64) -> Mode {
    match x {
        1 => Mode::Affine,
        2 => Mode::Linear,
        _ => Mode::Copy,
    }
}

fn read_row(r: &mut Words, names: &[String], types: &[Type]) -> Effects {
    let name = |i: u64| names.get(i as usize).cloned().unwrap_or_default();
    let opt = |i: u64| (i != 0).then(|| name(i - 1));
    let ty = |i: u64| types.get(i as usize).cloned().unwrap_or(Type::Infer);
    let n = r.count();
    let mut instances = Vec::with_capacity(n);
    for _ in 0..n {
        let label = opt(r.next());
        let effect = name(r.next());
        let k = r.count();
        let args = (0..k).map(|_| ty(r.next())).collect();
        instances.push(Effect {
            label,
            name: effect,
            args,
        });
    }
    let tail = opt(r.next());
    Effects { instances, tail }
}

/// Reads one type of the result's type table (its parts are earlier).
pub fn read_type(r: &mut Words, names: &[String], types: &[Type]) -> Type {
    let name = |i: u64| names.get(i as usize).cloned().unwrap_or_default();
    let ty = |i: u64| types.get(i as usize).cloned().unwrap_or(Type::Infer);
    match r.next() {
        0 => {
            let negative = r.next() != 0;
            let magnitude = r.next() as i128;
            Type::IntLiteral(if negative { -magnitude } else { magnitude })
        }
        1 => {
            let n = name(r.next());
            let k = r.count();
            Type::Named(n, (0..k).map(|_| ty(r.next())).collect())
        }
        2 => {
            let k = r.count();
            Type::Tuple((0..k).map(|_| ty(r.next())).collect())
        }
        3 => {
            let k = r.count();
            let params = (0..k)
                .map(|_| {
                    let p = pass_of(r.next());
                    (p, ty(r.next()))
                })
                .collect();
            let result = Box::new(ty(r.next()));
            let effects = read_row(r, names, types);
            let mode = mode_of(r.next());
            Type::Function {
                params,
                result,
                effects,
                mode,
            }
        }
        4 => Type::Row(read_row(r, names, types)),
        _ => Type::Infer,
    }
}

fn read_layout(r: &mut Words, names: &[String], types: &[Type], depth: usize) -> Layout {
    let name = |i: u64| names.get(i as usize).cloned().unwrap_or_default();
    let ty = |i: u64| types.get(i as usize).cloned().unwrap_or(Type::Infer);
    let t = ty(r.next());
    let size = r.next() as u32;
    let kind = r.next();
    // Vesper refuses layouts deeper than 128 levels; a deeper stream is
    // corrupt.
    if depth > 256 {
        return Layout {
            ty: t,
            size,
            kind: LayoutKind::Scalar,
        };
    }
    let fields = |r: &mut Words| -> Vec<LayoutField> {
        let n = r.count();
        (0..n)
            .map(|_| {
                let fname = name(r.next());
                let fty = ty(r.next());
                let offset = r.next() as i64 as i32;
                let layout = Box::new(read_layout(r, names, types, depth + 1));
                LayoutField {
                    name: fname,
                    ty: fty,
                    offset,
                    layout,
                }
            })
            .collect()
    };
    let kind = match kind {
        1 => LayoutKind::Product(fields(r)),
        2 => {
            let n = r.count();
            LayoutKind::Enum(
                (0..n)
                    .map(|_| {
                        let vname = name(r.next());
                        LayoutVariant {
                            name: vname,
                            fields: fields(r),
                        }
                    })
                    .collect(),
            )
        }
        _ => LayoutKind::Scalar,
    };
    Layout { ty: t, size, kind }
}

/// Reads the names and types of a check-layout `Out` stream (`1`, the
/// names, the types; `Out::finish` of packages/vesper-check-layout) into
/// its type table, or `None` when the stream is malformed.
pub fn decode_type_table(words: &[u64]) -> Option<Vec<Type>> {
    let mut r = Words::new(words);
    if words.first() != Some(&1) {
        return None;
    }
    r.next();
    let n = r.count();
    let names: Vec<String> = (0..n).map(|_| r.text()).collect();
    let k = r.count();
    let mut types = Vec::with_capacity(k);
    for _ in 0..k {
        let t = read_type(&mut r, &names, &types);
        types.push(t);
    }
    r.done().then_some(types)
}

/// Reads the stream of `put_layout_words` back into `Layout::of`'s result.
pub fn decode_layout(words: &[u64]) -> Result<Layout, String> {
    let mut r = Words::new(words);
    if r.next() != 1 {
        return Err(r.text());
    }
    let n = r.count();
    let names: Vec<String> = (0..n).map(|_| r.text()).collect();
    let k = r.count();
    let mut types = Vec::with_capacity(k);
    for _ in 0..k {
        let t = read_type(&mut r, &names, &types);
        types.push(t);
    }
    Ok(read_layout(&mut r, &names, &types, 0))
}

// ------------------------------------------------------------------ IR check

fn path_words(e: &mut Enc, path: &[String], out: &mut Vec<u64>) {
    out.push(path.len() as u64);
    for s in path {
        out.push(e.name(s));
    }
}

fn pattern_words(e: &mut Enc, p: &Pattern, out: &mut Vec<u64>) {
    let (s0, s1) = (p.span.start as u64, p.span.end as u64);
    match &p.kind {
        PatternKind::Wild => out.extend([0, s0, s1]),
        PatternKind::Bind(n) => {
            out.extend([1, s0, s1]);
            out.push(e.name(n));
        }
        PatternKind::Tuple(ps) => {
            out.extend([2, s0, s1, ps.len() as u64]);
            for c in ps {
                pattern_words(e, c, out);
            }
        }
        PatternKind::Constructor { name, fields, .. } => {
            // A multi-component path does not resolve (`World::constructor`),
            // so binding skips it (3); its fields still feed the origin index.
            let (kind, qual, short) = if name.matches("::").count() > 1 {
                (3, 0, 0)
            } else {
                match name.split_once("::") {
                    Some((q, s)) => (4, e.name(q) + 1, e.name(s)),
                    None => (4, 0, e.name(name)),
                }
            };
            out.extend([kind, s0, s1, qual, short, fields.len() as u64]);
            for (f, c) in fields {
                out.push(e.name(f));
                pattern_words(e, c, out);
            }
        }
        _ => out.extend([5, s0, s1]),
    }
}

fn args_words(args: &[vesper::ir::Argument], out: &mut Vec<u64>) {
    out.push(args.len() as u64);
    for a in args {
        out.push(pass_word(a.pass));
        out.push(a.value as u64);
    }
}

fn effectful_row(w: &World, row: &Effects) -> bool {
    row.tail.is_some()
        || row
            .instances
            .iter()
            .any(|e| w.effects.get(&e.name).is_some_and(|d| !d.linear))
}

/// Whether every type the IR check reads can be encoded.
/// Instruction flag: an element view `try_get` whose match binds `in`
/// (`F_VIEW_IN` in packages/vesper-ir-check/src/lib.ves).
const FLAG_VIEW_IN: u64 = 32;
/// Instruction flag: an element view `try_get_mut` whose match binds `inout`
/// (`F_VIEW_INOUT`).
const FLAG_VIEW_INOUT: u64 = 64;
const FLAG_PULSE_LEFT: u64 = 128;
const FLAG_PULSE_RIGHT: u64 = 256;
// Same high bit as @vesper/ir-check, on a parameter pass or read path count.
const MIXED_PROJECTIONS: u64 = 1 << 63;

fn supported_parameter(p: &vesper::ast::Param) -> bool {
    p.projection_passes.is_empty()
        || (p.pass == Pass::Inout
            && p.projection_passes.contains(&Pass::Inout)
            && p.projection_passes.len() == p.projections.len()
            && p.projection_passes
                .iter()
                .all(|m| matches!(m, Pass::In | Pass::Inout))
            && p.projections.iter().all(|path| !path.is_empty()))
}

fn program_encodable(w: &World, p: &vesper::ir::Program) -> bool {
    // Ownership only needs the Copy mode of named wide scalars. Keep
    // refusing literal magnitudes that do not fit the wire format.
    let encodable = |t: &Type| encodable_with(t, true);
    // Element view matches (#1173) travel as instruction flags
    // ([`FLAG_VIEW_IN`], [`FLAG_VIEW_INOUT`]).
    w.functions
        .values()
        .chain(w.effects.values().flat_map(|e| &e.ops))
        .flat_map(|f| &f.params)
        .all(supported_parameter)
        && w.adts.values().all(|a| {
            a.variants
                .iter()
                .all(|v| v.fields.iter().all(|f| encodable(&f.ty)))
        })
        && p.functions.values().all(|f| {
            f.params
                .iter()
                .all(|p| supported_parameter(p) && encodable(&p.ty))
                && f.values.values().all(encodable)
                && f.blocks
                    .iter()
                    .all(|b| b.instructions.iter().all(|i| encodable(&i.ty)))
        })
}

/// The input of `ir_check_words`: the world, then the census's IR encoding
/// (name ranks in `BTreeMap<String, _>` order, the non-linear effects, and
/// each function's parameters, bounds, captures, block parameters and
/// blocks). The world queries the Vesper `World` cannot answer yet are
/// instruction flags (census gap C10): whether an instruction can abort,
/// whether a call or handler is effectful, state actions, evidence and
/// `Never` results. `None` when a literal cannot be encoded.
///
/// The world section is [`Enc::world_lean`]: the Vesper IR check reads no
/// expression types or span tables (SH4 lane 2, #1276).
pub fn ir_input(w: &World, program: &vesper::ir::Program) -> Option<Vec<u8>> {
    if !program_encodable(w, program) {
        return None;
    }
    let mut e = Enc::default();
    let body = ir_body(&mut e, w, program);
    let world = e.world_lean(w);
    let mut tail = name_ranks(&e);
    tail.extend(body);
    Some(e.finish(&world, &tail))
}

/// [`ir_input`] as it was before SH4 lane 2: the whole world section,
/// expression types and span tables included. Kept for the before/after
/// measurement (tests/self_host_swap_inputs.rs); the IR check's answer is
/// the same.
pub fn ir_input_full(w: &World, program: &vesper::ir::Program) -> Option<Vec<u8>> {
    if !program_encodable(w, program) || !w.types.values().all(|t| encodable_with(t, true)) {
        return None;
    }
    let mut e = Enc::default();
    let body = ir_body(&mut e, w, program);
    let world = e.world(w);
    let mut tail = name_ranks(&e);
    tail.extend(body);
    Some(e.finish(&world, &tail))
}

/// Each name's rank in `BTreeMap<String, _>` order (the Rust state maps'
/// order), by name index.
fn name_ranks(e: &Enc) -> Vec<u64> {
    let mut sorted: Vec<(&String, usize)> = e
        .name_list
        .iter()
        .enumerate()
        .map(|(i, n)| (n, i))
        .collect();
    sorted.sort();
    let mut rank = vec![0u64; sorted.len()];
    for (r, (_, i)) in sorted.iter().enumerate() {
        rank[*i] = r as u64;
    }
    rank
}

/// The program part of the IR check's input (after the name ranks): the
/// non-linear effects and each function.
fn ir_body(e: &mut Enc, w: &World, program: &vesper::ir::Program) -> Vec<u64> {
    use vesper::ir::{Op, Terminator};
    let mut body = vec![];
    let nonlinear: Vec<u64> = w
        .effects
        .iter()
        .filter(|(_, d)| !d.linear)
        .map(|(n, _)| n.clone())
        .collect::<Vec<_>>()
        .iter()
        .map(|n| e.name(n))
        .collect();
    body.push(nonlinear.len() as u64);
    body.extend(nonlinear);
    body.push(program.functions.len() as u64);
    let mixed = w
        .functions
        .values()
        .chain(w.effects.values().flat_map(|e| &e.ops))
        .any(|f| f.params.iter().any(|p| !p.projection_passes.is_empty()));
    for f in program.functions.values() {
        // Match the reference validator's value-indexed call signatures,
        // including effect operations and reordered argument projections.
        let mut projected = BTreeMap::new();
        if mixed {
            for i in f.blocks.iter().flat_map(|b| &b.instructions) {
                let Op::Call { callee, args, .. } = &i.op else {
                    continue;
                };
                let sig = w.functions.get(callee).or_else(|| {
                    let (effect, op) = callee.rsplit_once("::")?;
                    w.effects.get(effect)?.ops.iter().find(|f| f.name == op)
                });
                if let Some(sig) = sig {
                    for (arg, p) in args.iter().zip(&sig.params) {
                        if !p.projection_passes.is_empty() {
                            projected.insert(arg.value, &p.projection_passes);
                        }
                    }
                }
            }
        }
        let pulse = w
            .functions
            .get(&f.name)
            .and_then(vesper::ir_check::checked_pulse_sites);
        body.push(f.params.len() as u64);
        // A lent closure's body (§4.2, #1242) borrows its captures `in`.
        let lent = w.lent_closures.get(&f.name);
        for p in &f.params {
            body.push(e.name(&p.name));
            let borrowed =
                p.pass == Pass::Sink && lent.is_some_and(|names| names.contains(&p.name));
            let pass = pass_word(if borrowed { Pass::In } else { p.pass });
            if p.projection_passes.is_empty() {
                body.push(pass);
            } else {
                body.push(pass | MIXED_PROJECTIONS);
                body.push(p.projections.len() as u64);
                for (path, mode) in p.projections.iter().zip(&p.projection_passes) {
                    body.push(pass_word(*mode));
                    path_words(e, path, &mut body);
                }
            }
            body.push(e.ty(&p.ty));
            body.push(p.span.start as u64);
            body.push(p.span.end as u64);
        }
        body.push(f.bounds.len() as u64);
        for (n, m) in &f.bounds {
            body.push(e.name(n));
            body.push(mode_word(*m));
        }
        body.push(f.external_captures.len() as u64);
        for n in &f.external_captures {
            body.push(e.name(n));
        }
        let params: Vec<u32> = f
            .blocks
            .iter()
            .flat_map(|b| b.params.iter().copied())
            .collect();
        body.push(params.len() as u64);
        for id in params {
            body.push(id as u64);
            let t = f.values.get(&id).cloned().unwrap_or(Type::Infer);
            body.push(e.ty(&t));
        }
        body.push(f.blocks.len() as u64);
        for b in &f.blocks {
            body.push(b.entry_token as u64);
            body.push(b.incoming_tokens.len() as u64);
            for (s, t) in &b.incoming_tokens {
                body.push(*s as u64);
                body.push(*t as u64);
            }
            body.push(b.outgoing_token as u64);
            body.push(b.params.len() as u64);
            for p in &b.params {
                body.push(*p as u64);
            }
            body.push(b.instructions.len() as u64);
            for i in &b.instructions {
                let span = (i.span.start, i.span.end);
                let mut flags = 0u64;
                if let Some((left, right)) = pulse {
                    if &i.span == left {
                        flags |= FLAG_PULSE_LEFT;
                    }
                    if &i.span == right {
                        flags |= FLAG_PULSE_RIGHT;
                    }
                }
                if i.fallible || w.partial_ops.contains(&span) || w.overflow_ops.contains(&span) {
                    flags |= 1;
                }
                match &i.op {
                    Op::Call { callee, .. } => {
                        let effectful = if let Some(f) = w.functions.get(callee) {
                            let vars = w.calls.get(&span).cloned().unwrap_or_default();
                            effectful_row(w, &vesper::ast::substitute_effects(&f.effects, &vars))
                        } else {
                            callee
                                .split_once("::")
                                .and_then(|(x, _)| w.effects.get(x))
                                .is_some_and(|x| !x.linear)
                        };
                        if effectful {
                            flags |= 2;
                        }
                    }
                    Op::Handle { expr, .. }
                        if w.handler_effects
                            .get(&(expr.span.start, expr.span.end))
                            .is_some_and(|r| effectful_row(w, r)) =>
                    {
                        flags |= 2;
                    }
                    _ => {}
                }
                if vesper::ir::state_action(i) {
                    flags |= 4;
                }
                if i.token.is_some() {
                    flags |= 8;
                }
                if i.ty.name() == "Never" {
                    flags |= 16;
                }
                // An element view's `try_get` (§13, `ir_check::element_views`)
                // names an element its sequence keeps owning; its match binds
                // the element with this pass.
                if matches!(i.op, Op::Seq { .. }) {
                    match w.element_views.get(&span) {
                        Some(Pass::In) => flags |= FLAG_VIEW_IN,
                        Some(Pass::Inout) => flags |= FLAG_VIEW_INOUT,
                        _ => {}
                    }
                }
                let (tin, tout) = i.token.unwrap_or((0, 0));
                body.push(i.dest as u64);
                body.push(e.ty(&i.ty));
                body.push(span.0 as u64);
                body.push(span.1 as u64);
                body.push(flags);
                body.push(tin as u64);
                body.push(tout as u64);
                let mut ops = vec![];
                let code = match &i.op {
                    Op::Constant(_) | Op::Unit | Op::Loop => 0,
                    Op::Read {
                        root,
                        path,
                        pass,
                        projections,
                    } => {
                        ops.push(e.name(root));
                        ops.push(pass_word(*pass));
                        ops.push(w.functions.contains_key(root) as u64);
                        path_words(e, path, &mut ops);
                        let modes = projected.get(&i.dest).filter(|_| !projections.is_empty());
                        let count = projections.len() as u64;
                        ops.push(if modes.is_some() {
                            count | MIXED_PROJECTIONS
                        } else {
                            count
                        });
                        for (index, p) in projections.iter().enumerate() {
                            if let Some(modes) = modes {
                                ops.push(pass_word(modes.get(index).copied().unwrap_or(*pass)));
                            }
                            path_words(e, p, &mut ops);
                        }
                        1
                    }
                    Op::Bind { pattern, value } => {
                        ops.push(*value as u64);
                        pattern_words(e, pattern, &mut ops);
                        2
                    }
                    Op::Write { place, op, value } => {
                        ops.push(*value as u64);
                        let mut parts = place.split('.');
                        ops.push(e.name(parts.next().unwrap_or("")));
                        let rest: Vec<String> = parts.map(str::to_owned).collect();
                        path_words(e, &rest, &mut ops);
                        ops.push((op == "=") as u64);
                        3
                    }
                    Op::Unary(_, v) | Op::Exit { value: v, .. } => {
                        ops.push(*v as u64);
                        4
                    }
                    Op::Binary(op, a, b) => {
                        ops.push(vesper::strings::is_comparison(op) as u64);
                        ops.push(*a as u64);
                        ops.push(*b as u64);
                        5
                    }
                    Op::Tuple(vs) => {
                        ops.push(vs.len() as u64);
                        ops.extend(vs.iter().map(|v| *v as u64));
                        6
                    }
                    Op::Data(_, fs) => {
                        ops.push(fs.len() as u64);
                        ops.extend(fs.iter().map(|(_, v)| *v as u64));
                        6
                    }
                    Op::Vector { args, .. } => {
                        ops.push(args.len() as u64);
                        ops.extend(args.iter().map(|v| *v as u64));
                        7
                    }
                    Op::Tiled { args, .. } | Op::Seq { args, .. } | Op::Fip { args, .. } => {
                        args_words(args, &mut ops);
                        8
                    }
                    Op::Project(v, _) => {
                        ops.push(*v as u64);
                        9
                    }
                    Op::Index(v, n) => {
                        ops.push(*v as u64);
                        ops.push(*n as u64);
                        10
                    }
                    Op::Call { args, .. } => {
                        args_words(args, &mut ops);
                        11
                    }
                    Op::Indirect { callee, args } => {
                        ops.push(*callee as u64);
                        args_words(args, &mut ops);
                        12
                    }
                    Op::Try(v) => {
                        ops.push(*v as u64);
                        13
                    }
                    Op::Closure { moves, .. } | Op::Handle { moves, .. } => {
                        ops.push(moves.len() as u64);
                        for p in moves {
                            ops.push(e.name(&p.root));
                            path_words(e, &p.path, &mut ops);
                        }
                        let sv = if let Op::Handle { state_value, .. } = &i.op {
                            *state_value
                        } else {
                            None
                        };
                        ops.push(sv.is_some() as u64);
                        ops.push(sv.unwrap_or(0) as u64);
                        if matches!(i.op, Op::Handle { .. }) {
                            15
                        } else {
                            14
                        }
                    }
                };
                body.push(code);
                body.extend(ops);
            }
            match &b.terminator {
                Terminator::Return(v) => {
                    body.push(0);
                    body.push(*v as u64);
                }
                Terminator::Jump { block, args } => {
                    body.push(1);
                    body.push(*block as u64);
                    body.push(args.len() as u64);
                    body.extend(args.iter().map(|v| *v as u64));
                }
                Terminator::Branch { yes, no, .. } => {
                    body.push(2);
                    body.push(*yes as u64);
                    body.push(*no as u64);
                }
                Terminator::Match { value, arms } => {
                    body.push(3);
                    body.push(arms.len() as u64);
                    body.extend(arms.iter().map(|(_, b)| *b as u64));
                    // The scrutinee (borrowed matching, #1149).
                    body.push(*value as u64);
                }
                Terminator::Unreachable => body.push(4),
            }
        }
    }
    body
}

/// Reads `ir_check_words`' result: a count, then per diagnostic its code,
/// message, span start and end, help (empty for none), and related labels
/// (count, then start, end and message each).
pub fn decode_diagnostics(words: &[u64]) -> Vec<Diagnostic> {
    let mut r = Words::new(words);
    let n = r.count();
    let mut out = Vec::with_capacity(n);
    for _ in 0..n {
        let code = r.text();
        let message = r.text();
        let start = r.next() as usize;
        let end = r.next() as usize;
        let help = r.text();
        let k = r.count();
        let related = (0..k)
            .map(|_| {
                let s = r.next() as usize;
                let e = r.next() as usize;
                DiagnosticLabel {
                    span: s..e,
                    message: r.text(),
                }
            })
            .collect();
        out.push(Diagnostic {
            code,
            message,
            span: start..end,
            related,
            help: (!help.is_empty()).then_some(help),
        });
    }
    out
}

// ------------------------------------------------------------ encode once

/// One world's encoding, built up once per compilation and sent to each
/// Vesper input in parts (self-hosting SH4 lane 2, #1276).
///
/// The per-call inputs above re-encode the world on every call: the layout
/// is called once per type the compiler lays out, so its input cost grew
/// with the number of calls. A `WorldLog` lives in the compilation's
/// `vesper::swap_input` scope instead. Its names and types are interned
/// once ([`Enc`] only appends), each ADT is encoded once, and each Vesper
/// input (a `LayoutInput` or `IrInput` value that decoded the earlier
/// parts) has a [`Cursor`] saying what it already holds. [`WorldLog::part`]
/// writes only the rest, in the format `extend_ctx` of
/// `packages/vesper-check-data/src/input.ves` reads: the new names, the new
/// types, then a world section of the ADTs (and effects) the input did not
/// have, then the call's own words.
///
/// Sections are lazy: the layout gets only the ADTs its type reaches, and
/// no swap gets the expression-type or span tables, which neither reads.
pub struct WorldLog {
    pub enc: Enc,
    box_active: bool,
    /// Each ADT's record (`Enc::adt`), once encoded; `None` when a field
    /// type cannot be encoded.
    adts: BTreeMap<String, Option<Vec<u64>>>,
    /// Every effect's (name, linear) words, once encoded.
    effects: Option<Vec<u64>>,
}

/// What one Vesper input already holds of a [`WorldLog`].
#[derive(Default)]
pub struct Cursor {
    names: usize,
    types: u64,
    type_words: usize,
    adts: BTreeSet<String>,
    effects: bool,
    /// Types whose layout part this input already had, with their index:
    /// a repeated `Layout::of` sends only the index.
    laid_out: TypeBuckets,
}

/// Which ADTs a part must carry.
pub enum Adts<'a> {
    /// Only these (the layout's reachable set).
    Only(&'a BTreeSet<&'a str>),
    /// Every ADT of the world, in name order (the IR check, whose
    /// constructor lookup takes the first ADT in name order).
    All,
}

impl WorldLog {
    pub fn new(w: &World) -> Self {
        Self {
            enc: Enc::default(),
            box_active: vesper::fip::active(w),
            adts: BTreeMap::new(),
            effects: None,
        }
    }

    /// Whether every field type of ADT `name` can be encoded, `i128` and
    /// `u128` included (memoized with its record). An IR part also passes
    /// `program_encodable`, which also checks the parameters and instructions.
    fn adt_record(&mut self, w: &World, name: &str) -> bool {
        if let Some(r) = self.adts.get(name) {
            return r.is_some();
        }
        let a = &w.adts[name];
        let ok = a
            .variants
            .iter()
            .all(|v| v.fields.iter().all(|f| encodable_with(&f.ty, true)));
        let record = ok.then(|| {
            let mut out = vec![];
            self.enc.adt(a, &mut out);
            out
        });
        self.adts.insert(name.into(), record);
        ok
    }

    /// The next part for the input at `cur`: names and types it lacks, a
    /// world section with the ADTs of `adts` it lacks (and every effect, the
    /// first time, if `effects`), then the words `tail` returns (which may
    /// intern more names and types: they are sent in this part too).
    /// `None`, with nothing sent or recorded, when an ADT cannot be encoded.
    pub fn part(
        &mut self,
        w: &World,
        cur: &mut Cursor,
        adts: Adts,
        effects: bool,
        tail: impl FnOnce(&mut Enc) -> Vec<u64>,
    ) -> Option<Vec<u8>> {
        let wanted: Vec<&str> = match adts {
            Adts::Only(set) => set
                .iter()
                .copied()
                .filter(|a| !cur.adts.contains(*a))
                .collect(),
            Adts::All => w
                .adts
                .keys()
                .map(String::as_str)
                .filter(|a| !cur.adts.contains(*a))
                .collect(),
        };
        for a in &wanted {
            if !self.adt_record(w, a) {
                return None;
            }
        }
        let send_effects = effects && !cur.effects;
        if send_effects && self.effects.is_none() {
            let mut out = vec![];
            for (name, d) in &w.effects {
                out.push(self.enc.name(name));
                out.push(d.linear as u64);
            }
            self.effects = Some(out);
        }
        let tail = tail(&mut self.enc);
        let e = &self.enc;
        let mut out: Vec<u8> = Vec::with_capacity(
            8 * (8 + tail.len() + e.type_words.len() - cur.type_words)
                + 16 * (e.name_list.len() - cur.names),
        );
        let put = |out: &mut Vec<u8>, x: u64| out.extend(x.to_le_bytes());
        put(&mut out, (e.name_list.len() - cur.names) as u64);
        for n in &e.name_list[cur.names..] {
            put(&mut out, n.len() as u64);
            out.extend(n.as_bytes());
            while !out.len().is_multiple_of(8) {
                out.push(0);
            }
        }
        put(&mut out, e.type_count - cur.types);
        for x in &e.type_words[cur.type_words..] {
            put(&mut out, *x);
        }
        put(&mut out, self.box_active as u64);
        put(&mut out, wanted.len() as u64);
        for a in &wanted {
            for x in self.adts[*a].as_ref().expect("encodable") {
                put(&mut out, *x);
            }
        }
        match (&self.effects, send_effects) {
            (Some(fx), true) => {
                put(&mut out, (fx.len() / 2) as u64);
                for x in fx {
                    put(&mut out, *x);
                }
            }
            _ => put(&mut out, 0),
        }
        // No expression types, partial or overflow spans.
        for _ in 0..3 {
            put(&mut out, 0);
        }
        for x in &tail {
            put(&mut out, *x);
        }
        cur.names = e.name_list.len();
        cur.types = e.type_count;
        cur.type_words = e.type_words.len();
        cur.adts.extend(wanted.iter().map(|a| a.to_string()));
        cur.effects |= send_effects;
        Some(out)
    }

    /// The part for one `Layout::of(w, ty)` call: the ADTs `ty` reaches,
    /// then `ty`'s index. `None` when `ty` or one of them cannot be encoded.
    pub fn layout_part(&mut self, w: &World, cur: &mut Cursor, ty: &Type) -> Option<Vec<u8>> {
        let key = type_hash(ty);
        let seen = cur
            .laid_out
            .get(&key)
            .and_then(|b| b.iter().find(|(u, _)| u == ty))
            .map(|(_, i)| *i);
        if let Some(i) = seen {
            if cur.names == self.enc.name_list.len() && cur.types == self.enc.type_count {
                // Nothing new: empty name, type and world sections, then
                // the index.
                let mut out = [0u8; 72];
                out[16..24].copy_from_slice(&(self.box_active as u64).to_le_bytes());
                out[64..72].copy_from_slice(&i.to_le_bytes());
                return Some(out.to_vec());
            }
            // Its ADTs are there already; only names or types another
            // swap interned since go first.
            return self.part(w, cur, Adts::Only(&BTreeSet::new()), false, |_| vec![i]);
        }
        // Layout answers for `i128`/`u128` too (#1329).
        if !encodable_with(ty, true) {
            return None;
        }
        let adts = reachable_adts(w, ty);
        let mut index = 0;
        let part = self.part(w, cur, Adts::Only(&adts), false, |e| {
            index = e.ty(ty);
            vec![index]
        })?;
        cur.laid_out
            .entry(key)
            .or_default()
            .push((ty.clone(), index));
        Some(part)
    }

    /// The part for one `ir_check::validate(w, program)` call: every ADT and
    /// effect the first time, then the name ranks and the program.
    pub fn ir_part(
        &mut self,
        w: &World,
        cur: &mut Cursor,
        program: &vesper::ir::Program,
    ) -> Option<Vec<u8>> {
        if !program_encodable(w, program) {
            return None;
        }
        self.part(w, cur, Adts::All, true, |e| {
            let body = ir_body(e, w, program);
            let mut tail = name_ranks(e);
            tail.extend(body);
            tail
        })
    }
}
