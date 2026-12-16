//! Vesper Bridge wire-layout validation and safe byte-oriented views.
//!
//! Explicit-endian integers are byte-aligned wire wrappers. Native-endian
//! integers retain natural alignment. This distinction permits the specified
//! 61-byte Kafka header without permitting unaligned Rust integer references.
//! Layout compilation rejects implicit internal and tail padding. Successful
//! view construction performs only length/alignment checks and allocates no
//! memory; padding canonicality is a separate explicit validation operation.
//!
//! `unsafe` is denied crate-wide. The one exception is the gated, commented
//! `isolation::hw` module (Linux x86_64 PKU, Linux AArch64 POE).
#![deny(unsafe_code)]

pub mod isolation;
#[cfg(vesper_port)]
mod port;
pub mod sys;

/// BLAKE3 of `bytes`: the Vesper port where the host builds one, the `blake3`
/// crate otherwise (wasm32, and the differential's reference).
pub(crate) fn blake3_digest(bytes: &[u8]) -> [u8; blake3::OUT_LEN] {
    #[cfg(vesper_port)]
    {
        port::blake3(bytes)
    }
    #[cfg(not(vesper_port))]
    {
        blake3_reference(bytes)
    }
}

#[cfg(any(not(vesper_port), test))]
fn blake3_reference(bytes: &[u8]) -> [u8; blake3::OUT_LEN] {
    *blake3::hash(bytes).as_bytes()
}

use std::{collections::BTreeMap, fmt};

/// Bits in one byte of a wire buffer.
pub(crate) const BITS_PER_BYTE: usize = u8::BITS as usize;
/// Bits of the `u64` carrier that wire integers and raw foreign values travel in.
pub(crate) const CARRIER_BITS: u32 = u64::BITS;
/// The integer widths a wire field may declare.
#[cfg(any(not(vesper_port), test))]
const WIRE_INTEGER_BITS: [u16; 4] = [8, 16, 32, 64];
/// Deepest chain of nested wire structs `Registry::compile` follows.
#[cfg(any(not(vesper_port), test))]
const MAX_LAYOUT_DEPTH: usize = 128;
/// Fields `Registry::compile` visits, counting every nested expansion.
#[cfg(any(not(vesper_port), test))]
const LAYOUT_FIELD_BUDGET: usize = 65_536;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Endian {
    Native,
    Little,
    Big,
}
impl Endian {
    fn little(self) -> bool {
        self == Self::Little || (self == Self::Native && cfg!(target_endian = "little"))
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Integer {
    pub bits: u16,
    pub signed: bool,
    pub endian: Endian,
}
impl Integer {
    pub const fn unsigned(bits: u16, endian: Endian) -> Self {
        Self {
            bits,
            signed: false,
            endian,
        }
    }
    pub const fn signed(bits: u16, endian: Endian) -> Self {
        Self {
            bits,
            signed: true,
            endian,
        }
    }
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WireType {
    Integer(Integer),
    ByteArray(usize),
    ZeroPad(usize),
    Struct(String),
    Bool,
    SparseEnum,
    Unsupported(String),
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Field {
    pub name: String,
    pub ty: WireType,
}
impl Field {
    pub fn new(name: impl Into<String>, ty: WireType) -> Self {
        Self {
            name: name.into(),
            ty,
        }
    }
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Declaration {
    pub name: String,
    pub fields: Vec<Field>,
}
impl Declaration {
    pub fn new(name: impl Into<String>, fields: Vec<Field>) -> Self {
        Self {
            name: name.into(),
            fields,
        }
    }
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LayoutErrorKind {
    DuplicateDeclaration,
    DuplicateField,
    EmptyName,
    UnknownStruct(String),
    RecursiveStruct(Vec<String>),
    DepthLimit,
    ComplexityLimit,
    InvalidIntegerWidth(u16),
    UnsupportedType(String),
    ImplicitPadding {
        offset: usize,
        alignment: usize,
        suggested_bytes: usize,
    },
    SizeOverflow,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LayoutError {
    pub record: String,
    pub field: Option<String>,
    pub kind: LayoutErrorKind,
}
impl fmt::Display for LayoutError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "wire layout {}", self.record)?;
        if let Some(field) = &self.field {
            write!(f, ".{field}")?;
        }
        match &self.kind {
            LayoutErrorKind::ImplicitPadding {
                offset,
                alignment,
                suggested_bytes,
            } => write!(
                f,
                ": offset {offset} requires alignment {alignment}; add explicit ZeroPad[{suggested_bytes}]"
            ),
            other => write!(f, ": {other:?}"),
        }
    }
}
impl std::error::Error for LayoutError {}
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FieldKind {
    Integer(Integer),
    Bytes,
    Padding,
    Struct(Box<WireLayout>),
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldLayout {
    name: String,
    offset: usize,
    size: usize,
    alignment: usize,
    kind: FieldKind,
}
impl FieldLayout {
    pub fn name(&self) -> &str {
        &self.name
    }
    pub fn offset(&self) -> usize {
        self.offset
    }
    pub fn size(&self) -> usize {
        self.size
    }
    pub fn alignment(&self) -> usize {
        self.alignment
    }
    pub fn kind(&self) -> &FieldKind {
        &self.kind
    }
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WireLayout {
    name: String,
    size: usize,
    alignment: usize,
    fields: Vec<FieldLayout>,
}
impl WireLayout {
    pub fn name(&self) -> &str {
        &self.name
    }
    pub fn size(&self) -> usize {
        self.size
    }
    pub fn alignment(&self) -> usize {
        self.alignment
    }
    pub fn fields(&self) -> &[FieldLayout] {
        &self.fields
    }
    pub fn field(&self, name: &str) -> Option<&FieldLayout> {
        self.fields.iter().find(|f| f.name == name)
    }
    fn locate(&self, path: &[&str]) -> Result<(usize, &FieldLayout), ViewError> {
        let mut layout = self;
        let mut offset = 0;
        let Some((last, parents)) = path.split_last() else {
            return Err(ViewError::EmptyPath);
        };
        for name in parents {
            let field = layout
                .field(name)
                .ok_or_else(|| ViewError::UnknownField((*name).into()))?;
            offset += field.offset;
            let FieldKind::Struct(nested) = &field.kind else {
                return Err(ViewError::ExpectedStruct);
            };
            layout = nested;
        }
        let field = layout
            .field(last)
            .ok_or_else(|| ViewError::UnknownField((*last).into()))?;
        Ok((offset + field.offset, field))
    }
    /// Padding bytes have no value semantics. This comparison ignores them,
    /// including nonzero padding in externally supplied initialized byte slices.
    pub fn semantic_eq(&self, left: &[u8], right: &[u8]) -> Result<bool, ViewError> {
        let left = view_wire(self, left)?;
        let right = view_wire(self, right)?;
        Ok(self.equal_bytes(left.bytes, right.bytes))
    }
    fn equal_bytes(&self, left: &[u8], right: &[u8]) -> bool {
        self.fields.iter().all(|field| {
            let range = field.offset..field.offset + field.size;
            match &field.kind {
                FieldKind::Padding => true,
                FieldKind::Struct(nested) => {
                    nested.equal_bytes(&left[range.clone()], &right[range])
                }
                _ => left[range.clone()] == right[range],
            }
        })
    }
    fn check_bytes(&self, bytes: &[u8]) -> Result<(), ViewError> {
        if bytes.len() < self.size {
            return Err(ViewError::ShortBuffer {
                needed: self.size,
                actual: bytes.len(),
            });
        }
        if !(bytes.as_ptr() as usize).is_multiple_of(self.alignment) {
            return Err(ViewError::Misaligned {
                required: self.alignment,
            });
        }
        Ok(())
    }
    fn check_padding(&self, bytes: &[u8], base: usize) -> Result<(), ViewError> {
        for field in &self.fields {
            let range = field.offset..field.offset + field.size;
            match &field.kind {
                FieldKind::Padding => {
                    if let Some(index) = bytes[range.clone()].iter().position(|b| *b != 0) {
                        return Err(ViewError::NonZeroPadding {
                            offset: base + field.offset + index,
                        });
                    }
                }
                FieldKind::Struct(nested) => {
                    nested.check_padding(&bytes[range], base + field.offset)?
                }
                _ => (),
            }
        }
        Ok(())
    }
}

/// Nominal declarations are checked together; recursive wire storage is rejected.
pub struct Registry {
    declarations: BTreeMap<String, Declaration>,
}
impl Registry {
    pub fn new(declarations: impl IntoIterator<Item = Declaration>) -> Result<Self, LayoutError> {
        #[cfg(vesper_port)]
        {
            let declarations: Vec<Declaration> = declarations.into_iter().collect();
            port::registry_check(&declarations)?;
            Ok(Self {
                declarations: declarations
                    .into_iter()
                    .map(|declaration| (declaration.name.clone(), declaration))
                    .collect(),
            })
        }
        #[cfg(not(vesper_port))]
        {
            Self::new_reference(declarations)
        }
    }
    #[cfg(any(not(vesper_port), test))]
    fn new_reference(
        declarations: impl IntoIterator<Item = Declaration>,
    ) -> Result<Self, LayoutError> {
        let mut result = BTreeMap::new();
        for declaration in declarations {
            if declaration.name.is_empty() {
                return Err(LayoutError {
                    record: declaration.name,
                    field: None,
                    kind: LayoutErrorKind::EmptyName,
                });
            }
            if result.contains_key(&declaration.name) {
                return Err(LayoutError {
                    record: declaration.name,
                    field: None,
                    kind: LayoutErrorKind::DuplicateDeclaration,
                });
            }
            result.insert(declaration.name.clone(), declaration);
        }
        Ok(Self {
            declarations: result,
        })
    }
    pub fn compile(&self, root: &str) -> Result<WireLayout, LayoutError> {
        #[cfg(vesper_port)]
        {
            let declarations: Vec<&Declaration> = self.declarations.values().collect();
            port::compile_layout(&declarations, root)
        }
        #[cfg(not(vesper_port))]
        {
            self.compile_reference(root)
        }
    }
    #[cfg(any(not(vesper_port), test))]
    fn compile_reference(&self, root: &str) -> Result<WireLayout, LayoutError> {
        let mut budget = LAYOUT_FIELD_BUDGET;
        self.visit(root, &mut Vec::new(), &mut budget)
    }
    #[cfg(any(not(vesper_port), test))]
    fn visit(
        &self,
        name: &str,
        visiting: &mut Vec<String>,
        budget: &mut usize,
    ) -> Result<WireLayout, LayoutError> {
        let error = |field: Option<&str>, kind| LayoutError {
            record: name.into(),
            field: field.map(str::to_owned),
            kind,
        };
        if visiting.iter().any(|n| n == name) {
            let mut cycle = visiting.clone();
            cycle.push(name.into());
            return Err(error(None, LayoutErrorKind::RecursiveStruct(cycle)));
        }
        if visiting.len() >= MAX_LAYOUT_DEPTH {
            return Err(error(None, LayoutErrorKind::DepthLimit));
        }
        let declaration = self
            .declarations
            .get(name)
            .ok_or_else(|| error(None, LayoutErrorKind::UnknownStruct(name.into())))?;
        visiting.push(name.into());
        let mut size = 0usize;
        let mut alignment = 1usize;
        let mut fields = Vec::new();
        let mut names = std::collections::BTreeSet::new();
        for field in &declaration.fields {
            if *budget == 0 {
                return Err(error(Some(&field.name), LayoutErrorKind::ComplexityLimit));
            }
            *budget -= 1;
            if field.name.is_empty() {
                return Err(error(Some(&field.name), LayoutErrorKind::EmptyName));
            }
            if !names.insert(&field.name) {
                return Err(error(Some(&field.name), LayoutErrorKind::DuplicateField));
            }
            let (field_size, field_align, kind) = match &field.ty {
                WireType::Integer(integer) => {
                    if !WIRE_INTEGER_BITS.contains(&integer.bits) {
                        return Err(error(
                            Some(&field.name),
                            LayoutErrorKind::InvalidIntegerWidth(integer.bits),
                        ));
                    }
                    let width = integer.bits as usize / BITS_PER_BYTE;
                    (
                        width,
                        if integer.endian == Endian::Native {
                            width
                        } else {
                            1
                        },
                        FieldKind::Integer(*integer),
                    )
                }
                WireType::ByteArray(n) => (*n, 1, FieldKind::Bytes),
                WireType::ZeroPad(n) => (*n, 1, FieldKind::Padding),
                WireType::Struct(n) => {
                    let layout = self.visit(n, visiting, budget)?;
                    (
                        layout.size,
                        layout.alignment,
                        FieldKind::Struct(Box::new(layout)),
                    )
                }
                WireType::Bool => {
                    return Err(error(
                        Some(&field.name),
                        LayoutErrorKind::UnsupportedType(
                            "bool does not admit every bit pattern".into(),
                        ),
                    ));
                }
                WireType::SparseEnum => {
                    return Err(error(
                        Some(&field.name),
                        LayoutErrorKind::UnsupportedType(
                            "sparse enum does not admit every bit pattern".into(),
                        ),
                    ));
                }
                WireType::Unsupported(n) => {
                    return Err(error(
                        Some(&field.name),
                        LayoutErrorKind::UnsupportedType(n.clone()),
                    ));
                }
            };
            if !size.is_multiple_of(field_align) {
                return Err(error(
                    Some(&field.name),
                    LayoutErrorKind::ImplicitPadding {
                        offset: size,
                        alignment: field_align,
                        suggested_bytes: field_align - size % field_align,
                    },
                ));
            }
            let offset = size;
            size = size
                .checked_add(field_size)
                .ok_or_else(|| error(Some(&field.name), LayoutErrorKind::SizeOverflow))?;
            alignment = alignment.max(field_align);
            fields.push(FieldLayout {
                name: field.name.clone(),
                offset,
                size: field_size,
                alignment: field_align,
                kind,
            });
        }
        if !size.is_multiple_of(alignment) {
            return Err(error(
                None,
                LayoutErrorKind::ImplicitPadding {
                    offset: size,
                    alignment,
                    suggested_bytes: alignment - size % alignment,
                },
            ));
        }
        visiting.pop();
        Ok(WireLayout {
            name: name.into(),
            size,
            alignment,
            fields,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ViewError {
    ShortBuffer { needed: usize, actual: usize },
    Misaligned { required: usize },
    EmptyPath,
    UnknownField(String),
    ExpectedStruct,
    ExpectedInteger,
    ExpectedBytes,
    SignednessMismatch,
    OutOfRange,
    NonZeroPadding { offset: usize },
}
impl fmt::Display for ViewError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "wire view: {self:?}")
    }
}
impl std::error::Error for ViewError {}

#[derive(Clone, Copy)]
pub struct WireView<'layout, 'bytes> {
    layout: &'layout WireLayout,
    bytes: &'bytes [u8],
}
pub struct WireViewMut<'layout, 'bytes> {
    layout: &'layout WireLayout,
    bytes: &'bytes mut [u8],
}
/// Borrow only the checked header prefix; extra bytes are not part of the view.
pub fn view_wire<'l, 'b>(
    layout: &'l WireLayout,
    bytes: &'b [u8],
) -> Result<WireView<'l, 'b>, ViewError> {
    layout.check_bytes(bytes)?;
    Ok(WireView {
        layout,
        bytes: &bytes[..layout.size],
    })
}
pub fn split_wire<'l, 'b>(
    layout: &'l WireLayout,
    bytes: &'b [u8],
) -> Result<(WireView<'l, 'b>, &'b [u8]), ViewError> {
    layout.check_bytes(bytes)?;
    let (header, payload) = bytes.split_at(layout.size);
    Ok((
        WireView {
            layout,
            bytes: header,
        },
        payload,
    ))
}
pub fn split_wire_mut<'l, 'b>(
    layout: &'l WireLayout,
    bytes: &'b mut [u8],
) -> Result<(WireViewMut<'l, 'b>, &'b mut [u8]), ViewError> {
    layout.check_bytes(bytes)?;
    let (header, payload) = bytes.split_at_mut(layout.size);
    Ok((
        WireViewMut {
            layout,
            bytes: header,
        },
        payload,
    ))
}
/// Construct an all-zero valid value, including explicit padding, in place.
pub fn initialize_wire<'l, 'b>(
    layout: &'l WireLayout,
    bytes: &'b mut [u8],
) -> Result<(WireViewMut<'l, 'b>, &'b mut [u8]), ViewError> {
    let (view, payload) = split_wire_mut(layout, bytes)?;
    view.bytes.fill(0);
    Ok((view, payload))
}
impl<'l, 'b> WireView<'l, 'b> {
    pub fn layout(&self) -> &'l WireLayout {
        self.layout
    }
    pub fn as_bytes(&self) -> &'b [u8] {
        self.bytes
    }
    pub fn validate_padding(&self) -> Result<(), ViewError> {
        self.layout.check_padding(self.bytes, 0)
    }
    pub fn bytes(&self, path: &[&str]) -> Result<&'b [u8], ViewError> {
        let (offset, field) = self.layout.locate(path)?;
        if field.kind != FieldKind::Bytes {
            return Err(ViewError::ExpectedBytes);
        }
        Ok(&self.bytes[offset..offset + field.size])
    }
    pub fn project(&self, path: &[&str]) -> Result<WireView<'l, 'b>, ViewError> {
        let (offset, field) = self.layout.locate(path)?;
        let FieldKind::Struct(layout) = &field.kind else {
            return Err(ViewError::ExpectedStruct);
        };
        view_wire(layout, &self.bytes[offset..offset + field.size])
    }
    fn integer(&self, path: &[&str]) -> Result<(Integer, u64), ViewError> {
        let (offset, field) = self.layout.locate(path)?;
        let FieldKind::Integer(integer) = field.kind else {
            return Err(ViewError::ExpectedInteger);
        };
        let bytes = &self.bytes[offset..offset + field.size];
        let mut value = 0;
        for (i, byte) in bytes.iter().enumerate() {
            let shift = if integer.endian.little() {
                i
            } else {
                bytes.len() - i - 1
            } * BITS_PER_BYTE;
            value |= u64::from(*byte) << shift;
        }
        Ok((integer, value))
    }
    pub fn read_u64(&self, path: &[&str]) -> Result<u64, ViewError> {
        let (integer, value) = self.integer(path)?;
        if integer.signed {
            Err(ViewError::SignednessMismatch)
        } else {
            Ok(value)
        }
    }
    pub fn read_i64(&self, path: &[&str]) -> Result<i64, ViewError> {
        let (integer, value) = self.integer(path)?;
        if !integer.signed {
            return Err(ViewError::SignednessMismatch);
        }
        let shift = CARRIER_BITS - u32::from(integer.bits);
        Ok(((value << shift) as i64) >> shift)
    }
}
impl<'l> WireViewMut<'l, '_> {
    pub fn layout(&self) -> &'l WireLayout {
        self.layout
    }
    pub fn as_view(&self) -> WireView<'l, '_> {
        WireView {
            layout: self.layout,
            bytes: self.bytes,
        }
    }
    pub fn as_bytes(&self) -> &[u8] {
        self.bytes
    }
    pub fn validate_padding(&self) -> Result<(), ViewError> {
        self.as_view().validate_padding()
    }
    pub fn read_u64(&self, path: &[&str]) -> Result<u64, ViewError> {
        self.as_view().read_u64(path)
    }
    pub fn read_i64(&self, path: &[&str]) -> Result<i64, ViewError> {
        self.as_view().read_i64(path)
    }
    pub fn bytes_mut(&mut self, path: &[&str]) -> Result<&mut [u8], ViewError> {
        let (offset, field) = self.layout.locate(path)?;
        if field.kind != FieldKind::Bytes {
            return Err(ViewError::ExpectedBytes);
        }
        Ok(&mut self.bytes[offset..offset + field.size])
    }
    pub fn project_mut(&mut self, path: &[&str]) -> Result<WireViewMut<'l, '_>, ViewError> {
        let (offset, field) = self.layout.locate(path)?;
        let FieldKind::Struct(layout) = &field.kind else {
            return Err(ViewError::ExpectedStruct);
        };
        let (view, _) = split_wire_mut(layout, &mut self.bytes[offset..offset + field.size])?;
        Ok(view)
    }
    fn write_integer(&mut self, offset: usize, integer: Integer, value: u64) {
        let size = integer.bits as usize / BITS_PER_BYTE;
        for i in 0..size {
            let shift = if integer.endian.little() {
                i
            } else {
                size - i - 1
            } * BITS_PER_BYTE;
            self.bytes[offset + i] = (value >> shift) as u8;
        }
    }
    pub fn write_u64(&mut self, path: &[&str], value: u64) -> Result<(), ViewError> {
        let (offset, field) = self.layout.locate(path)?;
        let FieldKind::Integer(integer) = field.kind else {
            return Err(ViewError::ExpectedInteger);
        };
        if integer.signed {
            return Err(ViewError::SignednessMismatch);
        }
        if u32::from(integer.bits) < CARRIER_BITS && value >= 1u64 << integer.bits {
            return Err(ViewError::OutOfRange);
        }
        self.write_integer(offset, integer, value);
        Ok(())
    }
    pub fn write_i64(&mut self, path: &[&str], value: i64) -> Result<(), ViewError> {
        let (offset, field) = self.layout.locate(path)?;
        let FieldKind::Integer(integer) = field.kind else {
            return Err(ViewError::ExpectedInteger);
        };
        if !integer.signed {
            return Err(ViewError::SignednessMismatch);
        }
        let shift = CARRIER_BITS - u32::from(integer.bits);
        if (value << shift) >> shift != value {
            return Err(ViewError::OutOfRange);
        }
        self.write_integer(offset, integer, value as u64);
        Ok(())
    }
}

#[cfg(all(test, vesper_port))]
mod blake3_differential {
    use super::{blake3_digest, blake3_reference};

    /// Every length up to here is hashed: it crosses the 64-byte block and the
    /// 1024-byte chunk boundaries and the first parent nodes.
    const EXHAUSTIVE_LEN: usize = 4200;
    /// Longer inputs: tree shapes around powers of two chunks.
    const LONG_LENS: [usize; 8] = [8191, 8192, 8193, 16384, 31745, 65536, 65537, 100_000];
    /// Linear congruential step that fills the inputs.
    const FILL_MUL: u64 = 6364136223846793005;
    const FILL_ADD: u64 = 1442695040888963407;
    const FILL_SHIFT: u32 = 33;
    /// Calls in one timed ABBA window, epochs, and the input length hashed.
    const ABBA_WINDOW_CALLS: usize = 200;
    const ABBA_EPOCHS: usize = 12;
    const ABBA_LEN: usize = 4096;

    fn input(len: usize) -> Vec<u8> {
        let mut state = len as u64 ^ FILL_ADD;
        (0..len)
            .map(|_| {
                state = state.wrapping_mul(FILL_MUL).wrapping_add(FILL_ADD);
                (state >> FILL_SHIFT) as u8
            })
            .collect()
    }

    #[test]
    fn blake3_matches_the_rust_crate() {
        let mut cases = 0u64;
        let mut differences = 0u64;
        for len in (0..=EXHAUSTIVE_LEN).chain(LONG_LENS) {
            let data = input(len);
            cases += 1;
            differences += u64::from(blake3_digest(&data) != blake3_reference(&data));
        }
        println!("flip-gate differential differences={differences} cases={cases}");
        assert_eq!(differences, 0, "the Vesper BLAKE3 differs from the crate");
    }

    fn window(f: impl Fn()) -> u64 {
        let start = std::time::Instant::now();
        for _ in 0..ABBA_WINDOW_CALLS {
            f();
        }
        (start.elapsed().as_nanos() as u64).max(1)
    }

    #[test]
    #[ignore = "timing; ABBA benchmark"]
    fn abba_blake3() {
        let data = input(ABBA_LEN);
        let rust = || {
            std::hint::black_box(blake3_reference(std::hint::black_box(&data)));
        };
        let vesper = || {
            std::hint::black_box(blake3_digest(std::hint::black_box(&data)));
        };
        rust();
        vesper();
        let mut pairs = Vec::with_capacity(ABBA_EPOCHS);
        for _ in 0..ABBA_EPOCHS {
            let (r1, v1, v2, r2) = (window(rust), window(vesper), window(vesper), window(rust));
            pairs.push(format!("{}:{}", r1 + r2, v1 + v2));
        }
        println!("flip-gate pairs blake3 {}", pairs.join(" "));
    }
}

#[cfg(all(test, vesper_port))]
mod layout_differential {
    use super::*;

    /// Linear congruential step that drives the random registries.
    const FILL_MUL: u64 = 6364136223846793005;
    const FILL_ADD: u64 = 1442695040888963407;
    const FILL_SHIFT: u32 = 33;
    /// Random registries, and the shape of each.
    const RANDOM_REGISTRIES: usize = 4000;
    const MAX_DECLARATIONS: u64 = 6;
    const MAX_FIELDS: u64 = 7;
    /// Names the random declarations and fields draw from; the pools repeat
    /// names on purpose so duplicates appear.
    const DECLARATION_NAMES: [&str; 6] = ["a", "b", "c", "d", "e", "f"];
    const FIELD_NAMES: [&str; 8] = ["f0", "f1", "f2", "f3", "f4", "f5", "f6", "f7"];
    /// Integer widths the generator draws, valid and not.
    const GENERATED_BITS: [u16; 7] = [8, 16, 32, 64, 64, 7, 12];
    /// One in this many names, types or widths is the unusual one.
    const ODD_ONE_IN: u64 = 13;
    /// Structs chained to hit the depth limit, just under and over it.
    const DEEP_CHAIN: [usize; 3] = [127, 128, 129];
    /// Fields of the two layers whose expansion exceeds the field budget.
    const WIDE_FIELDS: usize = 300;
    /// Fields, registries and compiles of one timed ABBA window.
    const ABBA_WINDOW_CALLS: usize = 200;
    const ABBA_EPOCHS: usize = 12;
    const ABBA_FIELDS: usize = 24;
    /// At least this share (percent) of the random registries compile for
    /// some root, so the comparison is not only about errors.
    const MIN_COMPILING_PERCENT: u64 = 5;
    const PERCENT: u64 = 100;

    struct Rng(u64);
    impl Rng {
        fn next(&mut self, below: u64) -> u64 {
            self.0 = self.0.wrapping_mul(FILL_MUL).wrapping_add(FILL_ADD);
            (self.0 >> FILL_SHIFT) % below
        }
    }

    fn integer(bits: u16, signed: bool, endian: Endian) -> WireType {
        WireType::Integer(Integer {
            bits,
            signed,
            endian,
        })
    }

    fn le(bits: u16) -> WireType {
        integer(bits, false, Endian::Little)
    }

    fn random_type(rng: &mut Rng) -> WireType {
        let odd = rng.next(ODD_ONE_IN) == 0;
        match rng.next(10) {
            0..=3 => {
                let bits = GENERATED_BITS[rng.next(GENERATED_BITS.len() as u64) as usize];
                let endian = match rng.next(3) {
                    0 => Endian::Native,
                    1 => Endian::Little,
                    _ => Endian::Big,
                };
                integer(bits, rng.next(2) == 0, endian)
            }
            4 | 5 => WireType::ByteArray(rng.next(9) as usize),
            6 => WireType::ZeroPad(rng.next(5) as usize),
            7 | 8 => {
                let name = if odd {
                    "missing"
                } else {
                    DECLARATION_NAMES[rng.next(MAX_DECLARATIONS) as usize]
                };
                WireType::Struct(name.into())
            }
            _ => match rng.next(3) {
                0 => WireType::Bool,
                1 => WireType::SparseEnum,
                _ => WireType::Unsupported("float".into()),
            },
        }
    }

    fn random_registry(rng: &mut Rng) -> Vec<Declaration> {
        let count = 1 + rng.next(MAX_DECLARATIONS);
        (0..count)
            .map(|i| {
                let name = if rng.next(ODD_ONE_IN) == 0 {
                    DECLARATION_NAMES[rng.next(MAX_DECLARATIONS) as usize]
                } else if rng.next(ODD_ONE_IN) == 0 {
                    ""
                } else {
                    DECLARATION_NAMES[i as usize]
                };
                let fields = (0..rng.next(MAX_FIELDS))
                    .map(|k| {
                        let field = if rng.next(ODD_ONE_IN) == 0 {
                            FIELD_NAMES[rng.next(FIELD_NAMES.len() as u64) as usize]
                        } else if rng.next(ODD_ONE_IN) == 0 {
                            ""
                        } else {
                            FIELD_NAMES[k as usize]
                        };
                        Field::new(field, random_type(rng))
                    })
                    .collect();
                Declaration::new(name, fields)
            })
            .collect()
    }

    fn fixed_registries() -> Vec<Vec<Declaration>> {
        let header = Declaration::new(
            "header",
            vec![
                Field::new("magic", le(32)),
                Field::new("length", integer(16, true, Endian::Big)),
                Field::new("flags", WireType::ByteArray(2)),
            ],
        );
        let outer = |inner: &str| {
            Declaration::new(
                "outer",
                vec![
                    Field::new("h", WireType::Struct(inner.into())),
                    Field::new("tail", integer(64, false, Endian::Native)),
                ],
            )
        };
        let chain = |length: usize| -> Vec<Declaration> {
            (0..length)
                .map(|i| {
                    let fields = if i + 1 < length {
                        vec![Field::new("next", WireType::Struct(format!("s{}", i + 1)))]
                    } else {
                        vec![Field::new("leaf", le(8))]
                    };
                    Declaration::new(format!("s{i}"), fields)
                })
                .collect()
        };
        let mut registries = vec![
            vec![header.clone(), outer("header")],
            vec![header.clone(), outer("absent")],
            vec![outer("outer")],
            vec![
                Declaration::new("a", vec![Field::new("b", WireType::Struct("b".into()))]),
                Declaration::new("b", vec![Field::new("a", WireType::Struct("a".into()))]),
            ],
            vec![header.clone(), header.clone()],
            vec![Declaration::new("", vec![])],
            vec![Declaration::new(
                "dup",
                vec![Field::new("x", le(8)), Field::new("x", le(16))],
            )],
            vec![Declaration::new("empty_field", vec![Field::new("", le(8))])],
            vec![Declaration::new(
                "pad",
                vec![
                    Field::new("a", le(8)),
                    Field::new("b", integer(32, false, Endian::Native)),
                ],
            )],
            vec![Declaration::new(
                "tail_pad",
                vec![
                    Field::new("a", integer(32, false, Endian::Native)),
                    Field::new("b", le(8)),
                ],
            )],
            vec![Declaration::new(
                "huge",
                vec![
                    Field::new("a", WireType::ByteArray(usize::MAX)),
                    Field::new("b", le(8)),
                ],
            )],
            vec![Declaration::new(
                "kinds",
                vec![
                    Field::new("t", WireType::Bool),
                    Field::new("e", WireType::SparseEnum),
                    Field::new("u", WireType::Unsupported("f32".into())),
                ],
            )],
            vec![Declaration::new("w", vec![Field::new("a", le(7))])],
        ];
        for length in DEEP_CHAIN {
            registries.push(chain(length));
        }
        // Two layers whose expansion is WIDE_FIELDS * (WIDE_FIELDS + 1) fields.
        let inner = Declaration::new(
            "inner",
            (0..WIDE_FIELDS)
                .map(|i| Field::new(format!("i{i}"), le(8)))
                .collect(),
        );
        let wide = Declaration::new(
            "wide",
            (0..WIDE_FIELDS)
                .map(|i| Field::new(format!("w{i}"), WireType::Struct("inner".into())))
                .collect(),
        );
        registries.push(vec![inner, wide]);
        registries
    }

    fn roots(registry: &[Declaration]) -> Vec<String> {
        let mut roots: Vec<String> = registry.iter().map(|d| d.name.clone()).collect();
        roots.push("missing".into());
        roots
    }

    /// 1 when the two paths differ on `registry`, counting every root.
    fn compare(registry: &[Declaration], cases: &mut u64, compiled: &mut u64) -> u64 {
        let port = Registry::new(registry.iter().cloned());
        let reference = Registry::new_reference(registry.iter().cloned());
        *cases += 1;
        let mut differences = u64::from(port.as_ref().err() != reference.as_ref().err());
        let (Ok(port), Ok(reference)) = (port, reference) else {
            return differences;
        };
        for root in roots(registry) {
            *cases += 1;
            let ported = port.compile(&root);
            let expected = reference.compile_reference(&root);
            *compiled += u64::from(ported.is_ok());
            differences += u64::from(ported != expected);
        }
        differences
    }

    #[test]
    fn layouts_match_the_rust_reference() {
        let (mut cases, mut compiled, mut differences) = (0u64, 0u64, 0u64);
        for registry in fixed_registries() {
            differences += compare(&registry, &mut cases, &mut compiled);
        }
        let mut rng = Rng(FILL_ADD);
        let mut compiling = 0u64;
        for _ in 0..RANDOM_REGISTRIES {
            let before = compiled;
            differences += compare(&random_registry(&mut rng), &mut cases, &mut compiled);
            compiling += u64::from(compiled > before);
        }
        println!("flip-gate differential differences={differences} cases={cases}");
        assert_eq!(
            differences, 0,
            "the wire layouts differ from the Rust reference"
        );
        assert!(
            compiling * PERCENT >= RANDOM_REGISTRIES as u64 * MIN_COMPILING_PERCENT,
            "only {compiling} random registries compiled"
        );
    }

    fn window(f: impl Fn()) -> u64 {
        let start = std::time::Instant::now();
        for _ in 0..ABBA_WINDOW_CALLS {
            f();
        }
        (start.elapsed().as_nanos() as u64).max(1)
    }

    #[test]
    #[ignore = "timing; ABBA benchmark"]
    fn abba_wire_layout() {
        let fields: Vec<Field> = (0..ABBA_FIELDS)
            .map(|i| Field::new(format!("f{i}"), le(32)))
            .collect();
        let registry = [
            Declaration::new("leaf", fields.clone()),
            Declaration::new(
                "root",
                vec![
                    Field::new("a", WireType::Struct("leaf".into())),
                    Field::new("b", WireType::Struct("leaf".into())),
                ],
            ),
        ];
        let reference = Registry::new_reference(registry.iter().cloned()).unwrap();
        let port = Registry::new(registry.iter().cloned()).unwrap();
        let rust = || {
            std::hint::black_box(
                reference
                    .compile_reference(std::hint::black_box("root"))
                    .unwrap(),
            );
        };
        let vesper = || {
            std::hint::black_box(port.compile(std::hint::black_box("root")).unwrap());
        };
        rust();
        vesper();
        let mut pairs = Vec::with_capacity(ABBA_EPOCHS);
        for _ in 0..ABBA_EPOCHS {
            let (r1, v1, v2, r2) = (window(rust), window(vesper), window(vesper), window(rust));
            pairs.push(format!("{}:{}", r1 + r2, v1 + v2));
        }
        println!("flip-gate pairs wire_layout {}", pairs.join(" "));
    }
}
