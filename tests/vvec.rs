//! Chapter 14 source kernels. Compare both execution paths with a scalar
//! oracle, including masks that are not simply the tail of a slice.
use vesper::{
    check, native, parser,
    runtime::Runtime,
    vector::{Profile, host_enabled},
};

fn checked(source: &str) -> check::Checked {
    let p = parser::parse(source);
    assert!(p.diagnostics.is_empty(), "{:?}", p.diagnostics);
    check::check(&p.module)
}

fn differential(source: &str, want: u64) {
    let c = checked(source);
    assert!(c.diagnostics.is_empty(), "{:?}", c.diagnostics);
    for optimize in [false, true] {
        let mut runtime = Runtime::new(&c.world);
        runtime.optimize = optimize;
        let got = runtime.run("main", vec![]).unwrap();
        assert_eq!(got.to_string(), want.to_string());
        let jit = native::jit_with_options(&c.world, "main", optimize).unwrap();
        assert_eq!(jit.to_string(), want.to_string());
    }
    for target in ["x86_64-unknown-linux-gnu", "aarch64-unknown-linux-gnu"] {
        native::object_for_target(&c.world, "main", Some(target)).unwrap();
    }
}

const SCAN: &str = r#"
fn step[Q: IsaProfile](m: VMask[Q, u8]) -> u64 eff [Isa[Q]] {
    Q::lanes[u8](m)
}
fn scan[P: IsaProfile](in s: Slice[u8], n: u64) -> u64 eff [Isa[P]] {
    let needle = VVec::splat[P, u8](0);
    let mut acc: VVec[P, u8] = VVec::splat[P, u8](0);
    let mut at: u64 = 0;
    let mut hits: u64 = 0;
    loop {
        if at >= n { break; }
        let m: VMask[P, u8] = P::active_mask[u8](at, n);
        let v = VVec::load_masked(in s, at, m, 0);
        let eq = v.simd_eq(needle).and(m);
        hits = wrapping_add(hits, eq.count_ones());
        acc = acc.bit_xor(v);
        at = wrapping_add(at, step[P](m));
    }
    wrapping_add(wrapping_mul(hits, 256), widen_u64(acc.reduce_xor()))
}
"#;

#[test]
fn strip_mined_kernel_handles_partial_and_empty_strips() {
    let lengths = [0, 1, 15, 16, 17, 31, 32, 33, 63, 64, 65, 4099];
    let mut source = String::from(SCAN);
    source.push_str(
        r#"
fn main() -> u64 { if Isa::supported[Baseline128]() { run() } else { 0 } }
fn run() -> u64 eff [Isa[Baseline128]] {
    let mut s = ChunkSeq::new[u8]();
    for i in 0..4099 { s.push(wrapping_u8(i)); }
    let mut sum: u64 = 0;
"#,
    );
    let mut want = 0;
    for n in lengths {
        let count = (0..n).filter(|&i| i as u8 == 0).count();
        let xor = (0..n).fold(0u8, |a, i| a ^ i as u8);
        want += count as u64 * 256 + u64::from(xor);
        source.push_str(&format!(
            "sum = wrapping_add(sum, scan[Baseline128](in s[0..{n}], {n}));\n"
        ));
    }
    source.push_str("sum }");
    for profile in [Profile::Baseline128, Profile::Avx2, Profile::Avx512] {
        let program = source.replace("Baseline128", profile.name());
        differential(&program, if host_enabled(profile) { want } else { 0 });
        // Exercise the scalar semantics at every width even on a host
        // whose dispatch guard rules out the wide profiles.
        let c = checked(&program);
        let value = Runtime::new(&c.world).run("run", vec![]).unwrap();
        assert_eq!(value.to_string(), want.to_string(), "{profile:?}");
    }
}

#[test]
fn same_kernel_specializes_per_profile_and_checks_isa() {
    let src = r#"
fn width[P: IsaProfile]() -> u64 eff [Isa[P]] {
    P::lanes[u32](P::active_mask[u32](0, 100))
}
fn main() -> u64 { if Isa::supported[Avx512]() { run() } else { 0 } }
fn run() -> u64 eff [Isa[Avx512]] {
    wrapping_add(width[Baseline128](), wrapping_add(width[Avx2](), width[Avx512]()))
}
"#;
    let wide = host_enabled(Profile::Avx512);
    differential(src, if wide { 4 + 8 + 16 } else { 0 });
    let c = checked(&src.replace("Isa[Avx512]", "Isa[Baseline128]"));
    assert!(
        c.diagnostics.iter().any(|d| d.code == "E1403"),
        "{:?}",
        c.diagnostics
    );
}

#[test]
fn specialization_substitutes_the_profile_in_nested_trait_arguments() {
    let source = r#"
struct X { v: u64 }
trait Read[U] { fn read(in self) -> u64; }
impl Read[VVec[Baseline128, u8]] for X { fn read(in self) -> u64 { self.v } }
fn kernel[P: IsaProfile, T: Read[VVec[P, u8]]](in x: T) -> u64 eff [Isa[P]] { x.read() }
fn main() -> u64 { if Isa::supported[Baseline128]() { kernel[Baseline128, X](X { v: 42 }) } else { 0 } }
"#;
    differential(source, 42);
    let wrong = source.replace("Read[VVec[Baseline128", "Read[VVec[Avx2");
    assert!(!checked(&wrong).diagnostics.is_empty());
}

#[test]
fn sparse_mask_suppresses_writes_and_preserves_passthrough() {
    differential(
        r#"
fn main() -> u64 { if Isa::supported[Baseline128]() { run() } else { 0 } }
fn run() -> u64 eff [Isa[Baseline128]] {
    let mut s = ChunkSeq::new[u32]();
    s.push(1);
    s.push(2);
    s.push(1);
    s.push(3);
    let all = VMask::active[Baseline128, u32](0, 4);
    let a = VVec::load_masked(in s, 0, all, 0);
    let odd = VVec::eq(a, VVec::splat[Baseline128, u32](1));
    let v = VVec::load_masked(in s, 1, odd, 9);
    VVec::store_masked(inout s, 0, odd, v);
    let b = VVec::load_masked(in s, 0, all, 0);
    let past = VVec::load_masked(in s, 18446744073709551615, all, 7);
    VVec::store_masked(inout s, 18446744073709551615, all, a);
    wrapping_add(widen_u64(VVec::reduce_add(v)),
        wrapping_add(widen_u64(VVec::reduce_add(b)), widen_u64(VVec::reduce_add(past))))
}
"#,
        (2 + 9 + 3 + 9) + (2 + 2 + 3 + 3) + 4 * 7,
    );
}

#[test]
fn dispatch_selects_a_checked_host_instance() {
    let source = r#"
fn width[P: IsaProfile]() -> u64 eff [Isa[P]] {
    P::lanes[u8](P::active_mask[u8](0, 100))
}
"#;
    let p = parser::parse(source);
    let (profile, value) = vesper::vector::dispatch_simd(&p.module, "width").unwrap();
    assert!(host_enabled(profile));
    let expected = if profile.is_scalable() {
        vesper_simd::vvec::runtime::lanes().min(100)
    } else {
        (profile.fixed_bits() / u8::BITS) as usize
    };
    assert_eq!(value.to_string(), expected.to_string());
    assert!(vesper::vector::dispatch_simd(&p.module, "missing").is_err());
    let unhandled = parser::parse(&source.replace("Isa[P]", "Isa[P], Fail[RuntimeError]"));
    assert!(vesper::vector::dispatch_simd(&unhandled.module, "width").is_err());
}

#[test]
fn dispatch_borrows_typed_buffers_and_returns_a_tuple() {
    use vesper::vector::{SimdArg, SimdKernel};
    let source = r#"
fn replace[P: IsaProfile](in src: Slice[u8], inout dst: Slice[u8], needle: u8, n: u64) -> (u64, u8) eff [Isa[P]] {
    let mut pos: u64 = 0;
    let mut count: u64 = 0;
    let mut xor = VVec::splat[P, u8](0);
    loop {
        if pos >= n { break; }
        let m = P::active_mask[u8](pos, n);
        let v = VVec::load_masked(in src, pos, m, 0);
        let hits = v.simd_eq(VVec::splat[P, u8](needle)).and(m);
        count = wrapping_add(count, hits.count_ones());
        VVec::store_masked(inout dst, pos, hits, VVec::splat[P, u8](9));
        xor = xor.bit_xor(v);
        pos = wrapping_add(pos, P::lanes[u8](m));
    }
    (count, xor.reduce_xor())
}
"#;
    let parsed = parser::parse(source);
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    for optimize in [false, true] {
        let kernel = SimdKernel::compile(&parsed.module, "replace", optimize).unwrap();
        assert!(host_enabled(kernel.profile()));
        for n in [0, 1, 15, 16, 17, 63, 64, 65, 4099] {
            let src: Vec<u8> = (0..n).map(|i| (i % 7) as u8).collect();
            let mut dst = vec![0u8; n];
            let value = kernel
                .call(&mut [
                    SimdArg::from(src.as_slice()),
                    dst.as_mut_slice().into(),
                    0u8.into(),
                    (n as u64).into(),
                ])
                .unwrap();
            let count = src.iter().filter(|&&x| x == 0).count();
            let xor = src.iter().fold(0, |a, b| a ^ b);
            assert_eq!(value.to_string(), format!("({count}, {xor})"));
            assert!(
                src.iter()
                    .zip(&dst)
                    .all(|(&x, &y)| y == if x == 0 { 9 } else { 0 })
            );
        }
        let input = [0u8, 1];
        let mut output = [7u8; 2];
        assert!(kernel.call(&mut []).is_err());
        assert!(
            kernel
                .call(&mut [
                    input.as_slice().into(),
                    input.as_slice().into(),
                    0u8.into(),
                    2u64.into()
                ])
                .is_err()
        );
        assert!(
            kernel
                .call(&mut [
                    input.as_slice().into(),
                    output.as_mut_slice().into(),
                    0u8.into(),
                    2u32.into()
                ])
                .is_err()
        );
        assert_eq!(output, [7; 2]);
    }
}

#[test]
fn dispatch_counts_the_tuple_return_slot_against_the_word_limit() {
    use vesper::vector::SimdKernel;

    let source = r#"
fn scalar[P: IsaProfile](a: u64, b: u64, c: u64, d: u64, e: u64, f: u64, g: u64, h: u64) -> u64 eff [Isa[P]] {
    wrapping_add(a, h)
}
fn pair[P: IsaProfile](a: u64, b: u64, c: u64, d: u64, e: u64, f: u64, g: u64) -> (u64, u64) eff [Isa[P]] {
    (a, g)
}
fn overflow[P: IsaProfile](a: u64, b: u64, c: u64, d: u64, e: u64, f: u64, g: u64, h: u64) -> (u64, u64) eff [Isa[P]] {
    (a, h)
}
"#;
    let parsed = parser::parse(source);
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    for optimize in [false, true] {
        let mut args = [1u64, 2, 3, 4, 5, 6, 7, 8].map(Into::into);
        let scalar = SimdKernel::compile(&parsed.module, "scalar", optimize).unwrap();
        assert_eq!(scalar.call(&mut args).unwrap().to_string(), "9");
        let pair = SimdKernel::compile(&parsed.module, "pair", optimize).unwrap();
        let inputs = native::MAX_WORD_FUNCTION_ARGS - 1;
        assert_eq!(
            pair.call(&mut args[..inputs]).unwrap().to_string(),
            "(1, 7)"
        );
        let err = SimdKernel::compile(&parsed.module, "overflow", optimize)
            .err()
            .expect("the return pointer needs its own word");
        assert!(err.contains("at most"), "{err}");
    }
}

#[test]
fn dispatch_with_mutable_output_and_unit_result() {
    let parsed = parser::parse(
        r#"
fn fill[P: IsaProfile](inout bytes: Slice[u8], n: u64) eff [Isa[P]] {
    let mask = P::active_mask[u8](0, n);
    VVec::store_masked(inout bytes, 0, mask, VVec::splat[P, u8](47));
}
"#,
    );
    assert!(parsed.diagnostics.is_empty());
    let mut data = [0u8; 4];
    let (profile, value) = vesper::vector::dispatch_simd_with_args(
        &parsed.module,
        "fill",
        &mut [data.as_mut_slice().into(), 3u64.into()],
    )
    .unwrap();
    assert!(host_enabled(profile));
    assert_eq!(data, [47, 47, 47, 0]);
    assert!(matches!(value, vesper::runtime::Value::Tuple(items) if items.is_empty()));
}

#[test]
fn profile_fma_and_conversions_preserve_lane_bits() {
    differential(
        r#"
fn fused[P: IsaProfile]() -> u64 eff [Isa[P]] {
    let a = VVec::splat[P, f32](from_bits_f32(1065355264));
    let c = VVec::splat[P, f32](from_bits_f32(3212840960));
    let bits: VVec[P, u32] = VVec::to_bits(VVec::mul_add(a, a, c));
    widen_u64(to_bits_f32(VVec::extract(VVec::from_bits(bits), 1)))
}
fn main() -> u64 { if Isa::supported[Baseline128]() { fused[Baseline128]() } else { 0 } }
"#,
        u64::from(2f32.powi(-24).to_bits()),
    );
}

#[test]
fn scalable_objects_preserve_the_runtime_width_and_target() {
    const KERNEL: &str = include_str!("../crates/vesper-simd/tests/source.ves");
    let c = checked(KERNEL);
    assert!(c.diagnostics.is_empty(), "{:?}", c.diagnostics);
    for (entry, target) in [
        ("mark_sve", "aarch64-unknown-linux-gnu"),
        ("mark_rvv", "riscv64gc-unknown-linux-gnu"),
    ] {
        for optimize in [false, true] {
            let (bytes, _) =
                native::object_with_options(&c.world, entry, Some(target), optimize).unwrap();
            let runtime = vesper_simd::vvec::runtime::SYMBOL.as_bytes();
            assert!(bytes.windows(runtime.len()).any(|name| name == runtime));
        }
        let error = native::object_for_target(&c.world, entry, Some("x86_64-unknown-linux-gnu"))
            .unwrap_err();
        assert!(error.contains("unavailable"), "{error}");
    }
}

#[test]
fn invalid_shapes_profiles_and_predicates_are_rejected() {
    for source in [
        "fn f(x: VVec[Sve2, bool]) {}",
        "fn f(x: VMask[Rvv1, bool]) {}",
        "fn f(a: VVec[Rvv1, u8]) -> u8 eff [Isa[Sve2]] { VVec::reduce_xor(a) }",
        "fn f(a: VMask[Sve2, u8]) -> u64 eff [Isa[Sve2]] { VMask::bitmask(a) }",
        "fn f(x: VVec[Baseline128, bool]) {}",
        "fn f() { VVec::splat[Avx2, u32](0); }",
        "fn f(x: VVec[Baseline128, u8]) { x.unknown(); }",
        "fn f[P: IsaProfile]() eff [Isa[P]] {} fn g() { f(); }",
        "fn f[P: IsaProfile]() eff [Isa[P]] {} fn g() { f[Rvv1](); }",
        "fn f() eff [Isa[Avx2]] { VVec::add(VVec::splat[Avx2, u32](1), VVec::splat[Baseline128, u32](2)); }",
        "fn f(in s: Slice[u8]) eff [Isa[Baseline128]] { VVec::load_masked(in s, 0, VMask::active[Baseline128, u32](0, 4), 1); }",
        "fn f(in s: Slice[u8]) eff [Isa[Baseline128]] { VVec::load_masked(in s, 0, Mask::active[u8, 16](0, 4), 1); }",
        "fn f[P: IsaProfile]() eff [Isa[P]] {} fn g() { f[MadeUp](); }",
    ] {
        assert!(!checked(source).diagnostics.is_empty(), "{source}");
    }
}
