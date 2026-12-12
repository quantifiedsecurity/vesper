use vesper_ignis_shader::{Compiler, Error, Target, Targets, WireField, WireRecord};

const SAMPLE: &str = include_str!("shaders/sample.slang");
const ENTRIES: &[&str] = &["integrate", "reverse"];

#[test]
fn one_module_three_targets_checked_layout_and_cache_recovery() {
    let Some(path) = std::env::var_os("VESPER_IGNIS_SLANG_WASM") else {
        eprintln!("set VESPER_IGNIS_SLANG_WASM for the Slang SDK integration test");
        return;
    };
    let store = tempfile::tempdir().unwrap();
    let compiler = Compiler::open(path, store.path()).unwrap();
    let build = || {
        compiler
            .compile(SAMPLE, ENTRIES, Targets::Portable)
            .unwrap()
    };
    let first = build();
    assert!(first.fuel_consumed.unwrap() > 0);
    assert_eq!(first.artifacts.len(), 3);
    for target in [Target::Spirv, Target::Hlsl, Target::Metal] {
        let artifact = first.artifacts.iter().find(|a| a.target == target).unwrap();
        for entry in ENTRIES {
            assert!(!artifact.code(entry).unwrap().is_empty());
        }
    }
    assert_ne!(
        first.spirv(ENTRIES[0]).unwrap(),
        first.spirv(ENTRIES[1]).unwrap()
    );
    let mut fields = [
        WireField {
            name: "position",
            offset: 0,
            bytes: 16,
            scalar: "float32",
            lanes: 4,
        },
        WireField {
            name: "velocity",
            offset: 16,
            bytes: 16,
            scalar: "float32",
            lanes: 4,
        },
    ];
    let verify = |fields: &[WireField]| {
        first.verify(&WireRecord {
            parameter: "particles",
            size: 32,
            fields,
        })
    };
    verify(&fields).unwrap();
    fields[1].offset = 12;
    assert!(verify(&fields).is_err());
    let wrong = WireRecord {
        parameter: "particles",
        size: 32,
        fields: &fields,
    };
    assert!(matches!(
        compiler.compile_checked(SAMPLE, ENTRIES, Targets::Portable, &[wrong]),
        Err(Error::Wire(_))
    ));
    fields[1].offset = 16;
    fields[1].scalar = "int32";
    assert!(verify(&fields).is_err());
    let second = build();
    assert_eq!(first.key, second.key);
    assert_eq!(second.fuel_consumed, None);
    let file = std::fs::read_dir(store.path())
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    std::fs::write(file, b"truncated").unwrap();
    let rebuilt = build();
    assert!(rebuilt.fuel_consumed.is_some());
    assert_eq!(
        rebuilt.spirv(ENTRIES[0]).unwrap(),
        first.spirv(ENTRIES[0]).unwrap()
    );
    assert_ne!(
        compiler
            .compile(SAMPLE, ENTRIES, Targets::Vulkan)
            .unwrap()
            .key,
        first.key
    );
    assert!(matches!(
        compiler.compile("bad shader!", ENTRIES, Targets::Portable),
        Err(Error::Diagnostics(_))
    ));
    assert!(matches!(
        compiler.compile(SAMPLE, &["missing"], Targets::Vulkan),
        Err(Error::Diagnostics(_))
    ));
    assert!(matches!(
        compiler.compile(SAMPLE, &["a", "a"], Targets::Vulkan),
        Err(Error::Request(_))
    ));
    let ray = compiler
        .compile(
            include_str!("shaders/reorder.slang"),
            &["shadeByMaterial"],
            Targets::Vulkan,
        )
        .unwrap();
    let words = ray.spirv("shadeByMaterial").unwrap();
    let bytes: Vec<_> = words.into_iter().flat_map(u32::to_le_bytes).collect();
    for name in ["SPV_EXT_shader_invocation_reorder", "SPV_KHR_ray_tracing"] {
        assert!(
            bytes
                .windows(name.len())
                .any(|part| part == name.as_bytes())
        );
    }
}
