//! Concrete, eight-byte-aligned value layouts used by native code and its ABI.
//! Enums use a tag followed by the largest inline variant payload. Owned data
//! has no hidden reference counting or tracing header.
use crate::{ast::*, check::World};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, serde::Serialize)]
pub struct Layout {
    pub ty: Type,
    pub size: u32,
    pub kind: LayoutKind,
}
#[derive(Debug, Clone, serde::Serialize)]
pub enum LayoutKind {
    Scalar,
    Product(Vec<LayoutField>),
    Enum(Vec<LayoutVariant>),
}
#[derive(Debug, Clone, serde::Serialize)]
pub struct LayoutField {
    pub name: String,
    pub ty: Type,
    pub offset: i32,
    pub layout: Box<Layout>,
}
#[derive(Debug, Clone, serde::Serialize)]
pub struct LayoutVariant {
    pub name: String,
    pub fields: Vec<LayoutField>,
}
impl Layout {
    /// The layout of `ty`: [`rust_layout_of`], or the installed
    /// [`LayoutTable`] (the hybrid build's Vesper layout).
    pub fn of(world: &World, ty: &Type) -> Result<Self, String> {
        match LAYOUT_TABLE.get() {
            // While a `.vsys` handle drop plan runs, `Box` detection reads
            // thread-local state the Vesper layout does not see.
            Some(table) if !crate::fip::handle_drops_active() => (table.of)(world, ty),
            _ => rust_layout_of(world, ty),
        }
    }
    fn rust_of(world: &World, ty: &Type) -> Result<Self, String> {
        Self::build(
            world,
            &crate::numeric::default_type(ty),
            &mut BTreeSet::new(),
            0,
        )
    }
    fn build(
        world: &World,
        ty: &Type,
        seen: &mut BTreeSet<String>,
        depth: usize,
    ) -> Result<Self, String> {
        let w = words();
        if depth > 128 {
            return Err(
                "value layout exceeds 128 levels; use an owning indirection for recursive data"
                    .into(),
            );
        }
        // `i128` and `u128` are two words, low word first (SH2 lane 2, #1174).
        if crate::numeric::is_wide_name(ty.name())
            && matches!(ty, Type::Named(_, a) if a.is_empty())
        {
            return Ok(Self {
                ty: ty.clone(),
                size: 16,
                kind: LayoutKind::Scalar,
            });
        }
        if matches!(ty, Type::IntLiteral(_) | Type::Function { .. })
            || crate::numeric::is_scalar_name(ty.name())
            || crate::regions::is_handle_type(ty)
            || crate::tiled::is_seq_type(ty)
            || crate::seq::is_seq_type(ty)
            || crate::fip::is_box_type(world, ty)
            || *ty == Type::unit()
        {
            return Ok(Self {
                ty: ty.clone(),
                size: 8,
                kind: LayoutKind::Scalar,
            });
        }
        // A trait object is the pair `{data, vtable}` (§7.1).
        if crate::dyn_trait::is_object(ty) {
            let word = Type::named("u64");
            let mut pair = Self::build(
                world,
                &Type::Tuple(vec![word.clone(), word]),
                seen,
                depth + 1,
            )?;
            pair.ty = ty.clone();
            return Ok(pair);
        }
        // A slice is the view `{handle, start, len}` (§13).
        if crate::seq::is_slice_type(ty) {
            let word = Type::named("u64");
            let mut view = Self::build(
                world,
                &Type::Tuple(vec![word.clone(), word.clone(), word]),
                seen,
                depth + 1,
            )?;
            view.ty = ty.clone();
            return Ok(view);
        }
        if let Type::Tuple(ts) = ty {
            let mut offset = 0;
            let mut fields = vec![];
            for (i, t) in ts.iter().enumerate() {
                let l = Self::build(world, t, seen, depth + 1)?;
                fields.push(LayoutField {
                    name: i.to_string(),
                    ty: t.clone(),
                    offset,
                    layout: Box::new(l.clone()),
                });
                offset = (w.next_offset)(offset, l.size).ok_or("value layout is too large")?;
            }
            return Ok(Self {
                ty: ty.clone(),
                size: (w.product_size)(offset),
                kind: LayoutKind::Product(fields),
            });
        }
        // Vectors and masks (§14.3, lane 28) are their packed lane bytes.
        if let Some(words) = crate::vector::layout_words(ty) {
            let word = Self {
                ty: Type::named("u64"),
                size: 8,
                kind: LayoutKind::Scalar,
            };
            return Ok(Self {
                ty: ty.clone(),
                size: words * 8,
                kind: LayoutKind::Product(
                    (0..words)
                        .map(|i| LayoutField {
                            name: format!("${i}"),
                            ty: word.ty.clone(),
                            offset: (w.word_offset)(i),
                            layout: Box::new(word.clone()),
                        })
                        .collect(),
                ),
            });
        }
        // A string or string view is `{len, cap, data}` (§13 strings): the
        // header of a `ChunkSeq[u8]`, so its address is a sequence handle.
        // Capacity 0 with non-null data marks borrowed bytes (a literal's
        // static data, or a view).
        if crate::strings::is_text(ty) {
            let word = Self {
                ty: Type::named("u64"),
                size: 8,
                kind: LayoutKind::Scalar,
            };
            return Ok(Self {
                ty: ty.clone(),
                size: 24,
                kind: LayoutKind::Product(
                    ["len", "cap", "data"]
                        .iter()
                        .enumerate()
                        .map(|(i, name)| LayoutField {
                            name: (*name).into(),
                            ty: word.ty.clone(),
                            offset: (w.word_offset)(i as u32),
                            layout: Box::new(word.clone()),
                        })
                        .collect(),
                ),
            });
        }
        let Type::Named(n, args) = ty else {
            return Err(format!("native layout is not yet defined for {ty}"));
        };
        let a = world
            .adts
            .get(n)
            .ok_or_else(|| format!("native layout is not defined for {ty}"))?;
        if a.generics.len() != args.len() {
            return Err(format!("unresolved type arguments in layout of {ty}"));
        }
        let key = ty.to_string();
        if !seen.insert(key.clone()) {
            return Err(format!(
                "recursive inline layout of {ty}; an owning indirection is required"
            ));
        }
        let vars = a
            .generics
            .iter()
            .zip(args)
            .map(|(g, t)| (g.name.clone(), t.clone()))
            .collect::<BTreeMap<_, _>>();
        let mut variants = vec![];
        let mut size = 8;
        for v in &a.variants {
            let mut offset = (w.first_offset)(a.is_enum);
            let mut fields = vec![];
            for f in &v.fields {
                let t = substitute(&f.ty, &vars);
                let l = Self::build(world, &t, seen, depth + 1)?;
                fields.push(LayoutField {
                    name: f.name.clone(),
                    ty: t,
                    offset,
                    layout: Box::new(l.clone()),
                });
                offset = (w.next_offset)(offset, l.size).ok_or("value layout is too large")?;
            }
            size = (w.enum_size)(size, offset);
            variants.push(LayoutVariant {
                name: v.name.clone(),
                fields,
            });
        }
        seen.remove(&key);
        Ok(Self {
            ty: ty.clone(),
            size,
            kind: if a.is_enum {
                LayoutKind::Enum(variants)
            } else {
                LayoutKind::Product(variants.remove(0).fields)
            },
        })
    }
    pub fn aggregate(&self) -> bool {
        !matches!(self.kind, LayoutKind::Scalar)
    }
    pub fn field(&self, name: &str) -> Option<&LayoutField> {
        if let LayoutKind::Product(fs) = &self.kind {
            fs.iter().find(|f| f.name == name)
        } else {
            None
        }
    }
    pub fn variant(&self, name: &str) -> Option<(usize, &[LayoutField])> {
        match &self.kind {
            LayoutKind::Product(fs) => Some((0, fs)),
            LayoutKind::Enum(vs) => vs
                .iter()
                .enumerate()
                .find(|(_, v)| Some(v.name.as_str()) == name.rsplit("::").next())
                .map(|(i, v)| (i, v.fields.as_slice())),
            _ => None,
        }
    }
}

/// The word arithmetic of [`Layout::of`], as a function table: the swap-in
/// point of this module for the hybrid Stage 2 build (`crates/vesper-hybrid`,
/// self-hosting SH0 lane 1, #1123), which installs a Vesper object's
/// functions here before the CLI starts. Nothing in the default compiler
/// installs a table, so it always runs [`RUST_WORD_LAYOUT`].
#[derive(Debug, Clone, Copy)]
pub struct WordLayout {
    /// Offset of the first field: after the tag word of an enum, else 0.
    pub first_offset: fn(is_enum: bool) -> i32,
    /// Offset after a field of `size` bytes placed at `offset`, or `None`
    /// when it does not fit in an `i32`.
    pub next_offset: fn(offset: i32, size: u32) -> Option<i32>,
    /// Size of a product whose last field ends at `end`: at least one word.
    pub product_size: fn(end: i32) -> u32,
    /// Size of an enum so far (`size`) after a variant ending at `end`.
    pub enum_size: fn(size: u32, end: i32) -> u32,
    /// Offset of word `index` of a packed run of words.
    pub word_offset: fn(index: u32) -> i32,
}

/// The Rust implementation of [`WordLayout`], the default.
pub const RUST_WORD_LAYOUT: WordLayout = WordLayout {
    first_offset: |is_enum| if is_enum { 8 } else { 0 },
    next_offset: |offset, size| offset.checked_add(size as i32),
    product_size: |end| (end as u32).max(8),
    enum_size: |size, end| size.max(end as u32),
    word_offset: |index| (index * 8) as i32,
};

static WORD_LAYOUT: std::sync::OnceLock<WordLayout> = std::sync::OnceLock::new();

/// [`Layout::of`] as a function table: the swap-in point for the whole
/// layout in the hybrid Stage 2 build (self-hosting SH2 lane 5, #1177),
/// which installs `@vesper/check-layout` here. Nothing in the default
/// compiler installs one, so it always runs [`rust_layout_of`]. An installed
/// `of` must return exactly what [`rust_layout_of`] returns (the hybrid's
/// tests check it).
#[derive(Debug, Clone, Copy)]
pub struct LayoutTable {
    /// [`Layout::of`].
    pub of: fn(&World, &Type) -> Result<Layout, String>,
}

static LAYOUT_TABLE: std::sync::OnceLock<LayoutTable> = std::sync::OnceLock::new();

/// Replace the Rust layout ([`rust_layout_of`]) for the rest of the process.
/// Only the first call takes effect; a later one returns its table back.
pub fn install_layout(table: LayoutTable) -> Result<(), LayoutTable> {
    LAYOUT_TABLE.set(table)
}

/// [`Layout::of`] by the Rust layout, whatever table is installed.
pub fn rust_layout_of(world: &World, ty: &Type) -> Result<Layout, String> {
    Layout::rust_of(world, ty)
}

/// Replace [`RUST_WORD_LAYOUT`] for the rest of the process. Only the first
/// call takes effect; a later one returns its table back.
pub fn install_word_layout(table: WordLayout) -> Result<(), WordLayout> {
    WORD_LAYOUT.set(table)
}

fn words() -> &'static WordLayout {
    WORD_LAYOUT.get().unwrap_or(&RUST_WORD_LAYOUT)
}

pub fn decode(world: &World, ty: &Type, bytes: &[u8]) -> Result<crate::runtime::Value, String> {
    decode_value(world, ty, bytes, true)
}

pub(crate) fn decode_constant(
    world: &World,
    ty: &Type,
    bytes: &[u8],
) -> Result<crate::runtime::Value, String> {
    decode_value(world, ty, bytes, false)
}

fn decode_value(
    world: &World,
    ty: &Type,
    bytes: &[u8],
    allow_native_pointers: bool,
) -> Result<crate::runtime::Value, String> {
    use crate::runtime::Value;
    let layout = Layout::of(world, ty)?;
    if bytes.len() < layout.size as usize {
        return Err("native result buffer is too short".into());
    }
    let word = || u64::from_ne_bytes(bytes[..8].try_into().unwrap());
    if let Some(inner_ty) = crate::fip::box_inner(world, ty) {
        if !allow_native_pointers {
            return Err("constant data cannot contain a native Box pointer".into());
        }
        let ptr = word() as *const u8;
        if ptr.is_null() {
            return Err("null native Box pointer".into());
        }
        let inner_layout = Layout::of(world, inner_ty)?;
        let slice = unsafe { std::slice::from_raw_parts(ptr, inner_layout.size as usize) };
        let inner_val = decode(world, inner_ty, slice)?;
        let mut fields = BTreeMap::new();
        fields.insert("0".into(), inner_val);
        return Ok(Value::Data {
            ty: crate::fip::BOX_TYPE.into(),
            constructor: crate::fip::BOX_TYPE.into(),
            fields,
            resource_identity: None,
        });
    }
    if let Some(value) = crate::vector::decode(ty, bytes) {
        return Ok(value);
    }
    if crate::strings::is_text(ty) {
        if !allow_native_pointers {
            return Err("constant data cannot contain a native string pointer".into());
        }
        let length = usize::try_from(word()).map_err(|_| "invalid native string length")?;
        let data = u64::from_ne_bytes(bytes[16..24].try_into().unwrap()) as *const u8;
        if length == 0 {
            return Ok(Value::String(String::new()));
        }
        if data.is_null() || length > isize::MAX as usize {
            return Err("invalid native string".into());
        }
        // SAFETY: a native string's `data` holds `len` initialized bytes
        // while the code that produced it is alive, as for a `Box` above.
        let text = unsafe { std::slice::from_raw_parts(data, length) };
        return String::from_utf8(text.to_vec())
            .map(Value::String)
            .map_err(|_| "invalid native UTF-8 string".into());
    }
    match &layout.kind {
        LayoutKind::Scalar => Ok(match ty.name() {
            "f64" => Value::Float(f64::from_bits(word())),
            // An f32 is the low half of its word.
            "f32" => Value::Float32(f32::from_bits(word() as u32)),
            "bool" => Value::Bool(word() != 0),
            n if crate::numeric::is_wide_name(n) => {
                let low = u128::from(word());
                let high = u128::from(u64::from_ne_bytes(
                    bytes
                        .get(8..16)
                        .ok_or("truncated native 128-bit integer")?
                        .try_into()
                        .unwrap(),
                ));
                crate::runtime::integer_from_pattern(
                    crate::numeric::IntegerKind::from_name(n).unwrap(),
                    low | (high << 64),
                )
            }
            n if crate::numeric::IntegerKind::from_name(n).is_some() => {
                crate::runtime::integer_from_word(
                    crate::numeric::IntegerKind::from_name(n).unwrap(),
                    word(),
                )
            }
            _ => {
                if *ty == Type::unit() || ty.name() == "Unit" {
                    Value::Tuple(vec![])
                } else {
                    Value::Int(word() as i64)
                }
            }
        }),
        LayoutKind::Product(fields) => {
            let mut values = BTreeMap::new();
            for f in fields {
                values.insert(
                    f.name.clone(),
                    decode_value(
                        world,
                        &f.ty,
                        &bytes[f.offset as usize..],
                        allow_native_pointers,
                    )?,
                );
            }
            Ok(if matches!(ty, Type::Tuple(_)) {
                Value::Tuple(
                    fields
                        .iter()
                        .map(|f| values.remove(&f.name).unwrap())
                        .collect(),
                )
            } else {
                Value::Data {
                    ty: ty.name().into(),
                    constructor: ty.name().into(),
                    fields: values,
                    resource_identity: None,
                }
            })
        }
        LayoutKind::Enum(variants) => {
            let v = variants
                .get(word() as usize)
                .ok_or("invalid native enum discriminant")?;
            let mut fields = BTreeMap::new();
            for f in &v.fields {
                fields.insert(
                    f.name.clone(),
                    decode_value(
                        world,
                        &f.ty,
                        &bytes[f.offset as usize..],
                        allow_native_pointers,
                    )?,
                );
            }
            Ok(Value::Data {
                ty: ty.name().into(),
                constructor: v.name.clone(),
                fields,
                resource_identity: None,
            })
        }
    }
}
