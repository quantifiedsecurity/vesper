use super::*;
use object::{Object, ObjectSection, ObjectSymbol};

fn reference(data: &[u8], delim: u8) -> ScanResult {
    ScanResult {
        matches: data.iter().filter(|byte| **byte == delim).count() as u64,
        xor: data.iter().fold(0, |a, b| a ^ b),
    }
}

fn scanner() -> Option<JitScanner> {
    let _guard = crate::port_test_lock();
    match JitScanner::compile_profile(IsaProfileKind::Baseline128) {
        Ok(scanner) => Some(scanner),
        Err(Error::MissingBaselineFeatures | Error::UnsupportedHost) => {
            eprintln!("Baseline128 unavailable on this host; native execution skipped");
            None
        }
        Err(e) => panic!("JIT code generation: {e}"),
    }
}

#[test]
fn simulated_discovery_cannot_mint_capabilities() {
    for missing in 0..4 {
        let mut bits = [true; 4];
        bits[missing] = false;
        assert_eq!(
            check_features(Features::X86 {
                sse3: bits[0],
                ssse3: bits[1],
                sse41: bits[2],
                sse42: bits[3],
            }),
            Err(Error::MissingBaselineFeatures)
        );
    }
    assert_eq!(
        check_features(Features::Aarch64 { neon: false }),
        Err(Error::MissingBaselineFeatures)
    );
    assert_eq!(check_features(Features::Aarch64 { neon: true }), Ok(()));
    assert_eq!(check_features(Features::Other), Err(Error::UnsupportedHost));
    assert_eq!(
        Baseline128Capability::detect().is_ok(),
        profile_support(IsaProfileKind::Baseline128).is_ok()
    );
}

#[test]
fn unsupported_profiles_reject_before_executable_creation() {
    for profile in [
        IsaProfileKind::Avx2,
        IsaProfileKind::Avx512,
        IsaProfileKind::Sve2,
        IsaProfileKind::Rvv1,
    ] {
        assert_eq!(
            profile_support(profile),
            Err(Error::UnsupportedProfile(profile))
        );
        assert!(
            matches!(JitScanner::compile_profile(profile), Err(Error::UnsupportedProfile(p)) if p == profile)
        );
        for target in [ElfTarget::X86_64, ElfTarget::Aarch64] {
            assert!(
                matches!(ObjectArtifact::emit(target, profile), Err(Error::UnsupportedProfile(p)) if p == profile)
            );
        }
    }
}

#[test]
fn native_all_byte_values_and_delimiters() {
    let Some(scanner) = scanner() else { return };
    let data: Vec<u8> = (0..=255).cycle().take(768).collect();
    for delim in 0..=255 {
        assert_eq!(scanner.scan(&data, delim), reference(&data, delim));
    }
    for len in [0, 1, 15, 16, 17, 255, 256, 257] {
        for byte in [0, 255, 37] {
            let data = vec![byte; len];
            assert_eq!(scanner.scan(&data, byte), reference(&data, byte));
            assert_eq!(
                scanner.scan(&data, byte ^ 0xff),
                reference(&data, byte ^ 0xff)
            );
        }
    }
}

#[test]
fn native_seeded_all_tails_unaligned_and_large() {
    let Some(scanner) = scanner() else { return };
    let mut seed = 0x9e37_79b9_7f4a_7c15u64;
    let data: Vec<u8> = (0..1_048_609)
        .map(|_| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed as u8
        })
        .collect();
    for offset in 0..32 {
        for len in 0..=193 {
            let slice = &data[offset..offset + len];
            for delim in [0, 1, 127, 255] {
                assert_eq!(
                    scanner.scan(slice, delim),
                    reference(slice, delim),
                    "offset={offset}, len={len}, delim={delim}"
                );
            }
        }
    }
    for len in [4095, 4096, 4097, 65_537, 1_048_577] {
        let slice = &data[7..7 + len];
        for delim in [0, 255, 42] {
            assert_eq!(scanner.scan(slice, delim), reference(slice, delim));
        }
    }
}

#[test]
fn cloned_handles_keep_code_live_after_original_drop() {
    let Some(original) = scanner() else { return };
    let clone = original.clone();
    let second = clone.clone();
    drop(original);
    let input = b"the handle owns executable code\0\xff";
    assert_eq!(clone.scan(input, b'e'), reference(input, b'e'));
    drop(clone);
    assert_eq!(second.scan(input, 255), reference(input, 255));
    assert_eq!(second.metadata().profile, IsaProfileKind::Baseline128);
    assert_eq!(second.metadata().codegen_version, CODEGEN_VERSION);
}

#[test]
fn real_cross_target_elfs_and_exact_profile_metadata() {
    let _guard = crate::port_test_lock();
    for (target, expected_arch) in [
        (ElfTarget::X86_64, object::Architecture::X86_64),
        (ElfTarget::Aarch64, object::Architecture::Aarch64),
    ] {
        let artifact = ObjectArtifact::emit(target, IsaProfileKind::Baseline128).unwrap();
        let object = object::File::parse(artifact.bytes()).unwrap();
        assert_eq!(object.format(), object::BinaryFormat::Elf);
        assert_eq!(object.kind(), object::ObjectKind::Relocatable);
        assert_eq!(object.architecture(), expected_arch);
        let symbol = object
            .symbols()
            .find(|s| s.name().ok() == Some("vesper_simd_scan_baseline128_v1"))
            .unwrap();
        assert!(!symbol.is_undefined());
        assert!(symbol.is_global());
        assert!(symbol.size() > 64);
        let section = object
            .section_by_index(symbol.section_index().unwrap())
            .unwrap();
        assert!(section.data().unwrap().len() >= symbol.size() as usize);
        assert!(
            object
                .symbols()
                .all(|s| !s.is_undefined() || s.name().unwrap_or_default().is_empty())
        );
        let meta = artifact.metadata();
        assert_eq!(meta.profile, IsaProfileKind::Baseline128);
        assert_eq!(meta.target, target.triple());
        assert_eq!(meta.vector_bits, 128);
        assert_eq!(meta.tail_strategy, "scalar-checked-remainder");
        assert_eq!(meta.codegen_version, CODEGEN_VERSION);
        if target == ElfTarget::X86_64 {
            assert_eq!(
                meta.enabled_isa_flags,
                ["has_sse3", "has_sse41", "has_sse42", "has_ssse3"]
            );
        } else {
            // AArch64 SIMD/FP is the baseline; no SVE extension enabled.
            assert!(
                meta.enabled_isa_flags
                    .iter()
                    .all(|flag| !flag.contains("sve"))
            );
        }
    }
}

#[cfg(unix)]
#[test]
fn guard_pages_prove_no_front_or_tail_load_crosses_slice() {
    let Some(scanner) = scanner() else { return };
    // Two inaccessible neighbors catch accidental loads before/after the
    // readable page. A fault fails the test process, rather than being caught.
    struct Mapping {
        base: *mut libc::c_void,
        len: usize,
    }
    impl Drop for Mapping {
        fn drop(&mut self) {
            // SAFETY: mapping was obtained by mmap and is owned here.
            assert_eq!(unsafe { libc::munmap(self.base, self.len) }, 0);
        }
    }
    // SAFETY: sysconf takes a constant selector and has no pointer arguments.
    let page = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
    assert!(page >= 4096);
    let page = page as usize;
    // SAFETY: creates a fresh anonymous mapping, with no accessible bytes yet.
    let base = unsafe {
        libc::mmap(
            std::ptr::null_mut(),
            page * 3,
            libc::PROT_NONE,
            libc::MAP_PRIVATE | libc::MAP_ANON,
            -1,
            0,
        )
    };
    assert_ne!(base, libc::MAP_FAILED);
    let _mapping = Mapping {
        base,
        len: page * 3,
    };
    // SAFETY: the middle page is inside the live mmap allocation.
    let middle = unsafe { base.cast::<u8>().add(page) };
    // SAFETY: whole middle page lies inside the owned mapping.
    assert_eq!(
        unsafe { libc::mprotect(middle.cast(), page, libc::PROT_READ | libc::PROT_WRITE) },
        0
    );
    // SAFETY: middle page is writable and live; no other references exist.
    let bytes = unsafe { std::slice::from_raw_parts_mut(middle, page) };
    for (i, byte) in bytes.iter_mut().enumerate() {
        *byte = i as u8;
    }
    for len in 0..=95 {
        for data in [&bytes[..len], &bytes[page - len..]] {
            for delim in [0, 255, 17] {
                assert_eq!(
                    scanner.scan(data, delim),
                    reference(data, delim),
                    "guard-page len={len}"
                );
            }
        }
    }
}

/// `src/code/bytes.rs` for these named byte strings: sixteen bytes a line.
#[cfg(feature = "vesper-port")]
fn render_bytes(items: &[(&str, Vec<u8>)]) -> String {
    const LINE_BYTES: usize = 16;
    let mut out = String::from(
        "// @generated by `VESPER_SIMD_BLESS=1 cargo test -p vesper-simd`: the Baseline128\n\
         // scanner from the Vesper native backend (vesper/src/scanner.ves). Do not edit.\n\n",
    );
    for (name, bytes) in items {
        out.push_str(&format!("pub const {name}: &[u8] = &[\n"));
        for line in bytes.chunks(LINE_BYTES) {
            let row: Vec<String> = line.iter().map(|b| format!("0x{b:02x},")).collect();
            out.push_str(&format!("    {}\n", row.join(" ")));
        }
        out.push_str("];\n\n");
    }
    out.truncate(out.trim_end().len());
    out.push('\n');
    out
}

/// The embedded code and objects (`src/code/bytes.rs`) are exactly what the
/// Vesper native backend encodes for the scanner. `VESPER_SIMD_BLESS=1`
/// rewrites the file instead of failing.
#[cfg(feature = "vesper-port")]
#[test]
fn embedded_code_is_the_vesper_backends() {
    use crate::code;
    let _guard = crate::port_test_lock();
    let fresh = [
        ("X86_64_CODE", port::scanner_code(code::TARGET_X86_64)),
        ("AARCH64_CODE", port::scanner_code(code::TARGET_AARCH64)),
        (
            "X86_64_WINDOWS_CODE",
            port::scanner_code(code::TARGET_X86_64_WINDOWS),
        ),
        ("X86_64_OBJECT", port::scanner_object(0)),
        ("AARCH64_OBJECT", port::scanner_object(1)),
    ];
    for (name, bytes) in &fresh {
        assert!(!bytes.is_empty(), "the Vesper backend declined {name}");
    }
    if std::env::var_os("VESPER_SIMD_BLESS").is_some() {
        // Tests run in the package directory under Cargo and Bazel.
        let path = std::path::Path::new("src/code/bytes.rs");
        std::fs::write(path, render_bytes(&fresh)).unwrap();
        return;
    }
    let embedded = [
        code::X86_64_CODE,
        code::AARCH64_CODE,
        code::X86_64_WINDOWS_CODE,
        code::X86_64_OBJECT,
        code::AARCH64_OBJECT,
    ];
    for ((name, fresh), embedded) in fresh.iter().zip(embedded) {
        assert!(
            fresh == embedded,
            "{name} is stale: rerun with VESPER_SIMD_BLESS=1"
        );
    }
}

/// Every profile and simulated host gets the same answer from the port as
/// from the Rust decision it replaces.
#[cfg(feature = "vesper-port")]
#[test]
fn vesper_port_profile_decisions_match_rust() {
    let reference = |features: Features| -> Result<(), Error> {
        match features {
            Features::X86 {
                sse3,
                ssse3,
                sse41,
                sse42,
            } if sse3 && ssse3 && sse41 && sse42 => Ok(()),
            Features::Aarch64 { neon: true } => Ok(()),
            Features::Other => Err(Error::UnsupportedHost),
            _ => Err(Error::MissingBaselineFeatures),
        }
    };
    for bits in 0..16u32 {
        let bit = |i: u32| bits & (1 << i) != 0;
        for features in [
            Features::X86 {
                sse3: bit(0),
                ssse3: bit(1),
                sse41: bit(2),
                sse42: bit(3),
            },
            Features::Aarch64 { neon: bit(0) },
            Features::Other,
        ] {
            assert_eq!(check_features(features), reference(features));
        }
    }
    for profile in [
        IsaProfileKind::Baseline128,
        IsaProfileKind::Avx2,
        IsaProfileKind::Avx512,
        IsaProfileKind::Sve2,
        IsaProfileKind::Rvv1,
    ] {
        for features in [0, 2, 3] {
            for bits in [32, 64] {
                let want = if profile != IsaProfileKind::Baseline128 {
                    1
                } else if bits != 64 {
                    2
                } else {
                    features
                };
                assert_eq!(
                    port::profile_support(profile_code(profile), bits, features),
                    want,
                    "{profile:?} {features} {bits}"
                );
            }
        }
    }
}

/// The Windows x64 code run under its own calling convention on any x86-64
/// Unix host: arguments in rcx, rdx, r8 and r9 with shadow space, and
/// xmm6-xmm15 non-volatile.
#[cfg(all(target_arch = "x86_64", unix))]
mod windows_code {
    use super::reference;
    use crate::{CODE_ALIGNMENT, SCANNER, ScanResult, code};
    use std::arch::x86_64::{__m128i, _mm_set1_epi8};
    use vesper_native_link::{Declaration, Executable, Function, Linkage};

    const SHADOW_BYTES: usize = 32;
    const RED_ZONE_BYTES: usize = 128;
    type WinEntry = unsafe extern "win64" fn(*const u8, u64, u8, *mut u8) -> u64;

    fn load() -> Option<(Executable, WinEntry)> {
        profile_ok()?;
        let declarations = [Declaration {
            symbol: SCANNER.to_string(),
            linkage: Linkage::Export,
        }];
        let functions = [Function {
            func_id: 0,
            alignment: CODE_ALIGNMENT,
            code: code::X86_64_WINDOWS_CODE.to_vec(),
            relocs: Vec::new(),
        }];
        let memory = Executable::link(&declarations, &functions).unwrap();
        let pointer = memory.function(0).unwrap();
        // SAFETY: the code is the scanner with the Windows x64 C ABI.
        let entry = unsafe { std::mem::transmute::<*const u8, WinEntry>(pointer) };
        Some((memory, entry))
    }

    fn profile_ok() -> Option<()> {
        crate::profile_support(crate::IsaProfileKind::Baseline128)
            .ok()
            .map(|_| ())
    }

    #[test]
    fn matches_the_reference_on_every_tail() {
        let _guard = crate::port_test_lock();
        let Some((_memory, entry)) = load() else {
            return;
        };
        let data: Vec<u8> = (0..300u32).map(|i| (i * 131 + 7) as u8).collect();
        for delimiter in [0u8, 7, 255] {
            for offset in 0..17 {
                for len in 0..100 {
                    let slice = &data[offset..offset + len];
                    let mut xor = 0u8;
                    // SAFETY: `slice` is readable and `xor` writable.
                    let matches = unsafe { entry(slice.as_ptr(), len as u64, delimiter, &mut xor) };
                    assert_eq!(
                        ScanResult { matches, xor },
                        reference(slice, delimiter),
                        "offset {offset} len {len} delimiter {delimiter}"
                    );
                }
            }
        }
    }

    #[test]
    fn keeps_xmm6_to_xmm15() {
        let _guard = crate::port_test_lock();
        let Some((_memory, entry)) = load() else {
            return;
        };
        let data = [7u8; 100];
        let mut xor = 0u8;
        // SAFETY: the vectors are plain values.
        let before: [__m128i; 10] = std::array::from_fn(|i| unsafe { _mm_set1_epi8(i as i8 + 1) });
        let mut after = before;
        let matches: u64;
        let [
            mut x6,
            mut x7,
            mut x8,
            mut x9,
            mut x10,
            mut x11,
            mut x12,
            mut x13,
            mut x14,
            mut x15,
        ] = before;
        // SAFETY: the call follows the Windows x64 convention: shadow space,
        // 16-byte alignment, arguments in rcx, rdx, r8, r9; the red zone is
        // skipped and rsp restored from r12, which the callee preserves.
        unsafe {
            std::arch::asm!(
                "mov r12, rsp",
                "sub rsp, {red}",
                "and rsp, -16",
                "sub rsp, {shadow}",
                "call {entry}",
                "mov rsp, r12",
                red = const RED_ZONE_BYTES,
                shadow = const SHADOW_BYTES,
                entry = in(reg) entry,
                inout("rcx") data.as_ptr() => _,
                inout("rdx") data.len() as u64 => _,
                inout("r8") 7u64 => _,
                inout("r9") &mut xor as *mut u8 => _,
                lateout("rax") matches,
                out("r12") _,
                inout("xmm6") x6, inout("xmm7") x7, inout("xmm8") x8, inout("xmm9") x9,
                inout("xmm10") x10, inout("xmm11") x11, inout("xmm12") x12,
                inout("xmm13") x13, inout("xmm14") x14, inout("xmm15") x15,
                clobber_abi("C"),
            );
        }
        after.copy_from_slice(&[x6, x7, x8, x9, x10, x11, x12, x13, x14, x15]);
        assert_eq!(matches, 100);
        for (i, (a, b)) in before.iter().zip(&after).enumerate() {
            let (a, b) = unsafe {
                (
                    std::mem::transmute::<__m128i, [u8; 16]>(*a),
                    std::mem::transmute::<__m128i, [u8; 16]>(*b),
                )
            };
            assert_eq!(a, b, "xmm{} changed", i + 6);
        }
    }
}
