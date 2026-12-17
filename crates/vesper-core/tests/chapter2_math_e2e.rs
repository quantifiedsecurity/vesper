//! Opaque-box E2E tests for Chapter 2 float and transcendental public APIs (`vesper-core`).

use vesper_core::numeric::{
    ArithFailure, IntegerKind,
    float::{
        FLOAT_KINDS, FLOAT_SEMANTICS, Float, FloatConversion, FloatKind, MathOp, TRANSCENDENTALS,
        bits_intrinsic, float_conversion, float_to_integer_checked, float_to_integer_saturating,
        float_widens_to, integer_to_float, is_float_intrinsic, is_float_name, math_intrinsic,
        maximum_f32, maximum_f64, minimum_f32, minimum_f64, nearest_float, saturating_conversion,
        transcendental, transcendental_closure, transcendental_source, truncation_bounds,
    },
};

const EXPECTED_FLOAT_SEMANTICS: &str = "vesper.float.ieee754/1";
const EXPECTED_TRANSCENDENTAL_COUNT: usize = 4;
const EXPECTED_FLOAT_KIND_COUNT: usize = 2;
const EXPECTED_MATH_OP_COUNT: usize = 9;
const F32_BITS: u32 = 32;
const F64_BITS: u32 = 64;
const F32_PRECISION: u32 = 24;
const F64_PRECISION: u32 = 53;
const CANONICAL_F32_NAN_BITS: u64 = 0x7fc0_0000;
const CANONICAL_F64_NAN_BITS: u64 = 0x7ff8_0000_0000_0000;
const CUSTOM_F32_NEG_NAN_BITS: u32 = 0xffc0_0042;
const CUSTOM_F64_NEG_NAN_BITS: u64 = 0xfff8_0000_0000_0042;
const F32_SIGN_BIT_MASK: u32 = 1u32 << 31;
const F64_SIGN_BIT_MASK: u64 = 1u64 << 63;
const UNARY_ARITY: usize = 1;
const BINARY_ARITY: usize = 2;
const TERNARY_ARITY: usize = 3;
const F32_TIE_DOWN_INT: i128 = 16_777_217;
const F32_TIE_DOWN_ROUNDED: f32 = 16_777_216.0;
const F32_TIE_UP_INT: i128 = 16_777_219;
const F32_TIE_UP_ROUNDED: f32 = 16_777_220.0;
const F64_TIE_DOWN_INT: i128 = 9_007_199_254_740_993;
const F64_TIE_DOWN_ROUNDED: f64 = 9_007_199_254_740_992.0;
const F64_TIE_UP_INT: i128 = 9_007_199_254_740_995;
const F64_TIE_UP_ROUNDED: f64 = 9_007_199_254_740_996.0;
const F64_TO_F32_TIE_DOWN: f64 = 16_777_217.0;
const F64_TO_F32_TIE_UP: f64 = 16_777_219.0;
const NEG_UNDERFLOW_TO_F32_ZERO: f64 = -1e-100;
const I8_OVERFLOW_BOUND: f64 = 128.0;
const I8_OVERFLOW_BOUND_F32: f32 = 128.0;
const I64_MIN_AS_F64: f64 = -9_223_372_036_854_775_808.0;
const I64_MAX_PLUS_ONE_AS_F64: f64 = 9_223_372_036_854_775_808.0;
const U64_MAX_PLUS_ONE_AS_F64: f64 = 18_446_744_073_709_551_616.0;
const LARGE_FINITE_F64: f64 = 1e300;
const MIN_SOURCE_LENGTH: usize = 20;

mod tier1_feature_coverage {
    use super::*;

    #[test]
    fn transcendentals_registry_lists_exp_ln_sin_cos() {
        assert_eq!(FLOAT_SEMANTICS, EXPECTED_FLOAT_SEMANTICS);
        assert_eq!(TRANSCENDENTALS.len(), EXPECTED_TRANSCENDENTAL_COUNT);
        assert!(TRANSCENDENTALS.contains(&"exp"));
        assert!(TRANSCENDENTALS.contains(&"ln"));
        assert!(TRANSCENDENTALS.contains(&"sin"));
        assert!(TRANSCENDENTALS.contains(&"cos"));
    }

    #[test]
    fn transcendental_lookup_accepts_known_and_rejects_unknown_names() {
        let valid = [
            ("exp_f64", "exp", FloatKind::F64),
            ("ln_f64", "ln", FloatKind::F64),
            ("sin_f64", "sin", FloatKind::F64),
            ("cos_f64", "cos", FloatKind::F64),
            ("exp_f32", "exp", FloatKind::F32),
            ("ln_f32", "ln", FloatKind::F32),
            ("sin_f32", "sin", FloatKind::F32),
            ("cos_f32", "cos", FloatKind::F32),
        ];
        for (name, expected_base, expected_kind) in valid {
            assert_eq!(
                transcendental(name),
                Some((expected_base, expected_kind)),
                "transcendental lookup failed for {name}"
            );
        }

        for unknown in [
            "tan_f64",
            "sin",
            "cos_f16",
            "sin_i64",
            "",
            "float_rem_pio2_f64",
        ] {
            assert_eq!(
                transcendental(unknown),
                None,
                "unexpected transcendental match for {unknown}"
            );
        }
    }

    #[test]
    fn transcendental_closure_includes_rem_pio2_and_trig_kernels() {
        for name in ["sin_f64", "cos_f64", "sin_f32", "cos_f32"] {
            let closure = transcendental_closure(name);
            assert!(!closure.is_empty(), "closure for {name} must not be empty");
            assert_eq!(
                closure[0], name,
                "closure for {name} should begin with itself"
            );
            assert!(
                closure.contains(&"float_rem_pio2_f64"),
                "closure for {name} must include float_rem_pio2_f64: {closure:?}"
            );
            assert!(
                closure.contains(&"float_kernel_sin_f64"),
                "closure for {name} must include float_kernel_sin_f64: {closure:?}"
            );
            assert!(
                closure.contains(&"float_kernel_cos_f64"),
                "closure for {name} must include float_kernel_cos_f64: {closure:?}"
            );
            let unique: std::collections::BTreeSet<&str> = closure.iter().copied().collect();
            assert_eq!(
                unique.len(),
                closure.len(),
                "closure for {name} must not contain duplicates: {closure:?}"
            );
        }
        assert!(transcendental_closure("unknown_fn").is_empty());
    }

    #[test]
    fn transcendental_source_non_empty_for_every_closure_member() {
        let roots = [
            "exp_f64", "ln_f64", "sin_f64", "cos_f64", "exp_f32", "ln_f32", "sin_f32", "cos_f32",
        ];
        for root in roots {
            let closure = transcendental_closure(root);
            assert!(!closure.is_empty(), "empty closure for {root}");
            for member in closure {
                let source = transcendental_source(member)
                    .unwrap_or_else(|| panic!("missing source for closure member {member}"));
                assert!(
                    source.len() >= MIN_SOURCE_LENGTH,
                    "source for {member} is unexpectedly short"
                );
                let expected_header = format!("fn {member}(");
                assert!(
                    source.contains(&expected_header),
                    "source for {member} should declare `{expected_header}`"
                );
            }
        }
        assert_eq!(transcendental_source("nonexistent_fn"), None);
    }

    #[test]
    fn float_kind_metadata_and_intrinsic_classification() {
        assert_eq!(FLOAT_KINDS.len(), EXPECTED_FLOAT_KIND_COUNT);
        assert!(is_float_name("f32"));
        assert!(is_float_name("f64"));
        assert!(!is_float_name("f16"));

        assert_eq!(FloatKind::F32.bits(), F32_BITS);
        assert_eq!(FloatKind::F64.bits(), F64_BITS);
        assert_eq!(FloatKind::F32.precision(), F32_PRECISION);
        assert_eq!(FloatKind::F64.precision(), F64_PRECISION);
        assert_eq!(FloatKind::F32.canonical_nan_bits(), CANONICAL_F32_NAN_BITS);
        assert_eq!(FloatKind::F64.canonical_nan_bits(), CANONICAL_F64_NAN_BITS);
        assert_eq!(FloatKind::F32.bits_kind(), IntegerKind::U32);
        assert_eq!(FloatKind::F64.bits_kind(), IntegerKind::U64);
        assert_eq!(FloatKind::F32.to_bits_intrinsic(), "to_bits_f32");
        assert_eq!(FloatKind::F64.to_bits_intrinsic(), "to_bits_f64");
        assert_eq!(FloatKind::F32.from_bits_intrinsic(), "from_bits_f32");
        assert_eq!(FloatKind::F64.from_bits_intrinsic(), "from_bits_f64");

        assert!(float_widens_to(FloatKind::F32, FloatKind::F32));
        assert!(float_widens_to(FloatKind::F32, FloatKind::F64));
        assert!(float_widens_to(FloatKind::F64, FloatKind::F64));
        assert!(!float_widens_to(FloatKind::F64, FloatKind::F32));

        assert!(FloatKind::F32.holds(IntegerKind::I16));
        assert!(FloatKind::F32.holds(IntegerKind::U16));
        assert!(!FloatKind::F32.holds(IntegerKind::I32));
        assert!(FloatKind::F64.holds(IntegerKind::I32));
        assert!(FloatKind::F64.holds(IntegerKind::U32));
        assert!(!FloatKind::F64.holds(IntegerKind::I64));

        assert_eq!(
            float_conversion("widen_f64"),
            Some((FloatConversion::Widen, FloatKind::F64))
        );
        assert_eq!(
            float_conversion("nearest_f32"),
            Some((FloatConversion::Nearest, FloatKind::F32))
        );
        assert_eq!(
            saturating_conversion("saturating_i32"),
            Some(IntegerKind::I32)
        );
        assert_eq!(bits_intrinsic("to_bits_f64"), Some((true, FloatKind::F64)));
        assert_eq!(
            bits_intrinsic("f32::from_bits"),
            Some((false, FloatKind::F32))
        );
        assert!(is_float_intrinsic("fma"));
        assert!(is_float_intrinsic("widen_f64"));
        assert!(is_float_intrinsic("saturating_u8"));
        assert!(is_float_intrinsic("to_bits_f32"));
        assert!(!is_float_intrinsic("sin_f64"));
    }

    #[test]
    fn math_op_operations_cover_all_nine_intrinsics() {
        assert_eq!(MathOp::ALL.len(), EXPECTED_MATH_OP_COUNT);
        for op in MathOp::ALL {
            assert_eq!(math_intrinsic(op.name()), Some(op));
        }

        assert_eq!(MathOp::Sqrt.arity(), UNARY_ARITY);
        assert_eq!(MathOp::Abs.arity(), UNARY_ARITY);
        assert_eq!(MathOp::Floor.arity(), UNARY_ARITY);
        assert_eq!(MathOp::Ceil.arity(), UNARY_ARITY);
        assert_eq!(MathOp::Round.arity(), UNARY_ARITY);
        assert_eq!(MathOp::Trunc.arity(), UNARY_ARITY);
        assert_eq!(MathOp::Min.arity(), BINARY_ARITY);
        assert_eq!(MathOp::Max.arity(), BINARY_ARITY);
        assert_eq!(MathOp::Fma.arity(), TERNARY_ARITY);

        assert!(!MathOp::Abs.canonicalizes());
        for op in [
            MathOp::Sqrt,
            MathOp::Floor,
            MathOp::Ceil,
            MathOp::Round,
            MathOp::Trunc,
            MathOp::Min,
            MathOp::Max,
            MathOp::Fma,
        ] {
            assert!(
                op.canonicalizes(),
                "expected {op:?}.canonicalizes() to be true"
            );
        }

        assert_eq!(
            MathOp::Sqrt.apply(&[Float::F64(9.0)]),
            Some(Float::F64(3.0))
        );
        assert_eq!(
            MathOp::Abs.apply(&[Float::F32(-4.5)]),
            Some(Float::F32(4.5))
        );
        assert_eq!(
            MathOp::Floor.apply(&[Float::F64(2.9)]),
            Some(Float::F64(2.0))
        );
        assert_eq!(
            MathOp::Ceil.apply(&[Float::F64(2.1)]),
            Some(Float::F64(3.0))
        );
        assert_eq!(
            MathOp::Round.apply(&[Float::F64(-2.5)]),
            Some(Float::F64(-3.0))
        );
        assert_eq!(
            MathOp::Trunc.apply(&[Float::F64(-2.9)]),
            Some(Float::F64(-2.0))
        );
        assert_eq!(
            MathOp::Min.apply(&[Float::F64(5.0), Float::F64(-2.0)]),
            Some(Float::F64(-2.0))
        );
        assert_eq!(
            MathOp::Max.apply(&[Float::F32(5.0), Float::F32(-2.0)]),
            Some(Float::F32(5.0))
        );
        assert_eq!(
            MathOp::Fma.apply(&[Float::F64(2.0), Float::F64(3.0), Float::F64(4.0)]),
            Some(Float::F64(10.0))
        );

        // Single-rounding FMA test where unfused `a * b + c` cancels to 0.0.
        let a64 = 1.0 + f64::EPSILON;
        let c64 = -(1.0 + 2.0 * f64::EPSILON);
        assert_eq!(a64 * a64 + c64, 0.0);
        assert_eq!(
            MathOp::Fma.apply(&[Float::F64(a64), Float::F64(a64), Float::F64(c64)]),
            Some(Float::F64(f64::EPSILON * f64::EPSILON))
        );

        let a32 = 1.0 + f32::EPSILON;
        let c32 = -(1.0 + 2.0 * f32::EPSILON);
        assert_eq!(a32 * a32 + c32, 0.0);
        assert_eq!(
            MathOp::Fma.apply(&[Float::F32(a32), Float::F32(a32), Float::F32(c32)]),
            Some(Float::F32(f32::EPSILON * f32::EPSILON))
        );
    }

    #[test]
    fn ieee754_minimum_maximum_and_normal_conversions() {
        assert_eq!(minimum_f64(1.5, 2.5), 1.5);
        assert_eq!(maximum_f64(1.5, 2.5), 2.5);
        assert_eq!(minimum_f32(-3.0, 2.0), -3.0);
        assert_eq!(maximum_f32(-3.0, 2.0), 2.0);

        assert_eq!(
            float_to_integer_checked(IntegerKind::I32, Float::F64(42.75)),
            Ok(42)
        );
        assert_eq!(
            float_to_integer_saturating(IntegerKind::U16, Float::F32(1024.9)),
            1024
        );
        assert_eq!(integer_to_float(FloatKind::F64, -7), Float::F64(-7.0));
        assert_eq!(
            nearest_float(FloatKind::F64, Float::F32(0.5)),
            Float::F64(0.5)
        );
    }
}

mod tier2_boundary_and_corner_cases {
    use super::*;

    #[test]
    fn signed_zero_ordering_and_sign_preservation() {
        assert!(minimum_f64(-0.0, 0.0).is_sign_negative());
        assert!(minimum_f64(0.0, -0.0).is_sign_negative());
        assert!(maximum_f64(-0.0, 0.0).is_sign_positive());
        assert!(maximum_f64(0.0, -0.0).is_sign_positive());

        assert!(minimum_f32(-0.0, 0.0).is_sign_negative());
        assert!(minimum_f32(0.0, -0.0).is_sign_negative());
        assert!(maximum_f32(-0.0, 0.0).is_sign_positive());
        assert!(maximum_f32(0.0, -0.0).is_sign_positive());

        for op in [MathOp::Floor, MathOp::Ceil, MathOp::Round, MathOp::Trunc] {
            let Some(Float::F64(res)) = op.apply(&[Float::F64(-0.0)]) else {
                panic!("expected F64 result for {op:?}");
            };
            assert!(res == 0.0 && res.is_sign_negative());
        }

        let Some(Float::F64(abs_neg_zero)) = MathOp::Abs.apply(&[Float::F64(-0.0)]) else {
            panic!("expected F64 result for Abs(-0.0)");
        };
        assert!(abs_neg_zero == 0.0 && abs_neg_zero.is_sign_positive());
        let Some(Float::F64(min_neg_zero)) =
            MathOp::Min.apply(&[Float::F64(-0.0), Float::F64(0.0)])
        else {
            panic!("expected F64 result for Min(-0.0, 0.0)");
        };
        assert!(min_neg_zero == 0.0 && min_neg_zero.is_sign_negative());
        let Some(Float::F64(min_neg_zero_rev)) =
            MathOp::Min.apply(&[Float::F64(0.0), Float::F64(-0.0)])
        else {
            panic!("expected F64 result for Min(0.0, -0.0)");
        };
        assert!(min_neg_zero_rev == 0.0 && min_neg_zero_rev.is_sign_negative());
        let Some(Float::F64(max_pos_zero)) =
            MathOp::Max.apply(&[Float::F64(-0.0), Float::F64(0.0)])
        else {
            panic!("expected F64 result for Max(-0.0, 0.0)");
        };
        assert!(max_pos_zero == 0.0 && max_pos_zero.is_sign_positive());
        let Some(Float::F32(max_pos_zero_f32)) =
            MathOp::Max.apply(&[Float::F32(0.0), Float::F32(-0.0)])
        else {
            panic!("expected F32 result for Max(0.0, -0.0)");
        };
        assert!(max_pos_zero_f32 == 0.0 && max_pos_zero_f32.is_sign_positive());
        let Some(Float::F32(min_neg_zero_f32)) =
            MathOp::Min.apply(&[Float::F32(0.0), Float::F32(-0.0)])
        else {
            panic!("expected F32 result for Min(0.0, -0.0)");
        };
        assert!(min_neg_zero_f32 == 0.0 && min_neg_zero_f32.is_sign_negative());
    }

    #[test]
    fn nan_propagation_payload_preservation_and_infinities() {
        assert!(minimum_f64(f64::NAN, 1.0).is_nan());
        assert!(minimum_f64(1.0, f64::NAN).is_nan());
        assert!(maximum_f64(f64::NAN, 1.0).is_nan());
        assert!(maximum_f32(1.0, f32::NAN).is_nan());
        assert!(minimum_f32(f32::NAN, -0.0).is_nan());

        for op in [MathOp::Min, MathOp::Max] {
            let lhs_nan_64 = op
                .apply(&[Float::F64(f64::NAN), Float::F64(1.0)])
                .expect("F64 min/max with lhs NaN");
            assert!(lhs_nan_64.is_nan());
            let rhs_nan_64 = op
                .apply(&[Float::F64(1.0), Float::F64(f64::NAN)])
                .expect("F64 min/max with rhs NaN");
            assert!(rhs_nan_64.is_nan());
            let lhs_nan_32 = op
                .apply(&[Float::F32(f32::NAN), Float::F32(1.0)])
                .expect("F32 min/max with lhs NaN");
            assert!(lhs_nan_32.is_nan());
            let rhs_nan_32 = op
                .apply(&[Float::F32(1.0), Float::F32(f32::NAN)])
                .expect("F32 min/max with rhs NaN");
            assert!(rhs_nan_32.is_nan());
        }

        let neg_nan_f64 = Float::from_bits(FloatKind::F64, CUSTOM_F64_NEG_NAN_BITS);
        assert!(neg_nan_f64.is_nan());
        assert_eq!(neg_nan_f64.canonical().to_bits(), CANONICAL_F64_NAN_BITS);

        let Some(abs_nan_f64) = MathOp::Abs.apply(&[neg_nan_f64]) else {
            panic!("expected Abs(NaN) result for F64");
        };
        assert!(abs_nan_f64.is_nan());
        assert_eq!(
            abs_nan_f64.to_bits(),
            CUSTOM_F64_NEG_NAN_BITS & !F64_SIGN_BIT_MASK
        );

        let neg_nan_f32 = Float::from_bits(FloatKind::F32, u64::from(CUSTOM_F32_NEG_NAN_BITS));
        assert!(neg_nan_f32.is_nan());
        assert_eq!(neg_nan_f32.canonical().to_bits(), CANONICAL_F32_NAN_BITS);

        let Some(abs_nan_f32) = MathOp::Abs.apply(&[neg_nan_f32]) else {
            panic!("expected Abs(NaN) result for F32");
        };
        assert!(abs_nan_f32.is_nan());
        assert_eq!(
            abs_nan_f32.to_bits(),
            u64::from(CUSTOM_F32_NEG_NAN_BITS & !F32_SIGN_BIT_MASK)
        );

        // `Float::canonical()` preserves non-NaN bit patterns (-0.0, subnormals, ±inf).
        for non_nan in [
            Float::F64(-0.0),
            Float::from_bits(FloatKind::F64, 1),
            Float::F64(f64::INFINITY),
            Float::F64(f64::NEG_INFINITY),
            Float::F32(-0.0),
            Float::from_bits(FloatKind::F32, 1),
            Float::F32(f32::INFINITY),
            Float::F32(f32::NEG_INFINITY),
        ] {
            assert_eq!(
                non_nan.canonical().to_bits(),
                non_nan.to_bits(),
                "canonical() must preserve non-NaN bit pattern for {non_nan:?}"
            );
        }

        assert_eq!(
            MathOp::Sqrt.apply(&[Float::F64(f64::INFINITY)]),
            Some(Float::F64(f64::INFINITY))
        );
        let Some(sqrt_neg_inf) = MathOp::Sqrt.apply(&[Float::F64(f64::NEG_INFINITY)]) else {
            panic!("expected Sqrt(-inf) result");
        };
        assert!(sqrt_neg_inf.is_nan());
        assert_eq!(
            nearest_float(FloatKind::F32, Float::F64(LARGE_FINITE_F64)),
            Float::F32(f32::INFINITY)
        );
        assert_eq!(
            nearest_float(FloatKind::F32, Float::F64(-LARGE_FINITE_F64)),
            Float::F32(f32::NEG_INFINITY)
        );
        assert_eq!(
            nearest_float(FloatKind::F32, Float::F64(F64_TO_F32_TIE_DOWN)),
            Float::F32(F32_TIE_DOWN_ROUNDED)
        );
        assert_eq!(
            nearest_float(FloatKind::F32, Float::F64(F64_TO_F32_TIE_UP)),
            Float::F32(F32_TIE_UP_ROUNDED)
        );
        let half_min_pos = f64::from(f32::MIN_POSITIVE) * 0.5;
        let Float::F32(subnorm_narrow) = nearest_float(FloatKind::F32, Float::F64(half_min_pos))
        else {
            panic!("expected F32 subnormal result");
        };
        assert!(subnorm_narrow.is_subnormal());
        let Float::F32(neg_underflow) =
            nearest_float(FloatKind::F32, Float::F64(NEG_UNDERFLOW_TO_F32_ZERO))
        else {
            panic!("expected F32 -0.0 underflow result");
        };
        assert!(neg_underflow == 0.0 && neg_underflow.is_sign_negative());
        assert!(nearest_float(FloatKind::F32, Float::F64(f64::NAN)).is_nan());
        assert!(nearest_float(FloatKind::F64, Float::F32(f32::NAN)).is_nan());
    }

    #[test]
    fn subnormal_and_extreme_float_round_trips() {
        let f64_subnormal = Float::from_bits(FloatKind::F64, 1);
        assert_eq!(f64_subnormal.to_bits(), 1);
        assert_eq!(
            MathOp::Abs.apply(&[Float::F64(-f64::from_bits(1))]),
            Some(f64_subnormal)
        );
        assert_eq!(MathOp::Floor.apply(&[f64_subnormal]), Some(Float::F64(0.0)));
        assert_eq!(MathOp::Ceil.apply(&[f64_subnormal]), Some(Float::F64(1.0)));

        let f32_subnormal = Float::from_bits(FloatKind::F32, 1);
        assert_eq!(f32_subnormal.to_bits(), 1);
        assert_eq!(
            nearest_float(FloatKind::F64, f32_subnormal),
            Float::F64(f64::from(f32::from_bits(1)))
        );
        assert_eq!(
            MathOp::Trunc.apply(&[Float::F64(f64::MAX)]),
            Some(Float::F64(f64::MAX))
        );
        assert_eq!(
            MathOp::Trunc.apply(&[Float::F32(f32::MAX)]),
            Some(Float::F32(f32::MAX))
        );
    }

    #[test]
    fn float_to_integer_boundaries_overflow_and_ties_to_even() {
        assert_eq!(
            truncation_bounds(IntegerKind::I8),
            (-I8_OVERFLOW_BOUND, I8_OVERFLOW_BOUND)
        );
        assert_eq!(
            float_to_integer_checked(IntegerKind::I8, Float::F64(127.999)),
            Ok(i128::from(i8::MAX))
        );
        assert_eq!(
            float_to_integer_checked(IntegerKind::I8, Float::F64(-128.999)),
            Ok(i128::from(i8::MIN))
        );
        assert_eq!(
            float_to_integer_checked(IntegerKind::I8, Float::F64(I8_OVERFLOW_BOUND)),
            Err(ArithFailure::Overflow)
        );
        assert_eq!(
            float_to_integer_checked(IntegerKind::U8, Float::F64(-0.999)),
            Ok(0)
        );
        assert_eq!(
            float_to_integer_checked(IntegerKind::U8, Float::F64(-1.0)),
            Err(ArithFailure::Overflow)
        );
        assert_eq!(
            float_to_integer_checked(IntegerKind::I64, Float::F64(I64_MIN_AS_F64)),
            Ok(i128::from(i64::MIN))
        );
        assert_eq!(
            float_to_integer_checked(IntegerKind::I64, Float::F64(I64_MAX_PLUS_ONE_AS_F64)),
            Err(ArithFailure::Overflow)
        );
        assert_eq!(
            float_to_integer_checked(IntegerKind::U64, Float::F64(f64::NAN)),
            Err(ArithFailure::Overflow)
        );
        assert_eq!(
            float_to_integer_checked(IntegerKind::U64, Float::F64(f64::INFINITY)),
            Err(ArithFailure::Overflow)
        );
        assert_eq!(
            float_to_integer_checked(IntegerKind::I64, Float::F64(f64::NEG_INFINITY)),
            Err(ArithFailure::Overflow)
        );

        // `Float::F32` checked and saturating conversion boundaries.
        assert_eq!(
            float_to_integer_checked(IntegerKind::I8, Float::F32(127.5)),
            Ok(i128::from(i8::MAX))
        );
        assert_eq!(
            float_to_integer_checked(IntegerKind::I8, Float::F32(I8_OVERFLOW_BOUND_F32)),
            Err(ArithFailure::Overflow)
        );
        assert_eq!(
            float_to_integer_checked(IntegerKind::I32, Float::F32(f32::NAN)),
            Err(ArithFailure::Overflow)
        );
        assert_eq!(
            float_to_integer_checked(IntegerKind::I32, Float::F32(f32::INFINITY)),
            Err(ArithFailure::Overflow)
        );
        assert_eq!(
            float_to_integer_checked(IntegerKind::I32, Float::F32(f32::NEG_INFINITY)),
            Err(ArithFailure::Overflow)
        );

        assert_eq!(
            float_to_integer_saturating(IntegerKind::I64, Float::F64(f64::NAN)),
            0
        );
        assert_eq!(
            float_to_integer_saturating(IntegerKind::I64, Float::F64(f64::INFINITY)),
            i128::from(i64::MAX)
        );
        assert_eq!(
            float_to_integer_saturating(IntegerKind::I64, Float::F64(f64::NEG_INFINITY)),
            i128::from(i64::MIN)
        );
        assert_eq!(
            float_to_integer_saturating(IntegerKind::I32, Float::F32(f32::NAN)),
            0
        );
        assert_eq!(
            float_to_integer_saturating(IntegerKind::I32, Float::F32(f32::INFINITY)),
            i128::from(i32::MAX)
        );
        assert_eq!(
            float_to_integer_saturating(IntegerKind::I32, Float::F32(f32::NEG_INFINITY)),
            i128::from(i32::MIN)
        );
        assert_eq!(
            float_to_integer_saturating(IntegerKind::U32, Float::F32(-1.0)),
            0
        );
        assert_eq!(
            float_to_integer_saturating(IntegerKind::U64, Float::F64(LARGE_FINITE_F64)),
            i128::from(u64::MAX)
        );
        assert_eq!(
            float_to_integer_saturating(IntegerKind::U64, Float::F64(-1.0)),
            0
        );

        assert_eq!(
            integer_to_float(FloatKind::F32, F32_TIE_DOWN_INT),
            Float::F32(F32_TIE_DOWN_ROUNDED)
        );
        assert_eq!(
            integer_to_float(FloatKind::F32, F32_TIE_UP_INT),
            Float::F32(F32_TIE_UP_ROUNDED)
        );
        assert_eq!(
            integer_to_float(FloatKind::F64, F64_TIE_DOWN_INT),
            Float::F64(F64_TIE_DOWN_ROUNDED)
        );
        assert_eq!(
            integer_to_float(FloatKind::F64, F64_TIE_UP_INT),
            Float::F64(F64_TIE_UP_ROUNDED)
        );
        assert_eq!(
            integer_to_float(FloatKind::F64, i128::from(u64::MAX)),
            Float::F64(U64_MAX_PLUS_ONE_AS_F64)
        );
    }

    #[test]
    fn math_op_mismatched_arity_or_kinds_returns_none() {
        assert_eq!(MathOp::Sqrt.apply(&[]), None);
        assert_eq!(
            MathOp::Sqrt.apply(&[Float::F64(1.0), Float::F64(2.0)]),
            None
        );
        assert_eq!(MathOp::Min.apply(&[Float::F32(1.0), Float::F64(2.0)]), None);
        assert_eq!(MathOp::Fma.apply(&[Float::F64(1.0), Float::F64(2.0)]), None);
        assert_eq!(
            MathOp::Fma.apply(&[Float::F32(1.0), Float::F64(2.0), Float::F32(3.0)]),
            None
        );
    }
}
