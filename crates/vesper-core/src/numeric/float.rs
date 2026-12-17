//! The float semantics shared by checking, execution and codegen.
//!
//! # Float contract (`vesper.float.ieee754/1`)
//!
//! Every backend (checker, evaluator, Cranelift JIT and object backend)
//! implements this one contract. Lean extraction models `f64` as Lean's
//! `Float` and `f32` as `Float32` for the basic operations and refuses the
//! intrinsics below with a typed error; the Wasm, eBPF and verified backends
//! refuse `f32` with typed errors.
//!
//! * Float kinds are `f32` (IEEE 754 binary32) and `f64` (binary64).
//!   Operands of a binary operator have the same kind; there are no implicit
//!   conversions.
//! * An unsuffixed float literal has type `f32` where its context expects an
//!   `f32` (an annotation, a parameter, the other operand of an operator) and
//!   `f64` otherwise. An `f32` literal denotes the binary32 value nearest
//!   (ties to even) to the literal's binary64 value.
//! * `+`, `-`, `*`, `/`, `sqrt` and `fma` are the IEEE 754 operations,
//!   correctly rounded to nearest, ties to even; `fma(a, b, c)` computes
//!   `a * b + c` with one rounding. They never raise. There is no fast-math:
//!   backends do not reassociate, contract `a * b + c` into a fused
//!   multiply-add, or flush subnormals to zero (except inside
//!   `eff [ConstDenorm]`, which flushes operands and results).
//! * `%` is the exact remainder truncated toward zero (C `fmod`, Rust `%`):
//!   its sign is the dividend's.
//! * Prefix `-x` flips the sign bit and `abs(x)` clears it; both keep a NaN's
//!   payload.
//! * `min(a, b)` and `max(a, b)` are IEEE 754-2019 `minimum` and `maximum`:
//!   a NaN operand gives a NaN, and `-0.0` is less than `+0.0`.
//! * `floor`, `ceil` and `trunc` round to an integral value toward -∞, +∞
//!   and zero; `round` rounds to the nearest integral value with ties away
//!   from zero (C `round`). All four are exact and keep the sign of zero.
//! * Comparisons are IEEE 754: a NaN is unordered (every comparison but `!=`
//!   is false) and `-0.0 == +0.0`.
//! * NaN results: when an operation produces a NaN its sign and payload are
//!   unspecified (x86-64 and AArch64 differ), except in a program with an
//!   `eff [DetFloat]` function, where the result of every arithmetic
//!   operation that canonicalises (see [`MathOp::canonicalizes`]; `+ - * /`,
//!   `sqrt`, `fma`, `min`, `max`, `floor`, `ceil`, `round`, `trunc` and the
//!   float-to-float conversions) is the positive quiet NaN with an empty
//!   payload (`0x7fc00000`, `0x7ff8000000000000`). `%`, `-x` and `abs` do not
//!   canonicalise. `x != x` tests for a NaN portably.
//! * Conversions are explicit calls named after the target kind:
//!   - `widen_f64(x)` takes an `f32` or an integer kind of 32 bits or fewer,
//!     and `widen_f32(x)` an integer kind of 16 bits or fewer: they are exact,
//!     and the checker rejects any other operand.
//!   - `nearest_f32(x)` and `nearest_f64(x)` take any integer or float kind
//!     and round to nearest, ties to even. They are total: an `f64` too large
//!     for `f32` becomes an infinity and a NaN stays a NaN.
//!   - `narrow_k(x)` for an integer kind `k` and a float `x` truncates toward
//!     zero and raises `Fail[ArithOverflow]` when `x` is a NaN or the
//!     truncated value is outside `k`'s range.
//!   - `saturating_k(x)` truncates toward zero, clamps to `k`'s range and
//!     maps a NaN to zero (Rust's `as`). It is total.
//!   - `to_bits_f32(x) -> u32`, `to_bits_f64(x) -> u64`, `from_bits_f32(u32)`
//!     and `from_bits_f64(u64)` reinterpret the IEEE encoding exactly.
//! * `exp`, `ln`, `sin` and `cos` (`exp_f64`, `ln_f32`, ...) are ordinary
//!   Vesper source functions built only from the operations above, so they
//!   give the same bits on every target (see [`TRANSCENDENTALS`]).
use super::{ArithFailure, IntegerKind};
use crate::ast::Type;

/// Versioned identity of the float semantics. Change it whenever any rule
/// above changes.
pub const FLOAT_SEMANTICS: &str = "vesper.float.ieee754/1";

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
pub enum FloatKind {
    F32,
    F64,
}
/// Every float kind, in source spelling order.
pub const FLOAT_KINDS: [FloatKind; 2] = [FloatKind::F32, FloatKind::F64];
/// Whether `name` spells a float kind.
pub fn is_float_name(name: &str) -> bool {
    FloatKind::from_name(name).is_some()
}
impl FloatKind {
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "f32" => Some(Self::F32),
            "f64" => Some(Self::F64),
            _ => None,
        }
    }
    pub fn from_type(t: &Type) -> Option<Self> {
        match t {
            Type::Named(n, args) if args.is_empty() => Self::from_name(n),
            _ => None,
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Self::F32 => "f32",
            Self::F64 => "f64",
        }
    }
    pub fn ty(self) -> Type {
        Type::named(self.name())
    }
    pub fn bits(self) -> u32 {
        match self {
            Self::F32 => 32,
            Self::F64 => 64,
        }
    }
    pub fn to_bits_intrinsic(self) -> &'static str {
        match self {
            Self::F32 => "to_bits_f32",
            Self::F64 => "to_bits_f64",
        }
    }
    pub fn from_bits_intrinsic(self) -> &'static str {
        match self {
            Self::F32 => "from_bits_f32",
            Self::F64 => "from_bits_f64",
        }
    }
    /// Significand precision in bits, including the implicit bit.
    pub fn precision(self) -> u32 {
        match self {
            Self::F32 => 24,
            Self::F64 => 53,
        }
    }
    /// The unsigned integer kind of the same width (`to_bits` result).
    pub fn bits_kind(self) -> IntegerKind {
        match self {
            Self::F32 => IntegerKind::U32,
            Self::F64 => IntegerKind::U64,
        }
    }
    /// The canonical NaN's encoding (positive, quiet, empty payload).
    pub fn canonical_nan_bits(self) -> u64 {
        match self {
            Self::F32 => 0x7fc0_0000,
            Self::F64 => 0x7ff8_0000_0000_0000,
        }
    }
    /// Whether every value of the integer kind `k` is exactly a value of
    /// this float kind (`widen_f32`/`widen_f64` accept it).
    pub fn holds(self, k: IntegerKind) -> bool {
        let magnitude_bits = if k.signed() { k.bits() - 1 } else { k.bits() };
        magnitude_bits <= self.precision()
    }
}

/// A float value of either kind, the reference semantics' operand.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Float {
    F32(f32),
    F64(f64),
}
impl Float {
    pub fn kind(self) -> FloatKind {
        match self {
            Self::F32(_) => FloatKind::F32,
            Self::F64(_) => FloatKind::F64,
        }
    }
    /// The encoding, zero-extended to 64 bits.
    pub fn to_bits(self) -> u64 {
        match self {
            Self::F32(x) => u64::from(x.to_bits()),
            Self::F64(x) => x.to_bits(),
        }
    }
    /// The value of `kind` with the low `bits(kind)` bits of `bits`.
    pub fn from_bits(kind: FloatKind, bits: u64) -> Self {
        match kind {
            FloatKind::F32 => Self::F32(f32::from_bits(bits as u32)),
            FloatKind::F64 => Self::F64(f64::from_bits(bits)),
        }
    }
    pub fn is_nan(self) -> bool {
        match self {
            Self::F32(x) => x.is_nan(),
            Self::F64(x) => x.is_nan(),
        }
    }
    /// The value as an `f64` (exact).
    pub fn widen(self) -> f64 {
        match self {
            Self::F32(x) => f64::from(x),
            Self::F64(x) => x,
        }
    }
    /// The canonical NaN of this value's kind when it is a NaN.
    pub fn canonical(self) -> Self {
        if self.is_nan() {
            Self::from_bits(self.kind(), self.kind().canonical_nan_bits())
        } else {
            self
        }
    }
}

/// The math intrinsics on both float kinds. They take operands of one kind
/// and return that kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum MathOp {
    Sqrt,
    Abs,
    Floor,
    Ceil,
    Round,
    Trunc,
    Min,
    Max,
    Fma,
}
impl MathOp {
    pub const ALL: [MathOp; 9] = [
        Self::Sqrt,
        Self::Abs,
        Self::Floor,
        Self::Ceil,
        Self::Round,
        Self::Trunc,
        Self::Min,
        Self::Max,
        Self::Fma,
    ];
    pub fn name(self) -> &'static str {
        match self {
            Self::Sqrt => "sqrt",
            Self::Abs => "abs",
            Self::Floor => "floor",
            Self::Ceil => "ceil",
            Self::Round => "round",
            Self::Trunc => "trunc",
            Self::Min => "min",
            Self::Max => "max",
            Self::Fma => "fma",
        }
    }
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|op| op.name() == name)
    }
    pub fn arity(self) -> usize {
        match self {
            Self::Min | Self::Max => 2,
            Self::Fma => 3,
            _ => 1,
        }
    }
    /// Whether a NaN result is canonicalised in a `DetFloat` program (only
    /// `abs`, a sign-bit operation, keeps its operand's NaN).
    pub fn canonicalizes(self) -> bool {
        self != Self::Abs
    }
    /// The reference semantics. `args` has [`Self::arity`] operands of one
    /// kind.
    pub fn apply(self, args: &[Float]) -> Option<Float> {
        Some(match args {
            [Float::F32(a)] => Float::F32(match self {
                Self::Sqrt => a.sqrt(),
                Self::Abs => a.abs(),
                Self::Floor => a.floor(),
                Self::Ceil => a.ceil(),
                Self::Round => a.round(),
                Self::Trunc => a.trunc(),
                _ => return None,
            }),
            [Float::F64(a)] => Float::F64(match self {
                Self::Sqrt => a.sqrt(),
                Self::Abs => a.abs(),
                Self::Floor => a.floor(),
                Self::Ceil => a.ceil(),
                Self::Round => a.round(),
                Self::Trunc => a.trunc(),
                _ => return None,
            }),
            [Float::F32(a), Float::F32(b)] => Float::F32(match self {
                Self::Min => minimum_f32(*a, *b),
                Self::Max => maximum_f32(*a, *b),
                _ => return None,
            }),
            [Float::F64(a), Float::F64(b)] => Float::F64(match self {
                Self::Min => minimum_f64(*a, *b),
                Self::Max => maximum_f64(*a, *b),
                _ => return None,
            }),
            [Float::F32(a), Float::F32(b), Float::F32(c)] if self == Self::Fma => {
                Float::F32(a.mul_add(*b, *c))
            }
            [Float::F64(a), Float::F64(b), Float::F64(c)] if self == Self::Fma => {
                Float::F64(a.mul_add(*b, *c))
            }
            _ => return None,
        })
    }
}
/// The math intrinsic spelled `name`.
pub fn math_intrinsic(name: &str) -> Option<MathOp> {
    MathOp::from_name(name)
}
macro_rules! min_max {
    ($min:ident, $max:ident, $t:ty) => {
        /// IEEE 754-2019 `minimum`: NaN-propagating, `-0.0 < +0.0`.
        pub fn $min(a: $t, b: $t) -> $t {
            if a.is_nan() || b.is_nan() {
                a + b
            } else if a == b {
                // Equal operands differ at most in the sign of zero.
                if a.is_sign_negative() { a } else { b }
            } else if a < b {
                a
            } else {
                b
            }
        }
        /// IEEE 754-2019 `maximum`: NaN-propagating, `-0.0 < +0.0`.
        pub fn $max(a: $t, b: $t) -> $t {
            if a.is_nan() || b.is_nan() {
                a + b
            } else if a == b {
                if a.is_sign_negative() { b } else { a }
            } else if a > b {
                a
            } else {
                b
            }
        }
    };
}
min_max!(minimum_f32, maximum_f32, f32);
min_max!(minimum_f64, maximum_f64, f64);

/// Conversions to a float kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FloatConversion {
    /// `widen_<f>(x)`: exact; the checker rejects an operand kind that has
    /// values `f` cannot represent.
    Widen,
    /// `nearest_<f>(x)`: round to nearest, ties to even; total.
    Nearest,
}
impl FloatConversion {
    pub fn prefix(self) -> &'static str {
        match self {
            Self::Widen => super::WIDEN_PREFIX,
            Self::Nearest => "nearest_",
        }
    }
    pub fn name(self, to: FloatKind) -> String {
        format!("{}{}", self.prefix(), to.name())
    }
}
/// The conversion to a float kind spelled `name`.
pub fn float_conversion(name: &str) -> Option<(FloatConversion, FloatKind)> {
    [FloatConversion::Widen, FloatConversion::Nearest]
        .into_iter()
        .find_map(|c| Some((c, FloatKind::from_name(name.strip_prefix(c.prefix())?)?)))
}
/// Whether every value of `from` is exactly a value of `to`.
pub fn float_widens_to(from: FloatKind, to: FloatKind) -> bool {
    from <= to
}
/// The total float-to-integer conversion prefix (`saturating_<k>`).
pub const SATURATING_PREFIX: &str = "saturating_";
/// The integer kind of the saturating conversion spelled `name`.
pub fn saturating_conversion(name: &str) -> Option<IntegerKind> {
    IntegerKind::from_name(name.strip_prefix(SATURATING_PREFIX)?)
}
/// `x` converted to the float kind `to`, rounding to nearest, ties to even.
pub fn nearest_float(to: FloatKind, x: Float) -> Float {
    match (to, x) {
        (FloatKind::F32, Float::F64(x)) => Float::F32(x as f32),
        (FloatKind::F64, Float::F32(x)) => Float::F64(f64::from(x)),
        (_, x) => x,
    }
}
/// The integer value `n` (in range of some integer kind) converted to the
/// float kind `to`, rounding to nearest, ties to even.
pub fn integer_to_float(to: FloatKind, n: i128) -> Float {
    // Every in-range integer is an i64 or a u64; Rust's `as` rounds both
    // correctly (one rounding).
    match to {
        FloatKind::F32 if n < 0 => Float::F32(n as i64 as f32),
        FloatKind::F32 => Float::F32(n as u64 as f32),
        FloatKind::F64 if n < 0 => Float::F64(n as i64 as f64),
        FloatKind::F64 => Float::F64(n as u64 as f64),
    }
}
/// The exclusive real bounds `(lo, hi)` such that a truncated float `t` is
/// in `k`'s range exactly when `lo <= t < hi`. Both are powers of two (or
/// zero), so they are exact in every float kind.
pub fn truncation_bounds(k: IntegerKind) -> (f64, f64) {
    if k.signed() {
        let half = 2f64.powi(k.bits() as i32 - 1);
        (-half, half)
    } else {
        (0.0, 2f64.powi(k.bits() as i32))
    }
}
/// Checked `narrow_k(x)` of a float: truncation toward zero; a NaN or an
/// out-of-range value raises `Fail[ArithOverflow]`.
pub fn float_to_integer_checked(k: IntegerKind, x: Float) -> Result<i128, ArithFailure> {
    let t = x.widen().trunc();
    let (lo, hi) = truncation_bounds(k);
    if lo <= t && t < hi {
        Ok(t as i128)
    } else {
        Err(ArithFailure::Overflow)
    }
}
/// Total `saturating_k(x)`: truncation toward zero, clamped to `k`'s range,
/// NaN to zero.
pub fn float_to_integer_saturating(k: IntegerKind, x: Float) -> i128 {
    let t = x.widen().trunc();
    if t.is_nan() {
        0
    } else if t <= k.min() as f64 {
        k.min()
    } else if t >= k.max() as f64 {
        k.max()
    } else {
        t as i128
    }
}

/// Prefix of the float-to-bits intrinsics (`to_bits_<f>`).
pub const TO_BITS_PREFIX: &str = "to_bits_";
/// Prefix of the bits-to-float intrinsics (`from_bits_<f>`).
pub const FROM_BITS_PREFIX: &str = "from_bits_";
/// Suffix of the associated spelling of a bits-to-float intrinsic
/// (`<f>::from_bits`).
pub const FROM_BITS_PATH_SUFFIX: &str = "::from_bits";
/// The bit-reinterpretation intrinsics: `to_bits_<f>` (`true`) and
/// `from_bits_<f>` (`false`).
pub fn bits_intrinsic(name: &str) -> Option<(bool, FloatKind)> {
    if let Some(k) = name.strip_prefix(TO_BITS_PREFIX) {
        return Some((true, FloatKind::from_name(k)?));
    }
    Some((
        false,
        FloatKind::from_name(
            name.strip_prefix(FROM_BITS_PREFIX)
                .or_else(|| name.strip_suffix(FROM_BITS_PATH_SUFFIX))?,
        )?,
    ))
}

/// Whether `name` is a float intrinsic: a math operation, a conversion to a
/// float kind, a saturating conversion or a bit reinterpretation. (A
/// checked `narrow_k` of a float is an integer [`super::conversion`].)
pub fn is_float_intrinsic(name: &str) -> bool {
    math_intrinsic(name).is_some()
        || float_conversion(name).is_some()
        || saturating_conversion(name).is_some()
        || bits_intrinsic(name).is_some()
}

/// The transcendental source functions (`vesper.float.ieee754/1`): one per
/// function and float kind, spelled `<function>_<kind>`.
///
/// The `f64` functions are fdlibm's algorithms (as in musl): `exp` and `ln`
/// are within one ulp; `sin` and `cos` reduce their argument with a
/// three-part Cody–Waite reduction by π/2 for `|x| < 2^20·π/2` and a
/// Payne–Hanek reduction using 1344 bits (21 × `u64` words) of `2/π` for
/// larger finite arguments, staying within one ulp across the entire finite
/// range. The `f32` functions evaluate the `f64` function and round once.
pub const TRANSCENDENTALS: [&str; 4] = ["exp", "ln", "sin", "cos"];
/// The transcendental function `name`: its function and float kind.
pub fn transcendental(name: &str) -> Option<(&'static str, FloatKind)> {
    let (f, k) = name.rsplit_once('_')?;
    let f = TRANSCENDENTALS.into_iter().find(|t| *t == f)?;
    Some((f, FloatKind::from_name(k)?))
}
/// The helper functions each transcendental's source calls.
fn transcendental_helpers(name: &str) -> &'static [&'static str] {
    match name {
        "sin_f64" | "cos_f64" => &[
            "float_kernel_sin_f64",
            "float_kernel_cos_f64",
            "float_rem_pio2_f64",
        ],
        "exp_f32" => &["exp_f64"],
        "ln_f32" => &["ln_f64"],
        "sin_f32" => &["sin_f64"],
        "cos_f32" => &["cos_f64"],
        _ => &[],
    }
}
/// Every source function `name` needs (itself and its helpers,
/// transitively), in a stable order.
pub fn transcendental_closure(name: &str) -> Vec<&'static str> {
    let mut out: Vec<&'static str> = Vec::new();
    fn visit(name: &str, out: &mut Vec<&'static str>) {
        let Some(known) = ALL_SOURCES.iter().find(|n| **n == name) else {
            return;
        };
        if out.contains(known) {
            return;
        }
        out.push(known);
        for h in transcendental_helpers(name) {
            visit(h, out);
        }
    }
    visit(name, &mut out);
    out
}
const ALL_SOURCES: [&str; 11] = [
    "exp_f64",
    "ln_f64",
    "sin_f64",
    "cos_f64",
    "exp_f32",
    "ln_f32",
    "sin_f32",
    "cos_f32",
    "float_kernel_sin_f64",
    "float_kernel_cos_f64",
    "float_rem_pio2_f64",
];
/// Vesper source of the transcendental function or helper `name`.
pub fn transcendental_source(name: &str) -> Option<&'static str> {
    Some(match name {
        "exp_f64" => EXP_F64,
        "ln_f64" => LN_F64,
        "sin_f64" => SIN_F64,
        "cos_f64" => COS_F64,
        "exp_f32" => "fn exp_f32(x: f32) -> f32 { nearest_f32(exp_f64(widen_f64(x))) }",
        "ln_f32" => "fn ln_f32(x: f32) -> f32 { nearest_f32(ln_f64(widen_f64(x))) }",
        "sin_f32" => "fn sin_f32(x: f32) -> f32 { nearest_f32(sin_f64(widen_f64(x))) }",
        "cos_f32" => "fn cos_f32(x: f32) -> f32 { nearest_f32(cos_f64(widen_f64(x))) }",
        "float_kernel_sin_f64" => KERNEL_SIN,
        "float_kernel_cos_f64" => KERNEL_COS,
        "float_rem_pio2_f64" => REM_PIO2,
        _ => return None,
    })
}

// fdlibm e_exp.c (musl exp.c): k = round(x / ln2), r = x - k*ln2 in two
// parts, a rational approximation of exp(r), and a scale by 2^k.
const EXP_F64: &str = r#"fn exp_f64(x: f64) -> f64 {
    let bits: u64 = to_bits_f64(x);
    let hx: u64 = (bits >> 32) & 2147483647;
    let negative: bool = (bits >> 63) == 1;
    if x != x {
        x
    } else if x > 709.782712893383973096 {
        from_bits_f64(9218868437227405312)
    } else if x < -745.13321910194110842 {
        0.0
    } else if hx < 1043333120 {
        1.0 + x
    } else {
        let k: i64 = if hx > 1071001154 {
            if hx < 1072734898 {
                if negative { -1 } else { 1 }
            } else {
                let half: f64 = if negative { -0.5 } else { 0.5 };
                saturating_i64(1.44269504088896338700 * x + half)
            }
        } else {
            0
        };
        let kf: f64 = nearest_f64(k);
        let hi: f64 = x - kf * 6.93147180369123816490e-01;
        let lo: f64 = kf * 1.90821492927058770002e-10;
        let r: f64 = if k == 0 { x } else { hi - lo };
        let t: f64 = r * r;
        let c: f64 = r - t * (1.66666666666666019037e-01 + t * (-2.77777777770155933842e-03 + t * (6.61375632143793436117e-05 + t * (-1.65339022054652515390e-06 + t * 4.13813679705723846039e-08))));
        if k == 0 {
            1.0 - ((r * c) / (c - 2.0) - r)
        } else {
            let y: f64 = 1.0 - ((lo - (r * c) / (2.0 - c)) - hi);
            if k > 1023 {
                y * 2.0 * from_bits_f64(9214364837600034816)
            } else if k >= -1021 {
                y * from_bits_f64(wrapping_u64(wrapping_add(k, 1023)) << 52)
            } else {
                y * from_bits_f64(wrapping_u64(wrapping_add(k, 2023)) << 52) * from_bits_f64(103582791429521408)
            }
        }
    }
}"#;

// fdlibm e_log.c: x = 2^k * (1 + f) with sqrt(2)/2 < 1 + f < sqrt(2), and
// log(1 + f) = 2s + 2s/3 s^2 + ... with s = f / (2 + f).
const LN_F64: &str = r#"fn ln_f64(x: f64) -> f64 {
    let raw: u64 = to_bits_f64(x);
    if x != x {
        x
    } else if (raw & 9223372036854775807) == 0 {
        from_bits_f64(18442240474082181120)
    } else if (raw >> 63) == 1 {
        from_bits_f64(9221120237041090560)
    } else if raw >= 9218868437227405312 {
        x
    } else {
        let subnormal: bool = raw < 4503599627370496;
        let scaled: f64 = if subnormal { x * 1.80143985094819840000e+16 } else { x };
        let bits: u64 = to_bits_f64(scaled);
        let high: u64 = bits >> 32;
        let bias: i64 = if subnormal { 1077 } else { 1023 };
        let k0: i64 = wrapping_sub(wrapping_i64(high >> 20), bias);
        let hx: u64 = high & 1048575;
        let i: u64 = wrapping_add(hx, 614244) & 1048576;
        let k: i64 = wrapping_add(k0, wrapping_i64(i >> 20));
        let m: f64 = from_bits_f64((((hx | (i ^ 1072693248))) << 32) | (bits & 4294967295));
        let f: f64 = m - 1.0;
        let dk: f64 = nearest_f64(k);
        if (wrapping_add(hx, 2) & 1048575) < 3 {
            if f == 0.0 {
                if k == 0 { 0.0 } else { dk * 6.93147180369123816490e-01 + dk * 1.90821492927058770002e-10 }
            } else {
                let r: f64 = f * f * (0.5 - 0.33333333333333333 * f);
                if k == 0 { f - r } else { dk * 6.93147180369123816490e-01 - ((r - dk * 1.90821492927058770002e-10) - f) }
            }
        } else {
            let s: f64 = f / (2.0 + f);
            let z: f64 = s * s;
            let w: f64 = z * z;
            let t1: f64 = w * (3.999999999940941908e-01 + w * (2.222219843214978396e-01 + w * 1.531383769920937332e-01));
            let t2: f64 = z * (6.666666666666735130e-01 + w * (2.857142874366239149e-01 + w * (1.818357216161805012e-01 + w * 1.479819860511658591e-01)));
            let r: f64 = t2 + t1;
            let large: bool = hx >= 398458 && hx <= 440401;
            if large {
                let hfsq: f64 = 0.5 * f * f;
                if k == 0 { f - (hfsq - s * (hfsq + r)) } else { dk * 6.93147180369123816490e-01 - ((hfsq - (s * (hfsq + r) + dk * 1.90821492927058770002e-10)) - f) }
            } else {
                if k == 0 { f - s * (f - r) } else { dk * 6.93147180369123816490e-01 - ((s * (f - r) - dk * 1.90821492927058770002e-10) - f) }
            }
        }
    }
}"#;

// musl __sin.c: sin(x + y) on [-pi/4, pi/4]; `tail` says whether y is used.
const KERNEL_SIN: &str = r#"fn float_kernel_sin_f64(x: f64, y: f64, tail: bool) -> f64 {
    let z: f64 = x * x;
    let w: f64 = z * z;
    let r: f64 = 8.33333333332248946124e-03 + z * (-1.98412698298579493134e-04 + z * 2.75573137070700676789e-06) + z * w * (-2.50507602534068634195e-08 + z * 1.58969099521155010221e-10);
    let v: f64 = z * x;
    if tail {
        x - ((z * (0.5 * y - v * r) - y) - v * -1.66666666666666324348e-01)
    } else {
        x + v * (-1.66666666666666324348e-01 + z * r)
    }
}"#;

// musl __cos.c: cos(x + y) on [-pi/4, pi/4].
const KERNEL_COS: &str = r#"fn float_kernel_cos_f64(x: f64, y: f64) -> f64 {
    let z: f64 = x * x;
    let w: f64 = z * z;
    let r: f64 = z * (4.16666666666666019037e-02 + z * (-1.38888888888741095749e-03 + z * 2.48015872894767294178e-05)) + w * w * (-2.75573143513906633035e-07 + z * (2.08757232129817482790e-09 + z * -1.13596475577881948265e-11));
    let hz: f64 = 0.5 * z;
    let one_minus: f64 = 1.0 - hz;
    one_minus + (((1.0 - one_minus) - hz) + (z * r - x * y))
}"#;

// musl __rem_pio2.c: three-part Cody-Waite reduction for |x| < 2^20*pi/2,
// and Payne-Hanek reduction with 1344 bits (21 x u64 words) of 2/pi for
// larger finite arguments (|x| >= 2^20*pi/2). Returns (n mod 4, y0, y1)
// with x = n*(pi/2) + y0 + y1 (mod 2*pi) and y0 + y1 in [-pi/4, pi/4].
const REM_PIO2: &str = r#"fn float_rem_pio2_f64(x: f64) -> (i64, f64, f64) {
    let bits: u64 = to_bits_f64(x);
    let abs_hi_mask: u64 = 2147483647;
    let cody_waite_limit_hi: u64 = 1094263291;
    let ix: u64 = (bits >> 32) & abs_hi_mask;
    if ix < cody_waite_limit_hi {
        let ex: i64 = wrapping_i64((bits >> 52) & 2047);
        let fnv: f64 = x * 6.36619772367581382433e-01 + 6755399441055744.0 - 6755399441055744.0;
        let n: i64 = saturating_i64(fnv) & 3;
        let r1: f64 = x - fnv * 1.57079632673412561417e+00;
        let w1: f64 = fnv * 6.07710050650619224932e-11;
        let y1: f64 = r1 - w1;
        let ey1: i64 = wrapping_i64((to_bits_f64(y1) >> 52) & 2047);
        if wrapping_sub(ex, ey1) > 16 {
            let t2: f64 = r1;
            let v2: f64 = fnv * 6.07710050630396597660e-11;
            let r2: f64 = t2 - v2;
            let w2: f64 = fnv * 2.02226624879595063154e-21 - ((t2 - r2) - v2);
            let y2: f64 = r2 - w2;
            let ey2: i64 = wrapping_i64((to_bits_f64(y2) >> 52) & 2047);
            if wrapping_sub(ex, ey2) > 49 {
                let t3: f64 = r2;
                let v3: f64 = fnv * 2.02226624871116645580e-21;
                let r3: f64 = t3 - v3;
                let w3: f64 = fnv * 8.47842766036889956997e-32 - ((t3 - r3) - v3);
                let y3: f64 = r3 - w3;
                (n, y3, (r3 - y3) - w3)
            } else {
                (n, y2, (r2 - y2) - w2)
            }
        } else {
            (n, y1, (r1 - y1) - w1)
        }
    } else {
        let neg: bool = (bits >> 63) == 1;
        let exp_mask: u64 = 2047;
        let mant_mask: u64 = 4503599627370495;
        let implicit_bit: u64 = 4503599627370496;
        let lo32_mask: u64 = 4294967295;
        let bit_pos_bias: u64 = 1013;
        let shift_mask: u64 = 63;
        let word_bits: u64 = 64;
        let quadrant_mask: u64 = 3;
        let quadrant_mod: u64 = 4;

        let exp_biased: u64 = (bits >> 52) & exp_mask;
        let mant: u64 = (bits & mant_mask) | implicit_bit;
        let bit_pos: u64 = wrapping_sub(exp_biased, bit_pos_bias);
        let word_idx: u64 = bit_pos >> 6;
        let bit_rem: u64 = bit_pos & shift_mask;

        // 21 x u64 words of 2/pi after the binary point (1344 bits), prefixed
        // by w00 = 0 so bit_pos = exp_biased - 1013 >= 30 indexes uniformly.
        let w00: u64 = 0;
        let w01: u64 = 11743562013128004905;
        let w02: u64 = 18169587780923219392;
        let w03: u64 = 15808362127397457985;
        let w04: u64 = 18325537948574664033;
        let w05: u64 = 13196794004601950944;
        let w06: u64 = 452944820249399836;
        let w07: u64 = 18311050168422213438;
        let w08: u64 = 16754012890938950788;
        let w09: u64 = 16833452818741296705;
        let w10: u64 = 4148332274289687028;
        let w11: u64 = 11278244420634880059;
        let w12: u64 = 2303758334597371919;
        let w13: u64 = 17235013589178936607;
        let w14: u64 = 7869616827067468215;
        let w15: u64 = 5712322887342352941;
        let w16: u64 = 8441921394348257659;
        let w17: u64 = 4397547296490951402;
        let w18: u64 = 7780917995555872008;
        let w19: u64 = 6197850593633725355;
        let w20: u64 = 17352294737506481693;
        let w21: u64 = 12241788059513133832;

        let mut v0: u64 = 0;
        let mut v1: u64 = 0;
        let mut v2: u64 = 0;
        let mut v3: u64 = 0;
        let mut v4: u64 = 0;
        if word_idx == 0 {
            v0 = w00; v1 = w01; v2 = w02; v3 = w03; v4 = w04;
        } else if word_idx == 1 {
            v0 = w01; v1 = w02; v2 = w03; v3 = w04; v4 = w05;
        } else if word_idx == 2 {
            v0 = w02; v1 = w03; v2 = w04; v3 = w05; v4 = w06;
        } else if word_idx == 3 {
            v0 = w03; v1 = w04; v2 = w05; v3 = w06; v4 = w07;
        } else if word_idx == 4 {
            v0 = w04; v1 = w05; v2 = w06; v3 = w07; v4 = w08;
        } else if word_idx == 5 {
            v0 = w05; v1 = w06; v2 = w07; v3 = w08; v4 = w09;
        } else if word_idx == 6 {
            v0 = w06; v1 = w07; v2 = w08; v3 = w09; v4 = w10;
        } else if word_idx == 7 {
            v0 = w07; v1 = w08; v2 = w09; v3 = w10; v4 = w11;
        } else if word_idx == 8 {
            v0 = w08; v1 = w09; v2 = w10; v3 = w11; v4 = w12;
        } else if word_idx == 9 {
            v0 = w09; v1 = w10; v2 = w11; v3 = w12; v4 = w13;
        } else if word_idx == 10 {
            v0 = w10; v1 = w11; v2 = w12; v3 = w13; v4 = w14;
        } else if word_idx == 11 {
            v0 = w11; v1 = w12; v2 = w13; v3 = w14; v4 = w15;
        } else if word_idx == 12 {
            v0 = w12; v1 = w13; v2 = w14; v3 = w15; v4 = w16;
        } else if word_idx == 13 {
            v0 = w13; v1 = w14; v2 = w15; v3 = w16; v4 = w17;
        } else if word_idx == 14 {
            v0 = w14; v1 = w15; v2 = w16; v3 = w17; v4 = w18;
        } else if word_idx == 15 {
            v0 = w15; v1 = w16; v2 = w17; v3 = w18; v4 = w19;
        } else if word_idx == 16 {
            v0 = w16; v1 = w17; v2 = w18; v3 = w19; v4 = w20;
        } else {
            v0 = w17; v1 = w18; v2 = w19; v3 = w20; v4 = w21;
        };

        let mut g0: u64 = v0;
        let mut g1: u64 = v1;
        let mut g2: u64 = v2;
        let mut g3: u64 = v3;
        if bit_rem != 0 {
            let rshift_raw: u64 = wrapping_sub(word_bits, bit_rem);
            let rshift: u64 = rshift_raw & shift_mask;
            g0 = (v0 <<% bit_rem) | (v1 >>% rshift);
            g1 = (v1 <<% bit_rem) | (v2 >>% rshift);
            g2 = (v2 <<% bit_rem) | (v3 >>% rshift);
            g3 = (v3 <<% bit_rem) | (v4 >>% rshift);
        };

        // Multiply 55-bit u = 4 * mant by 256-bit fraction (g0, g1, g2, g3).
        let u: u64 = mant << 2;
        let u_hi: u64 = u >> 32;
        let u_lo: u64 = u & lo32_mask;

        let g3_hi: u64 = g3 >> 32;
        let g3_lo: u64 = g3 & lo32_mask;
        let p3_0: u64 = wrapping_mul(u_lo, g3_lo);
        let p3_1: u64 = wrapping_mul(u_lo, g3_hi);
        let p3_2: u64 = wrapping_mul(u_hi, g3_lo);
        let p3_3: u64 = wrapping_mul(u_hi, g3_hi);
        let m3: u64 = wrapping_add(wrapping_add(p3_0 >> 32, p3_1 & lo32_mask), p3_2 & lo32_mask);
        let h3: u64 = wrapping_add(wrapping_add(p3_3, p3_1 >> 32), wrapping_add(p3_2 >> 32, m3 >> 32));

        let g2_hi: u64 = g2 >> 32;
        let g2_lo: u64 = g2 & lo32_mask;
        let p2_0: u64 = wrapping_mul(u_lo, g2_lo);
        let p2_1: u64 = wrapping_mul(u_lo, g2_hi);
        let p2_2: u64 = wrapping_mul(u_hi, g2_lo);
        let p2_3: u64 = wrapping_mul(u_hi, g2_hi);
        let m2: u64 = wrapping_add(wrapping_add(p2_0 >> 32, p2_1 & lo32_mask), p2_2 & lo32_mask);
        let l2: u64 = (p2_0 & lo32_mask) | ((m2 & lo32_mask) << 32);
        let h2: u64 = wrapping_add(wrapping_add(p2_3, p2_1 >> 32), wrapping_add(p2_2 >> 32, m2 >> 32));

        let g1_hi: u64 = g1 >> 32;
        let g1_lo: u64 = g1 & lo32_mask;
        let p1_0: u64 = wrapping_mul(u_lo, g1_lo);
        let p1_1: u64 = wrapping_mul(u_lo, g1_hi);
        let p1_2: u64 = wrapping_mul(u_hi, g1_lo);
        let p1_3: u64 = wrapping_mul(u_hi, g1_hi);
        let m1: u64 = wrapping_add(wrapping_add(p1_0 >> 32, p1_1 & lo32_mask), p1_2 & lo32_mask);
        let l1: u64 = (p1_0 & lo32_mask) | ((m1 & lo32_mask) << 32);
        let h1: u64 = wrapping_add(wrapping_add(p1_3, p1_1 >> 32), wrapping_add(p1_2 >> 32, m1 >> 32));

        let g0_hi: u64 = g0 >> 32;
        let g0_lo: u64 = g0 & lo32_mask;
        let p0_0: u64 = wrapping_mul(u_lo, g0_lo);
        let p0_1: u64 = wrapping_mul(u_lo, g0_hi);
        let p0_2: u64 = wrapping_mul(u_hi, g0_lo);
        let p0_3: u64 = wrapping_mul(u_hi, g0_hi);
        let m0: u64 = wrapping_add(wrapping_add(p0_0 >> 32, p0_1 & lo32_mask), p0_2 & lo32_mask);
        let l0: u64 = (p0_0 & lo32_mask) | ((m0 & lo32_mask) << 32);
        let h0: u64 = wrapping_add(wrapping_add(p0_3, p0_1 >> 32), wrapping_add(p0_2 >> 32, m0 >> 32));

        let s2: u64 = wrapping_add(l2, h3);
        let c2: u64 = if s2 < l2 { 1 } else { 0 };
        let t1: u64 = wrapping_add(h2, c2);
        let s1: u64 = wrapping_add(l1, t1);
        let c1: u64 = if s1 < l1 { 1 } else { 0 };
        let t0: u64 = wrapping_add(h1, c1);
        let s0: u64 = wrapping_add(l0, t0);
        let c0: u64 = if s0 < l0 { 1 } else { 0 };
        let q_full: u64 = wrapping_add(h0, c0);

        let f_neg: bool = (s0 >> 63) == 1;
        let q_adj: u64 = if f_neg {
            wrapping_add(q_full, 1) & quadrant_mask
        } else {
            q_full & quadrant_mask
        };

        let mut fw0: u64 = s0;
        let mut fw1: u64 = s1;
        let mut fw2: u64 = s2;
        if f_neg {
            let nw2: u64 = wrapping_sub(0, s2);
            let b2: u64 = if s2 != 0 { 1 } else { 0 };
            let nw1: u64 = wrapping_sub(wrapping_sub(0, s1), b2);
            let b1: u64 = if s1 != 0 || b2 != 0 { 1 } else { 0 };
            let nw0: u64 = wrapping_sub(wrapping_sub(0, s0), b1);
            fw0 = nw0;
            fw1 = nw1;
            fw2 = nw2;
        };

        let n_final: u64 = if neg {
            wrapping_sub(quadrant_mod, q_adj) & quadrant_mask
        } else {
            q_adj
        };
        let y_neg: bool = neg != f_neg;

        let mut lz: i64 = 0;
        if fw0 == 0 {
            fw0 = fw1;
            fw1 = fw2;
            fw2 = 0;
            lz = wrapping_add(lz, 64);
        };
        if fw0 == 0 {
            fw0 = fw1;
            fw1 = 0;
            lz = wrapping_add(lz, 64);
        };

        if fw0 == 0 {
            (wrapping_i64(n_final), 0.0, 0.0)
        } else {
            let mut nlz: u64 = 0;
            let mut tv: u64 = fw0;
            if (tv >> 32) == 0 { nlz = wrapping_add(nlz, 32); tv = tv << 32; };
            if (tv >> 48) == 0 { nlz = wrapping_add(nlz, 16); tv = tv << 16; };
            if (tv >> 56) == 0 { nlz = wrapping_add(nlz, 8); tv = tv << 8; };
            if (tv >> 60) == 0 { nlz = wrapping_add(nlz, 4); tv = tv << 4; };
            if (tv >> 62) == 0 { nlz = wrapping_add(nlz, 2); tv = tv << 2; };
            if (tv >> 63) == 0 { nlz = wrapping_add(nlz, 1); };
            if nlz != 0 {
                let rsh_raw: u64 = wrapping_sub(word_bits, nlz);
                let rsh: u64 = rsh_raw & shift_mask;
                let lsh: u64 = nlz & shift_mask;
                fw0 = (fw0 <<% lsh) | (fw1 >>% rsh);
                fw1 = (fw1 <<% lsh) | (fw2 >>% rsh);
                lz = wrapping_add(lz, wrapping_i64(nlz));
            };

            let chunk26_mask: u64 = 67108863;
            let low12_mask: u64 = 4095;
            let scale_bias_0: i64 = 997;
            let scale_bias_1: i64 = 971;
            let scale_bias_2: i64 = 945;
            let scale_bias_3: i64 = 919;

            let f0: f64 = nearest_f64(fw0 >> 38) * from_bits_f64(wrapping_u64(wrapping_sub(scale_bias_0, lz)) << 52);
            let f1: f64 = nearest_f64((fw0 >> 12) & chunk26_mask) * from_bits_f64(wrapping_u64(wrapping_sub(scale_bias_1, lz)) << 52);
            let f2: f64 = nearest_f64(((fw0 & low12_mask) << 14) | (fw1 >> 50)) * from_bits_f64(wrapping_u64(wrapping_sub(scale_bias_2, lz)) << 52);
            let f3: f64 = nearest_f64((fw1 >> 24) & chunk26_mask) * from_bits_f64(wrapping_u64(wrapping_sub(scale_bias_3, lz)) << 52);

            let pio2_p0: f64 = from_bits_f64(4609753056920207360);
            let pio2_p1: f64 = from_bits_f64(4472368300499664896);
            let pio2_p2: f64 = from_bits_f64(4348896568347574382);

            let prod0: f64 = f0 * pio2_p0;
            let prod1: f64 = f1 * pio2_p0;
            let prod2: f64 = f0 * pio2_p1;
            let prod3: f64 = f2 * pio2_p0 + f1 * pio2_p1 + f0 * pio2_p2 + f3 * pio2_p0 + f2 * pio2_p1 + f1 * pio2_p2;

            let sum1: f64 = prod0 + prod1;
            let err1: f64 = (prod0 - sum1) + prod1;
            let sum2: f64 = sum1 + prod2;
            let err2: f64 = (sum1 - sum2) + prod2;
            let lo_sum: f64 = (err1 + err2) + prod3;
            let y0_abs: f64 = sum2 + lo_sum;
            let y1_abs: f64 = (sum2 - y0_abs) + lo_sum;

            if y_neg {
                (wrapping_i64(n_final), -y0_abs, -y1_abs)
            } else {
                (wrapping_i64(n_final), y0_abs, y1_abs)
            }
        }
    }
}"#;

// musl sin.c.
const SIN_F64: &str = r#"fn sin_f64(x: f64) -> f64 {
    let ix: u64 = (to_bits_f64(x) >> 32) & 2147483647;
    if ix <= 1072243195 {
        if ix < 1045430272 {
            x
        } else {
            float_kernel_sin_f64(x, 0.0, false)
        }
    } else if x != x {
        x
    } else if ix >= 2146435072 {
        from_bits_f64(9221120237041090560)
    } else {
        let (n, y0, y1) = float_rem_pio2_f64(x);
        if n == 0 {
            float_kernel_sin_f64(y0, y1, true)
        } else if n == 1 {
            float_kernel_cos_f64(y0, y1)
        } else if n == 2 {
            -float_kernel_sin_f64(y0, y1, true)
        } else {
            -float_kernel_cos_f64(y0, y1)
        }
    }
}"#;

// musl cos.c.
const COS_F64: &str = r#"fn cos_f64(x: f64) -> f64 {
    let ix: u64 = (to_bits_f64(x) >> 32) & 2147483647;
    if ix <= 1072243195 {
        if ix < 1044816030 {
            1.0
        } else {
            float_kernel_cos_f64(x, 0.0)
        }
    } else if x != x {
        x
    } else if ix >= 2146435072 {
        from_bits_f64(9221120237041090560)
    } else {
        let (n, y0, y1) = float_rem_pio2_f64(x);
        if n == 0 {
            float_kernel_cos_f64(y0, y1)
        } else if n == 1 {
            -float_kernel_sin_f64(y0, y1, true)
        } else if n == 2 {
            -float_kernel_cos_f64(y0, y1)
        } else {
            float_kernel_sin_f64(y0, y1, true)
        }
    }
}"#;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn names() {
        assert_eq!(FloatKind::from_name("f32"), Some(FloatKind::F32));
        assert_eq!(math_intrinsic("fma").map(MathOp::arity), Some(3));
        assert_eq!(
            float_conversion("nearest_f32"),
            Some((FloatConversion::Nearest, FloatKind::F32))
        );
        assert_eq!(float_conversion("widen_u64"), None);
        assert_eq!(
            saturating_conversion("saturating_i8"),
            Some(IntegerKind::I8)
        );
        assert_eq!(bits_intrinsic("to_bits_f64"), Some((true, FloatKind::F64)));
        assert_eq!(
            bits_intrinsic("from_bits_f32"),
            Some((false, FloatKind::F32))
        );
        assert_eq!(transcendental("exp_f32"), Some(("exp", FloatKind::F32)));
        assert_eq!(transcendental("tan_f32"), None);
        assert_eq!(
            transcendental_closure("sin_f32"),
            vec![
                "sin_f32",
                "sin_f64",
                "float_kernel_sin_f64",
                "float_kernel_cos_f64",
                "float_rem_pio2_f64"
            ]
        );
        assert!(FloatKind::F64.holds(IntegerKind::U32));
        assert!(FloatKind::F64.holds(IntegerKind::I32));
        assert!(!FloatKind::F64.holds(IntegerKind::I64));
        assert!(FloatKind::F32.holds(IntegerKind::I16));
        assert!(!FloatKind::F32.holds(IntegerKind::U32));
    }
    #[test]
    fn minimum_maximum() {
        assert!(minimum_f64(-0.0, 0.0).is_sign_negative());
        assert!(minimum_f64(0.0, -0.0).is_sign_negative());
        assert!(maximum_f64(-0.0, 0.0).is_sign_positive());
        assert!(maximum_f32(0.0, -0.0).is_sign_positive());
        assert!(minimum_f64(f64::NAN, 1.0).is_nan());
        assert!(maximum_f32(1.0, f32::NAN).is_nan());
        assert_eq!(minimum_f64(1.0, 2.0), 1.0);
        assert_eq!(maximum_f64(1.0, 2.0), 2.0);
        assert_eq!(
            MathOp::Round.apply(&[Float::F64(-2.5)]),
            Some(Float::F64(-3.0))
        );
        assert_eq!(
            MathOp::Fma.apply(&[Float::F32(1.0), Float::F32(2.0), Float::F32(3.0)]),
            Some(Float::F32(5.0))
        );
    }
    #[test]
    fn float_integer_conversions() {
        use IntegerKind as K;
        assert_eq!(float_to_integer_checked(K::I8, Float::F64(127.9)), Ok(127));
        assert_eq!(
            float_to_integer_checked(K::I8, Float::F64(-128.9)),
            Ok(-128)
        );
        assert_eq!(
            float_to_integer_checked(K::I8, Float::F64(128.0)),
            Err(ArithFailure::Overflow)
        );
        assert_eq!(float_to_integer_checked(K::U8, Float::F64(-0.9)), Ok(0));
        assert_eq!(
            float_to_integer_checked(K::U64, Float::F64(f64::NAN)),
            Err(ArithFailure::Overflow)
        );
        assert_eq!(
            float_to_integer_checked(K::I64, Float::F64(-9223372036854775808.0)),
            Ok(i64::MIN as i128)
        );
        assert_eq!(
            float_to_integer_checked(K::I64, Float::F64(9223372036854775808.0)),
            Err(ArithFailure::Overflow)
        );
        assert_eq!(float_to_integer_saturating(K::U8, Float::F32(300.0)), 255);
        assert_eq!(float_to_integer_saturating(K::I16, Float::F32(f32::NAN)), 0);
        assert_eq!(
            float_to_integer_saturating(K::I64, Float::F64(f64::INFINITY)),
            i64::MAX as i128
        );
        assert_eq!(
            float_to_integer_saturating(K::U64, Float::F64(1e300)),
            u64::MAX as i128
        );
        assert_eq!(
            integer_to_float(FloatKind::F32, 16777217),
            Float::F32(16777216.0)
        );
        assert_eq!(
            integer_to_float(FloatKind::F64, u64::MAX as i128),
            Float::F64(18446744073709551616.0)
        );
        assert_eq!(
            nearest_float(FloatKind::F32, Float::F64(1e300)),
            Float::F32(f32::INFINITY)
        );
    }
}
