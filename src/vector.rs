//! Vesper Vector source integration (design §14): fixed-width vector types
//! `Vec[T, N]` and `Mask[T, N]`, profile-sized `VVec[P, T]` and `VMask[P, T]`,
//! the ISA capability `eff [Isa[P]]`, and the
//! reference semantics of every vector operation.
//!
//! * **Types.** `Vec[T, N]` holds `N` lanes of `T` and `Mask[T, N]` holds one
//!   boolean per lane of the same shape. `T` is one of the scalar types the
//!   language has (`u8`, `u32`, `u64`, `i64`, `f32`, `f64`) and the vector is 128,
//!   256 or 512 bits wide. Both are `copy` and have no source fields.
//! * **Operations** are reserved path intrinsics (`Vec::add`, `Mask::count`,
//!   `Isa::supported`, ...; see [`Intrinsic`]). They take their operands by
//!   value and are total: lane arithmetic wraps, float arithmetic is IEEE,
//!   loads past the end of a string read zero lanes.
//! * **`Isa[P]`** is a stateless, erased capability effect with one profile
//!   argument (`Baseline128`, `Avx2`, `Avx512`, `Sve2`, `Rvv1`). A function
//!   whose body performs a vector operation must carry a profile wide enough
//!   for it (128 bits: any profile; 256 bits: `Avx2` or `Avx512`; 512 bits:
//!   `Avx512`). A call to a function carrying `Isa[Q]` needs a profile `P`
//!   with `Q ⊑ P` in the lattice `Baseline128 ⊑ Avx2 ⊑ Avx512`,
//!   `Baseline128 ⊑ Sve2`, `Baseline128 ⊑ Rvv1`. Plain code discharges the
//!   requirement only through the checked dispatch
//!   `if Isa::supported[P]() { ... } else { ... }`, whose then-branch holds
//!   `Isa[P]`. No handler can discharge `Isa`, and it is never requested from
//!   the caller's row the way an ordinary effect is.
//! * **Dispatch.** `Isa::supported[P]()` is true when the code generator of
//!   this execution targets `P`: the native backend folds it from the
//!   Cranelift ISA flags it compiles with (the host's flags for the JIT, the
//!   target's for object emission), and the reference evaluator asks the
//!   same host ISA builder, so both select the same branch on one host.
//!
//! These are source typing rules checked on the surface HIR. They are not a
//! proof about the emitted machine code.
use crate::ast::*;
use crate::check::World;
use crate::runtime::Value;
use serde::Serialize;
#[cfg(not(target_arch = "wasm32"))]
use std::collections::BTreeMap;

#[path = "vector/eval.rs"]
mod eval;
pub(crate) use eval::slice_access;
pub use eval::{evaluate, slice_io};
pub(crate) mod profiles;
#[cfg(not(target_arch = "wasm32"))]
pub use profiles::dispatch_simd;
#[cfg(not(target_arch = "wasm32"))]
mod dispatch;
#[cfg(not(target_arch = "wasm32"))]
pub use dispatch::{SimdArg, SimdKernel, dispatch_simd_with_args};

pub(crate) const VVEC: &str = "VVec";
pub(crate) const VMASK: &str = "VMask";
pub(crate) const PREDICATED_ARGS: usize = 4;
pub(crate) const FIXED_PAYLOAD: usize = 2;
pub(crate) const PREDICATE: usize = FIXED_PAYLOAD;
pub(crate) const PAYLOAD: usize = PREDICATE + 1;

/// The reserved ISA capability effect.
pub const ISA: &str = "Isa";
/// Bits of one native SIMD register chunk: every vector lowers as 1, 2 or 4
/// 128-bit Cranelift vectors.
pub const CHUNK_BITS: u32 = 128;

/// A vector lane type.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
pub enum Elem {
    U8,
    U32,
    U64,
    I64,
    F32,
    F64,
}
impl Elem {
    pub const ALL: [Elem; 6] = [
        Elem::U8,
        Elem::U32,
        Elem::U64,
        Elem::I64,
        Elem::F32,
        Elem::F64,
    ];
    pub fn from_type(t: &Type) -> Option<Self> {
        match t {
            Type::Named(n, a) if a.is_empty() => Self::from_name(n),
            _ => None,
        }
    }
    pub fn from_name(n: &str) -> Option<Self> {
        Some(match n {
            "u8" => Self::U8,
            "u32" => Self::U32,
            "u64" => Self::U64,
            "i64" => Self::I64,
            "f32" => Self::F32,
            "f64" => Self::F64,
            _ => return None,
        })
    }
    pub fn name(self) -> &'static str {
        match self {
            Self::U8 => "u8",
            Self::U32 => "u32",
            Self::U64 => "u64",
            Self::I64 => "i64",
            Self::F32 => "f32",
            Self::F64 => "f64",
        }
    }
    pub fn bits(self) -> u32 {
        match self {
            Self::U8 => 8,
            Self::U32 | Self::F32 => 32,
            _ => 64,
        }
    }
    pub fn is_float(self) -> bool {
        matches!(self, Self::F32 | Self::F64)
    }
    /// The unsigned lane of the same width (`to_bits`/`from_bits`).
    pub fn bits_elem(self) -> Self {
        match self {
            Self::F32 => Self::U32,
            Self::F64 => Self::U64,
            e => e,
        }
    }
    pub fn is_signed(self) -> bool {
        self == Self::I64
    }
    /// All-ones value of one lane, as raw bits.
    pub fn mask(self) -> u64 {
        if self.bits() == 64 {
            u64::MAX
        } else {
            (1u64 << self.bits()) - 1
        }
    }
    pub fn ty(self) -> Type {
        Type::named(self.name())
    }
}

/// `Vec[T, N]` or `Mask[T, N]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
pub enum Kind {
    Vec,
    Mask,
}
impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Self::Vec => "Vec",
            Self::Mask => "Mask",
        }
    }
}

/// The lane type and count of a vector or mask.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
pub struct Shape {
    pub elem: Elem,
    /// Fixed lane count, or the slot capacity for a scalable profile.
    pub lanes: u16,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scalable: Option<Profile>,
}

impl std::fmt::Debug for Shape {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut shape = f.debug_struct("Shape");
        shape.field("elem", &self.elem).field("lanes", &self.lanes);
        if let Some(profile) = self.scalable {
            shape.field("scalable", &profile);
        }
        shape.finish()
    }
}

impl Shape {
    /// Resolve the live prefix for the evaluator. Never use the backing
    /// slot's capacity as the width of a strip.
    fn live(self) -> Result<Self, String> {
        let Some(profile) = self.scalable else {
            return Ok(self);
        };
        let lanes = profile
            .host_lanes()
            .ok_or_else(|| format!("{} unavailable on this host", profile.name()))?;
        Ok(Self {
            lanes: lanes as u16,
            ..self
        })
    }
    /// A shape of 128, 256 or 512 bits.
    pub fn new(elem: Elem, lanes: u16) -> Option<Self> {
        let bits = elem.bits() * u32::from(lanes);
        matches!(bits, 128 | 256 | 512).then_some(Self {
            elem,
            lanes,
            scalable: None,
        })
    }
    pub fn bits(self) -> u32 {
        self.elem.bits() * u32::from(self.lanes)
    }
    pub fn bytes(self) -> u32 {
        self.bits() / 8
    }
    /// Number of 128-bit chunks.
    pub fn chunks(self) -> usize {
        (self.bits() / CHUNK_BITS) as usize
    }
    pub fn lanes_per_chunk(self) -> u16 {
        (CHUNK_BITS / self.elem.bits()) as u16
    }
    pub fn ty(self, kind: Kind) -> Type {
        Type::Named(
            kind.name().into(),
            vec![self.elem.ty(), Type::Named(self.lanes.to_string(), vec![])],
        )
    }
    pub fn profile_type(self, kind: Kind) -> Type {
        let name = match kind {
            Kind::Vec => VVEC,
            Kind::Mask => VMASK,
        };
        Type::Named(
            name.into(),
            vec![Type::named(self.required_profile().name()), self.elem.ty()],
        )
    }
    pub fn vec_type(self) -> Type {
        self.ty(Kind::Vec)
    }
    pub fn mask_type(self) -> Type {
        self.ty(Kind::Mask)
    }
    /// The narrowest profile whose fixed registers hold this shape.
    pub fn required_profile(self) -> Profile {
        if let Some(profile) = self.scalable {
            return profile;
        }
        match self.bits() {
            128 => Profile::Baseline128,
            256 => Profile::Avx2,
            _ => Profile::Avx512,
        }
    }
}
impl std::fmt::Display for Shape {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "[{}, {}]", self.elem.name(), self.lanes)
    }
}

/// Whether `t` is spelled as a vector or mask type (`Vec[_, _]` or
/// `Mask[_, _]` whose second argument is a lane count), valid or not.
pub fn is_vector_spelling(t: &Type) -> bool {
    is_profile_type(t)
        || matches!(t, Type::Named(n, args)
        if (n == "Vec" || n == "Mask")
            && args.len() == 2
            && matches!(&args[1], Type::Named(d, a) if a.is_empty() && is_lane_count(d)))
}
pub fn is_profile_type(t: &Type) -> bool {
    matches!(t.name(), VVEC | VMASK)
}

/// The scalable byte ABI reserves a bounded slot. Its capacity has no
/// bearing on the runtime strip length or on the required capability.
pub fn profile_shape(args: &[Type]) -> Option<Shape> {
    let [Type::Named(name, params), lane] = args else {
        return None;
    };
    let profile = Profile::from_name(name)?;
    if !params.is_empty() {
        return None;
    }
    let elem = Elem::from_type(lane)?;
    if profile.is_scalable() {
        return (elem == Elem::U8).then_some(Shape {
            elem,
            lanes: vesper_simd::vvec::MAX_LANES as u16,
            scalable: Some(profile),
        });
    }
    Shape::new(elem, (profile.fixed_bits() / elem.bits()) as u16)
}
fn is_lane_count(d: &str) -> bool {
    !d.is_empty() && d.bytes().all(|b| b.is_ascii_digit())
}
/// The kind and shape of a valid vector or mask type.
pub fn shape_of(t: &Type) -> Option<(Kind, Shape)> {
    let Type::Named(n, args) = t else {
        return None;
    };
    let kind = match n.as_str() {
        VVEC => return Some((Kind::Vec, profile_shape(args)?)),
        VMASK => return Some((Kind::Mask, profile_shape(args)?)),
        "Vec" => Kind::Vec,
        "Mask" => Kind::Mask,
        _ => return None,
    };
    let [elem, Type::Named(count, none)] = args.as_slice() else {
        return None;
    };
    if !none.is_empty() || !is_lane_count(count) {
        return None;
    }
    let lanes = count.parse::<u16>().ok()?;
    Some((kind, Shape::new(Elem::from_type(elem)?, lanes)?))
}
/// Why a vector-spelled type is not a valid shape, if it is not.
pub fn type_error(t: &Type) -> Option<String> {
    if !is_vector_spelling(t) || shape_of(t).is_some() {
        return None;
    }
    let Type::Named(n, args) = t else {
        return None;
    };
    Some(if is_profile_type(t) {
        format!("{t} requires a supported fixed profile and lane type, [Sve2, u8] or [Rvv1, u8]")
    } else if Elem::from_type(&args[0]).is_none() {
        format!(
            "{n} lanes must be u8, u32, u64, i64, f32 or f64, found {}",
            args[0]
        )
    } else {
        format!("{t} is not a 128-, 256- or 512-bit vector shape")
    })
}

/// The native value layout of a vector or mask: its packed lane bytes as
/// eight-byte words (lane `i` occupies bytes `i * width ..`, little endian).
pub fn layout_words(t: &Type) -> Option<u32> {
    shape_of(t).map(|(kind, s)| {
        if kind == Kind::Mask && s.scalable.is_some() {
            (vesper_simd::vvec::runtime::MASK_BYTES / size_of::<u64>()) as u32
        } else {
            s.bytes() / 8
        }
    })
}

/// An ISA profile (§14.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
pub enum Profile {
    Baseline128,
    Avx2,
    Avx512,
    Sve2,
    Rvv1,
}
impl Profile {
    pub fn is_scalable(self) -> bool {
        matches!(self, Self::Sve2 | Self::Rvv1)
    }

    fn host_lanes(self) -> Option<usize> {
        if !(cfg!(target_arch = "aarch64") && self == Self::Sve2
            || cfg!(target_arch = "riscv64") && self == Self::Rvv1)
        {
            return None;
        }
        let n = vesper_simd::vvec::runtime::lanes();
        (n != 0).then_some(n)
    }

    pub const ALL: [Profile; 5] = [
        Profile::Baseline128,
        Profile::Avx2,
        Profile::Avx512,
        Profile::Sve2,
        Profile::Rvv1,
    ];
    pub fn from_name(n: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|p| p.name() == n)
    }
    pub fn name(self) -> &'static str {
        match self {
            Self::Baseline128 => "Baseline128",
            Self::Avx2 => "Avx2",
            Self::Avx512 => "Avx512",
            Self::Sve2 => "Sve2",
            Self::Rvv1 => "Rvv1",
        }
    }
    /// The profile lattice: `self ⊑ other`.
    pub fn le(self, other: Self) -> bool {
        self == other || self == Self::Baseline128 || (self == Self::Avx2 && other == Self::Avx512)
    }
    /// Widest fixed-width vector this profile's code may use. The scalable
    /// profiles grant 128-bit fixed vectors only.
    pub fn fixed_bits(self) -> u32 {
        match self {
            Self::Avx2 => 256,
            Self::Avx512 => 512,
            _ => 128,
        }
    }
    /// The Cranelift ISA flags a code generator must have enabled to target
    /// this profile, and the architecture they belong to. `None` when
    /// Cranelift 0.125 cannot target the profile at all.
    pub fn cranelift_requirements(self) -> Option<(&'static str, &'static [&'static str])> {
        match self {
            // SSE2 and NEON are architectural on x86_64 and AArch64, and
            // Cranelift lowers every operation here with them alone.
            Self::Baseline128 => Some(("any", &[])),
            Self::Avx2 => Some(("x86_64", &["has_avx2", "has_fma"])),
            Self::Avx512 => Some(("x86_64", &["has_avx512f", "has_avx512vl"])),
            // Cranelift 0.125 has no SVE2 or RVV code generation.
            Self::Sve2 | Self::Rvv1 => None,
        }
    }
}

/// Whether `name` is the reserved `Isa` capability effect.
pub fn is_isa_effect(name: &str) -> bool {
    name == ISA
}
/// The profile of an `Isa[P]` row entry.
pub fn profile_of(effect: &Effect) -> Option<Profile> {
    if !is_isa_effect(&effect.name) {
        return None;
    }
    match effect.args.as_slice() {
        [Type::Named(n, a)] if a.is_empty() => Profile::from_name(n),
        _ => None,
    }
}
/// Profiles carried by an effect row.
pub fn row_profiles(effects: &Effects) -> Vec<Profile> {
    effects.instances.iter().filter_map(profile_of).collect()
}
/// Diagnostic for a malformed `Isa` row entry. Public for the self-hosting
/// differential (SH2 lane 9, #1181).
#[doc(hidden)]
pub fn isa_row_entry(effect: &Effect, span: Span) -> Option<Diagnostic> {
    if profile_of(effect).is_some() {
        return None;
    }
    let found = effect
        .args
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(", ");
    Some(
        Diagnostic::new(
            "E1404",
            format!("'Isa' takes one ISA profile argument, found [{found}]"),
            span,
        )
        .with_help("use Isa[Baseline128], Isa[Avx2], Isa[Avx512], Isa[Sve2] or Isa[Rvv1]"),
    )
}

/// Whether a code generator for `isa` targets profile `p`.
#[cfg(not(target_arch = "wasm32"))]
pub fn isa_enabled(isa: &dyn cranelift_codegen::isa::TargetIsa, p: Profile) -> bool {
    let Some((arch, flags)) = p.cranelift_requirements() else {
        return false;
    };
    let architecture = isa.triple().architecture;
    let arch_ok = match arch {
        "x86_64" => architecture == target_lexicon::Architecture::X86_64,
        _ => matches!(
            architecture,
            target_lexicon::Architecture::X86_64 | target_lexicon::Architecture::Aarch64(_)
        ),
    };
    if !arch_ok {
        return false;
    }
    let enabled = isa.isa_flags();
    flags.iter().all(|flag| {
        enabled
            .iter()
            .any(|v| v.name == *flag && v.as_bool() == Some(true))
    })
}
/// [`isa_enabled`] for the host code generator the JIT uses.
#[cfg(not(target_arch = "wasm32"))]
pub fn host_enabled(p: Profile) -> bool {
    use std::sync::OnceLock;
    if p.is_scalable() {
        return p.host_lanes().is_some();
    }
    static HOST: OnceLock<BTreeMap<Profile, bool>> = OnceLock::new();
    HOST.get_or_init(|| {
        let isa = cranelift_native::builder().ok().and_then(|b| {
            b.finish(cranelift_codegen::settings::Flags::new(
                cranelift_codegen::settings::builder(),
            ))
            .ok()
        });
        Profile::ALL
            .into_iter()
            .map(|p| (p, isa.as_deref().is_some_and(|isa| isa_enabled(isa, p))))
            .collect()
    })
    .get(&p)
    .copied()
    .unwrap_or(false)
}

// Browser WebAssembly exposes no native Cranelift host ISA profiles.
#[cfg(target_arch = "wasm32")]
pub fn host_enabled(_: Profile) -> bool {
    false
}

/// Lane-wise binary operations producing a vector.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Min,
    Max,
    And,
    Or,
    Xor,
    SaturatingAdd,
    SaturatingSub,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
pub enum ShiftOp {
    Shl,
    Shr,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
pub enum CmpOp {
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
pub enum MaskOp {
    And,
    Or,
    Xor,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
pub enum ReduceOp {
    Add,
    Xor,
    Or,
    And,
    Min,
    Max,
}

/// Lane-wise unary float operations.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
pub enum UnaryOp {
    Sqrt,
    Abs,
    Neg,
}
/// Lane conversions: the lane count stays, the lane type changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
pub enum Conv {
    /// `Vec::to_bits(v)`: float lanes as the unsigned lanes of their bits.
    ToBits,
    /// `Vec::from_bits(v)`: `u32`/`u64` lanes reinterpreted as `f32`/`f64`.
    FromBits,
    /// `Vec::widen_f64(v)`: `f32` lanes to `f64`, exactly.
    Widen,
    /// `Vec::nearest_f32(v)`: `f64` lanes to the nearest `f32`.
    Narrow,
}
impl Conv {
    /// The lane type this conversion accepts.
    pub fn accepts(self, elem: Elem) -> bool {
        match self {
            Self::ToBits => elem.is_float(),
            Self::FromBits => matches!(elem, Elem::U32 | Elem::U64),
            Self::Widen => elem == Elem::F32,
            Self::Narrow => elem == Elem::F64,
        }
    }
    /// The lane type of the result.
    pub fn target(self, elem: Elem) -> Elem {
        match (self, elem) {
            (Self::ToBits, e) => e.bits_elem(),
            (Self::FromBits, Elem::U32) | (Self::Narrow, _) => Elem::F32,
            (Self::FromBits, _) | (Self::Widen, _) => Elem::F64,
        }
    }
    /// The result shape of converting a vector of `shape`, if it is a valid
    /// 128-, 256- or 512-bit shape.
    pub fn result(self, shape: Shape) -> Option<Shape> {
        Shape::new(self.target(shape.elem), shape.lanes)
    }
}

/// A slice load or store (`Vec::load`, `Vec::store`, `Vec::load_masked`
/// and `Vec::store_masked` on a `Slice[T]` or `ChunkSeq[T]`). It reads or
/// writes its sequence in place, so the Place IR carries it as a sequence
/// operation (`SeqOp::Vector`) rather than as a total `Op::Vector`. The
/// unmasked forms check `at + N <= len` once and raise `Fail[RuntimeError]`
/// (`IndexOutOfBounds`) otherwise; the masked forms are total: lanes past
/// the end read zero and are not written.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
pub struct SliceIo {
    pub shape: Shape,
    pub store: bool,
    pub masked: bool,
}
impl SliceIo {
    /// The trailing operands in evaluation order. The original fixed
    /// forms have no predicate and only a store carries a payload.
    pub(crate) fn operands<T>(self, args: &[T]) -> (Option<&T>, Option<&T>) {
        if self.masked && args.len() == PREDICATED_ARGS {
            (args.get(PREDICATE), args.get(PAYLOAD))
        } else {
            (None, args.get(FIXED_PAYLOAD))
        }
    }
    pub fn name(self) -> &'static str {
        match (self.store, self.masked) {
            (false, false) => "Vec::load",
            (false, true) => "Vec::load_masked",
            (true, false) => "Vec::store",
            (true, true) => "Vec::store_masked",
        }
    }
    /// Whether a call of `name` whose first argument has type `first` is a
    /// slice load or store.
    pub fn applies(name: &str, first: Option<&Type>) -> bool {
        match Intrinsic::lookup(name) {
            Some(Ok(Intrinsic::Load | Intrinsic::Store | Intrinsic::StoreMasked)) => true,
            Some(Ok(Intrinsic::LoadMasked)) => first.is_some_and(crate::seq::is_seq_or_slice),
            _ => false,
        }
    }
    /// Resolve a checked call of a slice load or store: `types` are its
    /// explicit type arguments, `arg_types` the checked types of its
    /// arguments and `result` its type.
    pub fn resolve(name: &str, types: &[Type], arg_types: &[Type], result: &Type) -> Option<Self> {
        if !Self::applies(name, arg_types.first()) {
            return None;
        }
        let intrinsic = Intrinsic::lookup(name)?.ok()?;
        let store = matches!(intrinsic, Intrinsic::Store | Intrinsic::StoreMasked);
        let masked = matches!(intrinsic, Intrinsic::LoadMasked | Intrinsic::StoreMasked);
        let shape = if masked && arg_types.len() == PREDICATED_ARGS {
            shape_of(arg_types.get(PREDICATE)?)?.1
        } else if store {
            shape_of(arg_types.get(FIXED_PAYLOAD)?)?.1
        } else {
            shape_of(result)
                .map(|(_, s)| s)
                .or_else(|| explicit_shape(types))?
        };
        Some(Self {
            shape,
            store,
            masked,
        })
    }
}
/// The shape of explicit `[T, N]` type arguments.
fn explicit_shape(types: &[Type]) -> Option<Shape> {
    match types {
        [elem, Type::Named(n, _)] => Shape::new(Elem::from_type(elem)?, n.parse().ok()?),
        _ => None,
    }
}

/// A reserved vector intrinsic, before its shape is known.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
pub enum Intrinsic {
    /// `Vec::splat[T, N](x)`.
    Splat,
    /// `Vec::from[T, N](x0, ..., x(N-1))`.
    From,
    /// `Vec::add(a, b)` and the other lane-wise binary operations.
    Binary(BinOp),
    /// `Vec::not(a)` (integer lanes).
    Not,
    /// `Vec::sqrt(a)`, `Vec::abs(a)`, `Vec::neg(a)` (float lanes).
    Unary(UnaryOp),
    /// `Vec::mul_add(a, b, c)`: `a * b + c` with one rounding (float lanes).
    MulAdd,
    /// `Vec::to_bits(v)` and the other lane conversions.
    Convert(Conv),
    /// `Vec::shl(a, k)`, `Vec::shr(a, k)`: `k: u64` modulo the lane width.
    Shift(ShiftOp),
    /// `Vec::eq(a, b)` ...: a `Mask`.
    Compare(CmpOp),
    /// `Vec::select(mask, a, b)`: lanes of `a` where the mask is set.
    Select,
    /// `Mask::and(a, b)`, `Mask::or`, `Mask::xor`.
    MaskBinary(MaskOp),
    /// `Mask::not(m)`.
    MaskNot,
    /// `Mask::count(m) -> u64`: set lanes.
    MaskCount,
    /// `Mask::bitmask(m) -> u64`: lane `i` is bit `i`.
    MaskBitmask,
    /// `Mask::any(m) -> bool`.
    MaskAny,
    /// `Mask::all(m) -> bool`.
    MaskAll,
    /// `Vec::reduce_add(v) -> T` ...: lanes folded in index order.
    Reduce(ReduceOp),
    /// `Vec::extract(v, i) -> T` with a literal lane index.
    Extract,
    /// `Vec::replace(v, i, x)` with a literal lane index.
    Replace,
    /// `Vec::shuffle(v, i0, ..., i(N-1))`: compile-time checked swizzle.
    Shuffle,
    /// `Vec::load_masked[u8, N](s, offset)`: bytes of the string `s` from
    /// `offset`, zero past its end. On a `Slice[T]` or `ChunkSeq[T]`
    /// argument it is the masked slice load of [`SliceIo`].
    LoadMasked,
    /// `Vec::load[T, N](in s, at)`: a [`SliceIo`] load.
    Load,
    /// `Vec::store(inout s, at, v)`: a [`SliceIo`] store.
    Store,
    /// `Vec::store_masked(inout s, at, v)`: a [`SliceIo`] store of the
    /// lanes inside `s`.
    StoreMasked,
    /// `Mask::in_bounds[u8, N](s, offset)`: lanes `load_masked` reads from `s`.
    InBounds,
    /// `Mask::active[T, N](offset, len)`: lane `i` is set iff
    /// `offset + i < len` (the design's `P::active_mask`).
    Active,
    /// `Isa::supported[P]() -> bool`.
    IsaSupported,
}
impl Intrinsic {
    /// Only operations with a length-agnostic implementation are legal
    /// here. In particular a single u64 cannot hold every scalable mask.
    pub(crate) fn scalable_op(self) -> Option<vesper_simd::vvec::runtime::Op> {
        use vesper_simd::vvec::runtime::Op;
        Some(match self {
            Self::Active => Op::Active,
            Self::Splat => Op::Splat,
            Self::LoadMasked => Op::Load,
            Self::StoreMasked => Op::Store,
            Self::Compare(CmpOp::Eq) => Op::Eq,
            Self::Compare(CmpOp::Ne) => Op::Ne,
            Self::Compare(CmpOp::Lt) => Op::Lt,
            Self::Compare(CmpOp::Le) => Op::Le,
            Self::Compare(CmpOp::Gt) => Op::Gt,
            Self::Compare(CmpOp::Ge) => Op::Ge,
            Self::MaskBinary(MaskOp::And) => Op::MaskAnd,
            Self::MaskBinary(MaskOp::Or) => Op::MaskOr,
            Self::MaskBinary(MaskOp::Xor) => Op::MaskXor,
            Self::MaskNot => Op::MaskNot,
            Self::MaskCount => Op::Count,
            Self::MaskAny => Op::Any,
            Self::MaskAll => Op::All,
            Self::Binary(BinOp::Add) => Op::Add,
            Self::Binary(BinOp::Xor) => Op::Xor,
            Self::Binary(BinOp::Or) => Op::Or,
            Self::Binary(BinOp::And) => Op::And,
            Self::Not => Op::Not,
            Self::Reduce(ReduceOp::Xor) => Op::ReduceXor,
            Self::Reduce(ReduceOp::Add) => Op::ReduceAdd,
            Self::Reduce(ReduceOp::Or) => Op::ReduceOr,
            Self::Reduce(ReduceOp::And) => Op::ReduceAnd,
            Self::Reduce(ReduceOp::Max) => Op::ReduceMax,
            Self::Reduce(ReduceOp::Min) => Op::ReduceMin,
            Self::Select => Op::Select,
            _ => return None,
        })
    }

    /// The intrinsic a reserved path names, `Err(())` for an unknown name in
    /// a reserved namespace, `None` outside them.
    pub fn lookup(name: &str) -> Option<Result<Self, ()>> {
        let (space, op) = name.split_once("::")?;
        use Intrinsic as I;
        let (space, op) = match (space, op) {
            (VVEC, "simd_eq") => ("Vec", "eq"),
            (VVEC, "simd_lt") => ("Vec", "lt"),
            (VVEC, "bit_xor") => ("Vec", "xor"),
            (VVEC, "bit_and") => ("Vec", "and"),
            (VVEC, "bit_or") => ("Vec", "or"),
            (VVEC, "wrapping_add") => ("Vec", "add"),
            (VMASK, "count_ones") | (VVEC, "lanes") => ("Mask", "count"),
            (VMASK, "to_bitmask64") => ("Mask", "bitmask"),
            (VVEC, "load" | "store") => return Some(Err(())),
            (VVEC, _) => ("Vec", op),
            (VMASK, _) => ("Mask", op),
            (_, "active_mask") if Profile::from_name(space).is_some() => ("Mask", "active"),
            (_, "lanes") if Profile::from_name(space).is_some() => ("Mask", "count"),
            _ => (space, op),
        };
        Some(Ok(match (space, op) {
            ("Vec", "splat") => I::Splat,
            ("Vec", "from") => I::From,
            ("Vec", "add") => I::Binary(BinOp::Add),
            ("Vec", "sub") => I::Binary(BinOp::Sub),
            ("Vec", "mul") => I::Binary(BinOp::Mul),
            ("Vec", "div") => I::Binary(BinOp::Div),
            ("Vec", "min") => I::Binary(BinOp::Min),
            ("Vec", "max") => I::Binary(BinOp::Max),
            ("Vec", "and") => I::Binary(BinOp::And),
            ("Vec", "or") => I::Binary(BinOp::Or),
            ("Vec", "xor") => I::Binary(BinOp::Xor),
            ("Vec", "saturating_add") => I::Binary(BinOp::SaturatingAdd),
            ("Vec", "saturating_sub") => I::Binary(BinOp::SaturatingSub),
            ("Vec", "not") => I::Not,
            ("Vec", "sqrt") => I::Unary(UnaryOp::Sqrt),
            ("Vec", "abs") => I::Unary(UnaryOp::Abs),
            ("Vec", "neg") => I::Unary(UnaryOp::Neg),
            ("Vec", "mul_add") => I::MulAdd,
            ("Vec", "to_bits") => I::Convert(Conv::ToBits),
            ("Vec", "from_bits") => I::Convert(Conv::FromBits),
            ("Vec", "widen_f64") => I::Convert(Conv::Widen),
            ("Vec", "nearest_f32") => I::Convert(Conv::Narrow),
            ("Vec", "load") => I::Load,
            ("Vec", "store") => I::Store,
            ("Vec", "store_masked") => I::StoreMasked,
            ("Vec", "shl") => I::Shift(ShiftOp::Shl),
            ("Vec", "shr") => I::Shift(ShiftOp::Shr),
            ("Vec", "eq") => I::Compare(CmpOp::Eq),
            ("Vec", "ne") => I::Compare(CmpOp::Ne),
            ("Vec", "lt") => I::Compare(CmpOp::Lt),
            ("Vec", "le") => I::Compare(CmpOp::Le),
            ("Vec", "gt") => I::Compare(CmpOp::Gt),
            ("Vec", "ge") => I::Compare(CmpOp::Ge),
            ("Vec", "select") => I::Select,
            ("Vec", "reduce_add") => I::Reduce(ReduceOp::Add),
            ("Vec", "reduce_xor") => I::Reduce(ReduceOp::Xor),
            ("Vec", "reduce_or") => I::Reduce(ReduceOp::Or),
            ("Vec", "reduce_and") => I::Reduce(ReduceOp::And),
            ("Vec", "reduce_min") => I::Reduce(ReduceOp::Min),
            ("Vec", "reduce_max") => I::Reduce(ReduceOp::Max),
            ("Vec", "extract") => I::Extract,
            ("Vec", "replace") => I::Replace,
            ("Vec", "shuffle") => I::Shuffle,
            ("Vec", "load_masked") => I::LoadMasked,
            ("Mask", "and") => I::MaskBinary(MaskOp::And),
            ("Mask", "or") => I::MaskBinary(MaskOp::Or),
            ("Mask", "xor") => I::MaskBinary(MaskOp::Xor),
            ("Mask", "not") => I::MaskNot,
            ("Mask", "count") => I::MaskCount,
            ("Mask", "bitmask") => I::MaskBitmask,
            ("Mask", "any") => I::MaskAny,
            ("Mask", "all") => I::MaskAll,
            ("Mask", "in_bounds") => I::InBounds,
            ("Mask", "active") => I::Active,
            ("Isa", "supported") => I::IsaSupported,
            ("Vec" | "Mask" | "Isa", _) => return Some(Err(())),
            _ => return None,
        }))
    }
    /// Whether the shape comes from the call's `[T, N]` type arguments.
    pub fn takes_shape_arguments(self) -> bool {
        matches!(
            self,
            Self::Splat
                | Self::From
                | Self::LoadMasked
                | Self::Load
                | Self::InBounds
                | Self::Active
        )
    }
    /// Argument positions that must be integer literals (lane indices).
    pub fn constant_positions(self, args: usize) -> std::ops::Range<usize> {
        match self {
            Self::Extract | Self::Replace => 1..2,
            Self::Shuffle => 1..args.max(1),
            _ => 0..0,
        }
    }
    /// Whether the result is a mask.
    pub fn mask_result(self) -> bool {
        matches!(
            self,
            Self::Compare(_) | Self::MaskBinary(_) | Self::MaskNot | Self::InBounds | Self::Active
        )
    }
    /// Whether the (first) operand is a mask.
    pub fn mask_operand(self) -> bool {
        matches!(
            self,
            Self::Select
                | Self::MaskBinary(_)
                | Self::MaskNot
                | Self::MaskCount
                | Self::MaskBitmask
                | Self::MaskAny
                | Self::MaskAll
        )
    }
    /// Why this intrinsic is not defined for lanes of `elem`, if it is not.
    pub fn lane_error(self, elem: Elem) -> Option<&'static str> {
        use Intrinsic as I;
        match self {
            I::Binary(BinOp::Mul) if elem == Elem::U8 => {
                Some("Vec::mul is not defined for u8 lanes")
            }
            I::Binary(BinOp::Div) if !elem.is_float() => {
                Some("Vec::div is defined for f32 and f64 lanes only")
            }
            I::Unary(_) | I::MulAdd if !elem.is_float() => Some(
                "Vec::sqrt, Vec::abs, Vec::neg and Vec::mul_add are defined for f32 and f64 lanes only",
            ),
            I::Convert(c) if !c.accepts(elem) => Some(match c {
                Conv::ToBits => "Vec::to_bits takes f32 or f64 lanes",
                Conv::FromBits => "Vec::from_bits takes u32 or u64 lanes",
                Conv::Widen => "Vec::widen_f64 takes f32 lanes",
                Conv::Narrow => "Vec::nearest_f32 takes f64 lanes",
            }),
            I::Binary(BinOp::SaturatingAdd | BinOp::SaturatingSub) if elem != Elem::U8 => {
                Some("saturating lane arithmetic is defined for u8 lanes only")
            }
            I::Binary(BinOp::And | BinOp::Or | BinOp::Xor)
            | I::Not
            | I::Shift(_)
            | I::Reduce(ReduceOp::And | ReduceOp::Or | ReduceOp::Xor)
                if elem.is_float() =>
            {
                Some("bitwise lane operations are not defined for float lanes")
            }
            I::LoadMasked | I::InBounds if elem != Elem::U8 => {
                Some("string loads produce u8 lanes")
            }
            _ => None,
        }
    }
}

/// A vector operation of the Place IR (`Op::Vector`): an intrinsic at a
/// concrete shape, with its literal lane indices resolved. Its IR operands
/// are the call's non-literal arguments in order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub enum VectorOp {
    Lanes {
        intrinsic: Intrinsic,
        shape: Shape,
        /// Literal lane indices (`extract`, `replace`, `shuffle`).
        constants: Vec<u16>,
    },
    IsaSupported(Profile),
}
impl VectorOp {
    /// Resolve a checked call: `types` are its explicit type arguments,
    /// `arg_types` the checked types of its arguments and `result` its type.
    pub fn resolve(
        name: &str,
        types: &[Type],
        args: &[&Expr],
        arg_types: &[Type],
        result: &Type,
    ) -> Option<Self> {
        let intrinsic = Intrinsic::lookup(name)?.ok()?;
        if intrinsic == Intrinsic::IsaSupported {
            let [Type::Named(p, a)] = types else {
                return None;
            };
            return a
                .is_empty()
                .then(|| Profile::from_name(p))
                .flatten()
                .map(Self::IsaSupported);
        }
        if let Some(io) = SliceIo::resolve(name, types, arg_types, result) {
            // The width checks of `check_world` see a slice access at the
            // shape it moves; the IR lowers it as `SeqOp::Vector`.
            return Some(Self::Lanes {
                intrinsic,
                shape: io.shape,
                constants: vec![],
            });
        }
        // A conversion has the shape of its operand.
        let operand = arg_types.first().and_then(shape_of);
        let shape = if matches!(intrinsic, Intrinsic::Convert(_)) {
            operand
        } else {
            shape_of(result)
                .or(operand)
                .or_else(|| explicit_shape(types).map(|s| (Kind::Vec, s)))
        }?
        .1;
        let constants = args[intrinsic.constant_positions(args.len())]
            .iter()
            .map(|e| match &e.kind {
                ExprKind::Literal(Literal::Int(n)) => u16::try_from(*n).ok(),
                _ => None,
            })
            .collect::<Option<Vec<_>>>()?;
        Some(Self::Lanes {
            intrinsic,
            shape,
            constants,
        })
    }
    pub fn shape(&self) -> Option<Shape> {
        match self {
            Self::Lanes { shape, .. } => Some(*shape),
            Self::IsaSupported(_) => None,
        }
    }
}
/// Whether the argument at `index` of a call to `intrinsic` with `count`
/// arguments is an IR operand (not a literal lane index).
pub fn is_operand(name: &str, index: usize, count: usize) -> bool {
    match Intrinsic::lookup(name) {
        Some(Ok(i)) => !i.constant_positions(count).contains(&index),
        _ => true,
    }
}

/// [`check_world`], for the self-hosting differential of
/// `@vesper/check-regions-seqs` (`isa.ves`, #1830).
#[doc(hidden)]
pub fn check_world_probe(world: &World) -> Vec<Diagnostic> {
    check_world(world)
}

/// Isa discipline over the surface HIR of a well-typed World (run after
/// checking, like the capability-effect rules).
pub(crate) fn check_world(world: &World) -> Vec<Diagnostic> {
    let mut out = vec![];
    for (name, a) in &world.adts {
        if matches!(name.as_str(), "Vec" | "Mask" | VVEC | VMASK) && a.generics.len() == 2 {
            out.push(Diagnostic::new(
                "E1401",
                format!("'{name}' with two parameters is reserved for vector types"),
                a.span.clone(),
            ));
        }
    }
    for f in world.functions.values() {
        let Some(body) = &f.body else { continue };
        let available = row_profiles(&f.effects);
        let mut walker = IsaWalker {
            world,
            out: &mut out,
        };
        walker.expr(body, &available);
    }
    out
}
/// Whether a value of `t` holds a vector or mask lane anywhere inline.
fn contains_vector(world: &World, t: &Type, depth: usize) -> bool {
    if depth > 32 {
        return false;
    }
    match t {
        _ if shape_of(t).is_some() => true,
        Type::Tuple(ts) => ts.iter().any(|t| contains_vector(world, t, depth + 1)),
        Type::Named(n, args) => world.adts.get(n).is_some_and(|a| {
            let vars = a
                .generics
                .iter()
                .zip(args)
                .map(|(g, t)| (g.name.clone(), t.clone()))
                .collect();
            a.variants
                .iter()
                .flat_map(|v| &v.fields)
                .any(|f| contains_vector(world, &substitute(&f.ty, &vars), depth + 1))
        }),
        _ => false,
    }
}
struct IsaWalker<'a> {
    world: &'a World,
    out: &'a mut Vec<Diagnostic>,
}
impl IsaWalker<'_> {
    fn ty(&self, e: &Expr) -> Type {
        self.world
            .types
            .get(&(e.span.start, e.span.end))
            .cloned()
            .unwrap_or(Type::Infer)
    }
    fn require(&mut self, needed: Profile, available: &[Profile], what: String, span: Span) {
        if available.iter().any(|p| needed.le(*p)) {
            return;
        }
        self.out.push(
            Diagnostic::new(
                "E1403",
                format!(
                    "{what} requires 'eff [Isa[{}]]'{}",
                    needed.name(),
                    if available.is_empty() {
                        String::new()
                    } else {
                        format!(
                            "; only {} is available here",
                            available
                                .iter()
                                .map(|p| format!("Isa[{}]", p.name()))
                                .collect::<Vec<_>>()
                                .join(", ")
                        )
                    }
                ),
                span,
            )
            .with_help(format!(
                "add Isa[{}] to the function's effect row, or call it from the checked dispatch `if Isa::supported[{}]() {{ ... }}`",
                needed.name(),
                needed.name()
            )),
        );
    }
    fn vector_width(&mut self, shape: Shape, available: &[Profile], name: &str, span: Span) {
        if shape.scalable.is_none() && available.iter().any(|p| p.fixed_bits() >= shape.bits()) {
            return;
        }
        self.require(
            shape.required_profile(),
            available,
            if shape.scalable.is_some() {
                format!("'{name}' on scalable vectors")
            } else {
                format!("'{name}' on {}-bit vectors", shape.bits())
            },
            span,
        );
    }
    fn expr(&mut self, e: &Expr, available: &[Profile]) {
        match &e.kind {
            ExprKind::If {
                condition,
                then,
                otherwise,
            } => {
                self.expr(condition, available);
                let mut granted = available.to_vec();
                if let ExprKind::Call { callee, types, .. } = &condition.kind
                    && let ExprKind::Name(n) = &callee.kind
                    && Intrinsic::lookup(n) == Some(Ok(Intrinsic::IsaSupported))
                    && let [Type::Named(p, _)] = types.as_slice()
                    && let Some(p) = Profile::from_name(p)
                {
                    granted.push(p);
                }
                self.expr(then, &granted);
                if let Some(o) = otherwise {
                    self.expr(o, available);
                }
            }
            ExprKind::Call {
                callee,
                types,
                args,
            } => {
                if let ExprKind::Name(n) = &callee.kind {
                    if let Some(Ok(intrinsic)) =
                        Intrinsic::lookup(n).filter(|_| !self.world.functions.contains_key(n))
                    {
                        if intrinsic != Intrinsic::IsaSupported {
                            let arg_types =
                                args.iter().map(|a| self.ty(&a.expr)).collect::<Vec<_>>();
                            let exprs = args.iter().map(|a| &a.expr).collect::<Vec<_>>();
                            if let Some(shape) =
                                VectorOp::resolve(n, types, &exprs, &arg_types, &self.ty(e))
                                    .and_then(|op| op.shape())
                            {
                                self.vector_width(shape, available, n, e.span.clone());
                                // A widening conversion's result is wider
                                // than its operand.
                                if let Some((_, r)) = shape_of(&self.ty(e))
                                    && r.bits() > shape.bits()
                                {
                                    self.vector_width(r, available, n, e.span.clone());
                                }
                            }
                        }
                    } else if n == "TiledSeq::load_tile_vec" {
                        let explicit_profile = match types.as_slice() {
                            [_, Type::Named(p, pa), _] | [Type::Named(p, pa), _]
                                if pa.is_empty() =>
                            {
                                Profile::from_name(p)
                            }
                            _ => None,
                        };
                        if let Some(p) = explicit_profile {
                            self.require(
                                p,
                                available,
                                format!("calling 'load_tile_vec[{}, ...]'", p.name()),
                                e.span.clone(),
                            );
                        }
                        if let Some((_, shape)) = shape_of(&self.ty(e)) {
                            self.vector_width(shape, available, "load_tile_vec", e.span.clone());
                        }
                    } else if let Some(f) = self.world.functions.get(n) {
                        for q in row_profiles(&f.effects) {
                            self.require(q, available, format!("calling '{n}'"), e.span.clone());
                        }
                    } else if let Type::Function { effects, .. } = self.ty(callee) {
                        for q in row_profiles(&effects) {
                            self.require(q, available, format!("calling '{n}'"), e.span.clone());
                        }
                    }
                } else {
                    // An inherent method `receiver.method(..)` resolves
                    // through the receiver's type, like the checker does.
                    if let ExprKind::Field(base, method) = &callee.kind {
                        if method == "load_tile_vec" && crate::tiled::is_seq_type(&self.ty(base)) {
                            let explicit_profile = match types.as_slice() {
                                [Type::Named(p, pa), _] if pa.is_empty() => Profile::from_name(p),
                                _ => None,
                            };
                            if let Some(p) = explicit_profile {
                                self.require(
                                    p,
                                    available,
                                    format!("calling 'load_tile_vec[{}, ...]'", p.name()),
                                    e.span.clone(),
                                );
                            }
                            if let Some((_, shape)) = shape_of(&self.ty(e)) {
                                self.vector_width(
                                    shape,
                                    available,
                                    "load_tile_vec",
                                    e.span.clone(),
                                );
                            }
                        } else {
                            let name = format!("{}::{method}", self.ty(base).name());
                            if let Some(f) = self.world.functions.get(&name) {
                                for q in row_profiles(&f.effects) {
                                    self.require(
                                        q,
                                        available,
                                        format!("calling '{name}'"),
                                        e.span.clone(),
                                    );
                                }
                            }
                        }
                    }
                    if let Type::Function { effects, .. } = self.ty(callee) {
                        for q in row_profiles(&effects) {
                            self.require(
                                q,
                                available,
                                "calling this function value".into(),
                                e.span.clone(),
                            );
                        }
                    }
                    self.expr(callee, available);
                }
                for a in args {
                    self.expr(&a.expr, available);
                }
            }
            k @ (ExprKind::Loop(_)
            | ExprKind::For { .. }
            | ExprKind::Range { .. }
            | ExprKind::Break(_)
            | ExprKind::Continue
            | ExprKind::Return(_)) => {
                for c in k.control_children().into_iter().flatten() {
                    self.expr(c, available);
                }
            }
            ExprKind::Closure { effects, body, .. } => {
                // A closure may run outside this scope: only its own row
                // grants it a profile.
                self.expr(body, &row_profiles(effects));
            }
            ExprKind::Handle {
                body,
                ret,
                ops,
                state,
                ..
            } => {
                if let Some((_, init)) = state {
                    self.expr(init, available);
                }
                self.expr(body, available);
                self.expr(&ret.body, available);
                for c in ops {
                    self.expr(&c.body, available);
                }
            }
            ExprKind::Tuple(es) => {
                for e in es {
                    self.expr(e, available);
                }
            }
            ExprKind::Struct { fields, .. } => {
                for (_, e) in fields {
                    self.expr(e, available);
                }
            }
            ExprKind::Block { statements, tail } => {
                for s in statements {
                    match s {
                        Statement::Let { value, .. } => self.expr(value, available),
                        Statement::Expr(e) => self.expr(e, available),
                    }
                }
                if let Some(t) = tail {
                    self.expr(t, available);
                }
            }
            ExprKind::Field(e, _) | ExprKind::Try(e) | ExprKind::Unary(_, e) => {
                self.expr(e, available)
            }
            ExprKind::Binary(op, a, _)
                if matches!(op.as_str(), "==" | "!=" | "<" | "<=" | ">" | ">=")
                    && contains_vector(self.world, &self.ty(a), 0) =>
            {
                // Aggregate equality would compare lane bits, not values
                // (-0.0 and NaN): lanes are compared with Vec::eq and friends.
                self.out.push(
                    Diagnostic::new(
                        "E1402",
                        format!("'{op}' is not defined on vector and mask values"),
                        e.span.clone(),
                    )
                    .with_help("compare lanes with Vec::eq, Vec::ne, Vec::lt, ... and reduce the mask with Mask::all or Mask::any"),
                );
            }
            ExprKind::Index(a, b) | ExprKind::Binary(_, a, b) | ExprKind::Assign(_, a, b) => {
                self.expr(a, available);
                self.expr(b, available);
            }
            ExprKind::Match { value, arms } => {
                self.expr(value, available);
                for (_, a) in arms {
                    self.expr(a, available);
                }
            }
            ExprKind::Literal(_) | ExprKind::Name(_) => {}
        }
    }
}

/// Lane values of a vector or mask, for programs and tests that inspect
/// evaluator results.
pub fn lanes(value: &Value) -> Option<&[Value]> {
    match value {
        Value::Tuple(v) => Some(v),
        _ => None,
    }
}

/// Decode the packed native bytes of a vector or mask into the evaluator's
/// lane tuple. Mask lanes are all ones or all zeros.
pub fn decode(t: &Type, bytes: &[u8]) -> Option<Value> {
    let (kind, shape) = shape_of(t)?;
    let shape = shape.live().ok()?;
    if shape.scalable.is_some() && kind == Kind::Mask {
        let bits = usize::from(shape.lanes);
        let bytes = bytes.get(..bits.div_ceil(u8::BITS as usize))?;
        return Some(Value::Tuple(
            (0..bits)
                .map(|i| {
                    Value::Bool(bytes[i / u8::BITS as usize] & (1 << (i % u8::BITS as usize)) != 0)
                })
                .collect(),
        ));
    }
    let width = (shape.elem.bits() / 8) as usize;
    let lanes = bytes
        .get(..shape.bytes() as usize)?
        .chunks(width)
        .map(|lane| {
            let mut word = [0u8; 8];
            word[..width].copy_from_slice(lane);
            u64::from_le_bytes(word)
        });
    Some(Value::Tuple(match kind {
        Kind::Mask => lanes.map(|l| Value::Bool(l != 0)).collect(),
        Kind::Vec => lanes
            .map(|l| match shape.elem {
                Elem::F64 => Value::Float(f64::from_bits(l)),
                Elem::F32 => Value::Float32(f32::from_bits(l as u32)),
                Elem::I64 => Value::Int(l as i64),
                e => Value::UInt(l, e.bits()),
            })
            .collect(),
    }))
}
