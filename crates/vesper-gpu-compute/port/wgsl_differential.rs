//! Compare in-memory compilation against the installed naga oracle.
#[path = "../tests/support/wgsl.rs"]
mod oracle;

use std::{hint::black_box, time::Instant};

const KERNELS: &[(&str, &str)] = &[
    (
        "short_circuit",
        include_str!("../../vesper-ignis-shader/vesper/wgsl/tests/short_circuit.wgsl"),
    ),
    ("attention", include_str!("../src/shaders/attention.wgsl")),
    ("kv_write", include_str!("../src/shaders/kv_write.wgsl")),
    ("matmul", include_str!("../src/shaders/matmul.wgsl")),
    ("rms_norm", include_str!("../src/shaders/rms_norm.wgsl")),
    ("rope", include_str!("../src/shaders/rope.wgsl")),
    ("swiglu", include_str!("../src/shaders/swiglu.wgsl")),
    ("add", include_str!("../tests/support/add.wgsl")),
    ("nested", include_str!("../tests/support/nested.wgsl")),
    ("m", include_str!("../tests/support/clamp.wgsl")),
    (
        "keys_main",
        concat!(
            include_str!("../src/shaders/broadphase.wgsl"),
            include_str!("../src/shaders/bp_keys.wgsl")
        ),
    ),
    (
        "scan_main",
        concat!(
            include_str!("../src/shaders/broadphase.wgsl"),
            include_str!("../src/shaders/bp_scan.wgsl")
        ),
    ),
    (
        "sort_main",
        concat!(
            include_str!("../src/shaders/broadphase.wgsl"),
            include_str!("../src/shaders/bp_sort.wgsl")
        ),
    ),
    (
        "sweep_main",
        concat!(
            include_str!("../src/shaders/broadphase.wgsl"),
            include_str!("../src/shaders/bp_sweep.wgsl")
        ),
    ),
];

const VERTEX: u32 = 0;
const FRAGMENT: u32 = 4;
const COMPUTE: u32 = 5;

fn check_graphics_entries() {
    const GRAPHICS: &str = "
        @vertex fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
            return vec4<f32>(0.0, 0.0, 0.0, 1.0);
        }
        @fragment fn fs() -> @location(0) vec4<f32> {
            return vec4<f32>(1.0, 0.0, 0.0, 1.0);
        }";
    let reference = naga::front::wgsl::parse_str(GRAPHICS).unwrap();
    for (model, stage) in [
        (VERTEX, naga::ShaderStage::Vertex),
        (FRAGMENT, naga::ShaderStage::Fragment),
        (COMPUTE, naga::ShaderStage::Compute),
    ] {
        for name in ["vs", "fs", "", "v", "vs_extra", "VS"] {
            let expected = reference
                .entry_points
                .iter()
                .any(|e| e.stage == stage && e.name == name);
            let compiled = wgsl::wgsl_compile_entry(GRAPHICS.as_bytes(), model, name.as_bytes());
            let view = compiled.as_ref();
            assert_eq!(
                !view.binary().as_slice().is_empty(),
                expected,
                "{stage:?} {name}"
            );
            assert_eq!(!view.layout().as_slice().is_empty(), expected);
        }
    }
}

fn check_helper_calls() {
    let compare = |source: &str, expected: bool| {
        let reference = oracle::compile_wgsl(source, "main");
        assert_eq!(reference.is_ok(), expected, "{source}: {reference:?}");
        let compiled = wgsl::wgsl_compile_entry(source.as_bytes(), COMPUTE, b"main");
        assert_eq!(
            !compiled.as_ref().binary().as_slice().is_empty(),
            expected,
            "{source}"
        );
    };
    for count in [1, 2, 3, 4, 5, 16, 64] {
        let params = (0..count)
            .map(|i| format!("x{i}: u32,"))
            .collect::<String>();
        let args = "1u,".repeat(count);
        compare(
            &format!(
                "fn first({params}) -> u32 {{ return x0; }}
            @compute @workgroup_size(1) fn main() {{ let v = first({args}); }}"
            ),
            true,
        );
    }
    for (expression, valid) in [
        ("zero()", true),
        ("zero(1u)", false),
        ("pick(1u, 2u, zero(), 4u)", true),
        ("pick(1u, 2u, 3u, mixed(1u, 2u, 3u, true))", true),
        ("pick(1u, 2u, 3u)", false),
        ("pick(1u, 2u, 3u, 4u, 5u)", false),
        ("mixed(1u, 2u, 3u, 4u)", false),
        ("pick(1u, 2u, 3u, true)", false),
    ] {
        compare(
            &format!(
                "fn zero() -> u32 {{ return 0u; }}
            fn pick(a: u32, b: u32, c: u32, d: u32) -> u32 {{ return d; }}
            fn mixed(a: u32, b: u32, c: u32, d: bool) -> u32 {{ return a; }}
            @compute @workgroup_size(1) fn main() {{ let v = {expression}; }}"
            ),
            valid,
        );
    }
}

#[test]
fn compiled_interface_matches_naga() {
    const SPIRV_MAGIC: u32 = 0x0723_0203;
    let before = wgsl::live_allocations();
    check_graphics_entries();
    check_helper_calls();
    for &(entry, source) in KERNELS {
        let expected = oracle::compile_wgsl(source, entry).unwrap();
        let module = wgsl::wgsl_compile(source.as_bytes());
        let view = module.as_ref();
        let named = wgsl::wgsl_compile_entry(source.as_bytes(), COMPUTE, entry.as_bytes());
        assert_eq!(
            named.as_ref().binary().as_slice(),
            view.binary().as_slice(),
            "{entry}"
        );
        assert!(
            view.binary()
                .as_slice()
                .starts_with(&SPIRV_MAGIC.to_le_bytes()),
            "{entry} at {}",
            view.error_offset()
        );
        let layout = view.layout();
        let text = std::str::from_utf8(layout.as_slice()).unwrap();
        let [x, y, z] = expected.workgroup_size;
        assert_eq!(
            text.lines().next().unwrap(),
            format!("compute {entry} {x} {y} {z}")
        );
        let bindings = text
            .lines()
            .filter(|line| line.starts_with(|c: char| c.is_ascii_digit()))
            .count();
        assert_eq!(
            bindings, expected.storage_bindings as usize,
            "{entry}: {text}"
        );
        let immediate = text
            .lines()
            .find_map(|line| line.strip_prefix("immediate "))
            .map_or(0, |n| n.parse::<u32>().unwrap());
        assert_eq!(immediate, expected.immediate_bytes, "{entry}: {text}");
    }
    for source in [
        "",
        "fn (",
        "@compute @workgroup_size(1) fn main() { loop { break if true; } }",
        "@compute @workgroup_size(1) fn main() { loop { continuing { continue; } } }",
        "@compute @workgroup_size(1) fn main() { loop { continuing { return; } } }",
        "@compute @workgroup_size(1) fn main() { loop { continuing { break if 1u; } } }",
        "@compute @workgroup_size(1) fn main() { loop { continuing { break if true; } break; } }",
        "@compute @workgroup_size(0) fn main() {}",
        "@compute @workgroup_size(1) fn main() { let i = missing; }",
    ] {
        assert!(oracle::compile_wgsl(source, "main").is_err(), "{source}");
        let module = wgsl::wgsl_compile(source.as_bytes());
        assert!(module.as_ref().binary().as_slice().is_empty());
        assert!(module.as_ref().layout().as_slice().is_empty());
        assert!(module.as_ref().error_offset() <= source.len() as u64);
    }
    // WGSL forbids accessing a declaration bypassed by continue.
    // Naga accepts this input, so check the language rule separately.
    {
        let bypassed = "@compute @workgroup_size(1) fn main() {
            var i = 0u;
            loop { if i == 1u { continue; } let late = i > 2u; continuing { i++; break if late; } }
        }";
        let module = wgsl::wgsl_compile(bypassed.as_bytes());
        assert!(module.as_ref().binary().as_slice().is_empty());
        assert!(module.as_ref().layout().as_slice().is_empty());
    }
    assert_eq!(wgsl::live_allocations(), before);
}

#[test]
#[ignore = "manual optimized ABBA"]
fn compile_abba() {
    const EPOCHS: usize = 11;
    const REPEATS: usize = 64;
    let measure = |candidate: bool| {
        let start = Instant::now();
        for _ in 0..REPEATS {
            for &(entry, source) in KERNELS {
                if candidate {
                    let module = wgsl::wgsl_compile(black_box(source.as_bytes()));
                    assert!(!black_box(module.as_ref().binary().as_slice()).is_empty());
                } else {
                    black_box(oracle::compile_wgsl(black_box(source), entry).unwrap());
                }
            }
        }
        start.elapsed().as_nanos()
    };
    measure(false);
    measure(true);
    let mut ratios = [0.0; EPOCHS];
    for ratio in &mut ratios {
        let a = measure(false);
        let b = measure(true);
        let b2 = measure(true);
        let a2 = measure(false);
        *ratio = (b + b2) as f64 / (a + a2) as f64;
    }
    ratios.sort_by(f64::total_cmp);
    println!(
        "Vesper/naga median {:.3} across {EPOCHS} ABBA epochs, {REPEATS} repeats of {} kernels. Ratios {ratios:?}",
        ratios[EPOCHS / 2],
        KERNELS.len()
    );
}
