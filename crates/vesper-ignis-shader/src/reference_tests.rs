//! Differential tests of artifact assembly, request keys and the cache
//! checks: the Vesper library against the Rust references in `reference`.

use crate::artifact::Target;
use crate::port::{self, binding};
use crate::reference::{
    CACHE_HEADER, MAGIC, OPCODE_BITS, ReferenceArtifact, VERSION_1_6, cache_entry_valid_rust,
    decode_rust, request_key_rust,
};
use crate::{Bundle, Compiler, Error, Targets, WireField, WireRecord};
use serde_json::{Value, json};
use spirv::{ExecutionModel, Op};

const ALL_SELECTIONS: [Targets; 3] = [Targets::Vulkan, Targets::VulkanHeap, Targets::Portable];
const GUEST_SIZES: [usize; 9] = [0, 1, 63, 64, 1023, 1024, 1025, 4097, 1 << 20];
const SPIRV_WORDS_PER_ENTRY_FIXED: usize = 3;
const BAD_UTF8: &[u8] = &[0xff, 0xfe, b'x'];

fn argument(targets: Targets) -> &'static str {
    match targets {
        Targets::Vulkan => "vulkan",
        Targets::VulkanHeap => "heap128",
        Targets::Portable => "portable",
    }
}

fn spirv_with_entries(entries: &[(ExecutionModel, &str)]) -> Vec<u8> {
    let mut words = vec![
        spirv::MAGIC_NUMBER,
        VERSION_1_6,
        0,
        2 + entries.len() as u32,
        0,
    ];
    for (model, name) in entries {
        let mut name_bytes = name.as_bytes().to_vec();
        name_bytes.push(0);
        while !name_bytes.len().is_multiple_of(size_of::<u32>()) {
            name_bytes.push(0);
        }
        let name_words = name_bytes.len() / size_of::<u32>();
        let words_in_entry = SPIRV_WORDS_PER_ENTRY_FIXED + name_words;
        words.push(((words_in_entry as u32) << OPCODE_BITS) | (Op::EntryPoint as u32));
        words.push(*model as u32);
        words.push(1);
        for &chunk in name_bytes.as_chunks::<{ size_of::<u32>() }>().0 {
            words.push(u32::from_le_bytes(chunk));
        }
    }
    words.into_iter().flat_map(u32::to_le_bytes).collect()
}

fn spirv_with_entry(model: ExecutionModel, name: &str) -> Vec<u8> {
    spirv_with_entries(&[(model, name)])
}

/// A bundle of the given parts, each behind its length.
fn bundle_of(parts: &[&[u8]]) -> Vec<u8> {
    let mut bytes = MAGIC.to_vec();
    for part in parts {
        bytes.extend_from_slice(&(part.len() as u32).to_le_bytes());
        bytes.extend_from_slice(part);
    }
    bytes
}

fn reflection_text(entries: &[(&str, Option<Value>)]) -> String {
    let points: Vec<Value> = entries
        .iter()
        .map(|(name, stage)| match stage {
            Some(stage) => json!({"name": name, "stage": stage}),
            None => json!({"name": name}),
        })
        .collect();
    json!({"entryPoints": points}).to_string()
}

fn framed_names(entries: &[&str]) -> Vec<u8> {
    let mut packed = Vec::new();
    for entry in entries {
        packed.extend_from_slice(&(entry.len() as u32).to_le_bytes());
        packed.extend_from_slice(entry.as_bytes());
    }
    packed
}

/// Both readers answer the same: the same error text, or the same targets,
/// code and reflection value.
fn assert_same(data: &[u8], entries: &[&str], selection: Targets, case: &str) {
    let reference = decode_rust(data, entries, selection);
    let vesper = port::decode_bundle(data, entries, selection);
    match (reference, vesper) {
        (Ok(reference), Ok(vesper)) => {
            assert_eq!(reference.len(), vesper.len(), "{case}: target count");
            for (want, got) in reference.iter().zip(&vesper) {
                let ReferenceArtifact {
                    target,
                    reflection,
                    code,
                } = want;
                assert_eq!(*target, got.target, "{case}: target");
                assert_eq!(code, &got.code, "{case}: code");
                let parsed: Value = serde_json::from_slice(&got.reflection)
                    .unwrap_or_else(|e| panic!("{case}: reflection is not JSON: {e}"));
                assert_eq!(reflection, &parsed, "{case}: reflection");
            }
        }
        (Err(Error::Artifact(want)), Err(Error::Artifact(got))) => {
            assert_eq!(want, got, "{case}: error");
        }
        (reference, vesper) => panic!("{case}: reference {reference:?}, vesper {vesper:?}"),
    }
}

const STAGE_MODELS: [(ExecutionModel, &str, bool); 11] = [
    (ExecutionModel::GLCompute, "compute", false),
    (ExecutionModel::Vertex, "vertex", false),
    (ExecutionModel::Fragment, "fragment", false),
    (ExecutionModel::MeshEXT, "mesh", false),
    (ExecutionModel::TaskEXT, "amplification", false),
    (ExecutionModel::RayGenerationKHR, "raygeneration", true),
    (ExecutionModel::ClosestHitKHR, "closesthit", true),
    (ExecutionModel::AnyHitKHR, "anyhit", true),
    (ExecutionModel::MissKHR, "miss", true),
    (ExecutionModel::IntersectionKHR, "intersection", true),
    (ExecutionModel::CallableKHR, "callable", true),
];

#[test]
fn every_stage_with_every_reported_value_assembles_like_rust() {
    for (model, stage, _) in STAGE_MODELS {
        let code = spirv_with_entry(model, "main");
        for reported in [
            None,
            Some(json!(stage)),
            Some(json!("")),
            Some(json!("wrong")),
            Some(Value::Null),
            Some(json!(1)),
            Some(json!(true)),
            Some(json!([stage])),
        ] {
            // The Vulkan bundle has one target; the portable bundle names a
            // different target's entry bare or wrong in turn.
            let reflection = reflection_text(&[("main", reported.clone())]);
            let data = bundle_of(&[reflection.as_bytes(), &code]);
            assert_same(&data, &["main"], Targets::Vulkan, stage);
            for bad in 0..ALL_SELECTIONS.len() {
                let mut parts: Vec<Vec<u8>> = Vec::new();
                for (index, binary) in [code.as_slice(), b"hlsl", b"metal"].iter().enumerate() {
                    let entry = if index == bad {
                        reported.clone()
                    } else {
                        Some(json!(stage))
                    };
                    parts.push(reflection_text(&[("main", entry)]).into_bytes());
                    parts.push(binary.to_vec());
                }
                let refs: Vec<&[u8]> = parts.iter().map(Vec::as_slice).collect();
                assert_same(&bundle_of(&refs), &["main"], Targets::Portable, stage);
            }
        }
    }
}

#[test]
fn unsupported_and_missing_entries_report_the_spirv_errors() {
    let unsupported = spirv_with_entry(ExecutionModel::Kernel, "main");
    let other = spirv_with_entry(ExecutionModel::GLCompute, "other");
    let doubled = spirv_with_entries(&[
        (ExecutionModel::GLCompute, "main"),
        (ExecutionModel::GLCompute, "main"),
    ]);
    let wrong_version = [spirv::MAGIC_NUMBER, 0x0001_0500, 0, 1, 0]
        .into_iter()
        .flat_map(u32::to_le_bytes)
        .collect::<Vec<u8>>();
    let reflection = reflection_text(&[("main", Some(json!("compute")))]);
    for (case, code) in [
        ("unsupported", unsupported),
        ("other", other),
        ("doubled", doubled),
        ("version", wrong_version),
        ("empty-ish", vec![0u8; 3]),
    ] {
        let data = bundle_of(&[reflection.as_bytes(), &code]);
        assert_same(&data, &["main"], Targets::Vulkan, case);
    }
}

#[test]
fn several_entries_splice_every_bare_stage() {
    let code = spirv_with_entries(&[
        (ExecutionModel::GLCompute, "alpha"),
        (ExecutionModel::RayGenerationKHR, "bravo"),
        (ExecutionModel::MissKHR, "charlie_2"),
        (ExecutionModel::ClosestHitKHR, "_delta"),
    ]);
    let entries = ["alpha", "bravo", "charlie_2", "_delta"];
    let layouts: [&str; 6] = [
        r#"{"entryPoints":[{"name":"alpha","stage":"compute"},{"name":"bravo"},{"name":"charlie_2"},{"name":"_delta"}]}"#,
        r#"{"entryPoints":[{"name":"alpha","stage":"compute"},{"stage":"raygeneration","name":"bravo"},{"name":"charlie_2"},{"name":"_delta","stage":"closesthit"}]}"#,
        "  {\n\t\"parameters\" : [ {\"name\": \"}{[\\\"],\"} ] ,\r\n \"entryPoints\" : [ { \"name\" : \"alpha\" , \"stage\" : \"compute\" } , {\"name\":\"bravo\"} ,\n{\"name\":\"charlie_2\",\"x\":[1,{\"y\":\"]\"}]}, {\"name\":\"_delta\"} ] , \"tail\": null }\n  ",
        r#"{"entryPoints":[{"name":"alpha","stage":"compute"},{"name":"bravo"},{"name":"charlie_2"},{"name":"_delta"}],"entryPoints":[{"name":"alpha","stage":"compute"},{"name":"bravo"},{"name":"charlie_2"},{"name":"_delta"}]}"#,
        r#"{"entry\u0050oints":[{"name":"alpha","stage":"compute"},{"name":"bravo"},{"name":"charlie_2"},{"name":"_delta"}]}"#,
        r#"{"a":{"entryPoints":[]},"entryPoints":[{"name":"alpha","stage":"compute"},{"name":"bravo"},{"na\u006de":"charlie_2"},{"name":"_delta"}]}"#,
    ];
    for (index, reflection) in layouts.iter().enumerate() {
        let data = bundle_of(&[reflection.as_bytes(), &code]);
        let blobs = |count: usize| -> Vec<u8> {
            let mut parts: Vec<&[u8]> = vec![reflection.as_bytes()];
            let slices: Vec<&[u8]> = vec![&code; count];
            parts.extend(slices);
            bundle_of(&parts)
        };
        let _ = data;
        assert_same(
            &blobs(4),
            &entries,
            Targets::Vulkan,
            &format!("layout {index}"),
        );
    }
}

#[test]
fn malformed_reflections_and_counts_match_rust() {
    let code = spirv_with_entry(ExecutionModel::GLCompute, "main");
    let deep = format!("{}1{}", "[".repeat(200), "]".repeat(200));
    let reflections = [
        "",
        "{",
        "{not json",
        "null",
        r#"{"entryPoints":{}}"#,
        r#"{"entryPoints":[]}"#,
        r#"{"entryPoints":[{"name":"main"},{"name":"two"}]}"#,
        r#"{"entryPoints":[{"name":"other"}]}"#,
        r#"{"entryPoints":[{"name":1}]}"#,
        r#"{"entryPoints":[1]}"#,
        r#"{"entryPoints":["main"]}"#,
        r#"{"entryPoints":[{"name":"main"}]} trailing"#,
        r#"{"entryPoints":[{"name":"main"}],}"#,
        r#"{"entryPoints":[{"name":"main","stage":"compute"}]}"#,
        r#"{"entryPoints":[{"name":"main","stage":"compute","stage":"vertex"}]}"#,
        r#"{"entryPoints":[{"name":"main","stage":"vertex","stage":"compute"}]}"#,
        r#"{"entryPoints":[{"name":"ma\u0069n"}]}"#,
        &deep,
    ];
    for (index, reflection) in reflections.iter().enumerate() {
        let data = bundle_of(&[reflection.as_bytes(), &code]);
        assert_same(
            &data,
            &["main"],
            Targets::Vulkan,
            &format!("reflection {index}"),
        );
    }
    // Indexing the reference's value by key panics for these roots, so only
    // the Vesper reader answers: there is no entry list.
    for root in ["[]", "1", "true", "\"entryPoints\""] {
        let data = bundle_of(&[root.as_bytes(), &code]);
        assert!(matches!(
            port::decode_bundle(&data, &["main"], Targets::Vulkan),
            Err(Error::Artifact("wrong shader entry count"))
        ));
    }
    for data in [
        b"".to_vec(),
        b"IGNIS".to_vec(),
        b"IGNIS02\0".to_vec(),
        b"IGNIS01\0".to_vec(),
        b"IGNIS01\0\0\0\0\0".to_vec(),
        b"IGNIS01\0\xff\xff\xff\xff".to_vec(),
    ] {
        assert_same(&data, &["main"], Targets::Vulkan, &format!("{data:?}"));
    }
}

#[test]
fn every_truncation_and_extension_of_a_portable_bundle_matches_rust() {
    let code = spirv_with_entries(&[
        (ExecutionModel::GLCompute, "main"),
        (ExecutionModel::MissKHR, "miss"),
    ]);
    let reflection = reflection_text(&[("main", Some(json!("compute"))), ("miss", None)]);
    let data = bundle_of(&[
        reflection.as_bytes(),
        &code,
        &code,
        reflection.as_bytes(),
        b"hlsl one",
        b"hlsl two",
        reflection.as_bytes(),
        b"metal one",
        b"metal two",
    ]);
    // The SPIR-V module holds both entries, so the same code serves both.
    let entries = ["main", "miss"];
    assert_same(&data, &entries, Targets::Portable, "whole");
    for cut in 0..data.len() {
        assert_same(
            &data[..cut],
            &entries,
            Targets::Portable,
            &format!("cut {cut}"),
        );
    }
    let mut longer = data.clone();
    longer.push(0);
    assert_same(&longer, &entries, Targets::Portable, "trailing");
    let mut bad_source = data.clone();
    let at = bad_source
        .windows(b"hlsl one".len())
        .position(|w| w == b"hlsl one")
        .unwrap();
    bad_source[at..at + BAD_UTF8.len()].copy_from_slice(BAD_UTF8);
    assert_same(&bad_source, &entries, Targets::Portable, "bad utf-8");
    for bad in [
        &[0xc0, 0x80][..],
        &[0xed, 0xa0, 0x80],
        &[0xf4, 0x90, 0x80, 0x80],
    ] {
        let mut copy = data.clone();
        copy[at..at + bad.len()].copy_from_slice(bad);
        assert_same(
            &copy,
            &entries,
            Targets::Portable,
            &format!("utf-8 {bad:?}"),
        );
    }
}

#[test]
fn a_decoded_bundle_verifies_wire_records_like_the_assembled_value() {
    let compute = spirv_with_entry(ExecutionModel::GLCompute, "integrate");
    let reflection = json!({
        "entryPoints": [{"name": "integrate", "stage": "compute"}],
        "parameters": [{
            "name": "particles",
            "type": {"resultType": {
                "sizes": [{"kind": "uniform", "value": 20}],
                "fields": [
                    {"name": "position",
                     "binding": {"kind": "uniform", "offset": 0, "size": 16},
                     "type": {"kind": "vector", "elementCount": 4,
                              "elementType": {"scalarType": "float32"}}},
                    {"name": "count",
                     "binding": {"kind": "uniform", "offset": 16, "size": 4},
                     "type": {"kind": "scalar", "scalarType": "uint32"}}
                ]
            }}
        }]
    })
    .to_string();
    let data = bundle_of(&[reflection.as_bytes(), &compute]);
    let key = [7u8; 32];
    let bundle = Bundle::decode(&key, &data, &["integrate"], Targets::Vulkan, Some(42)).unwrap();
    assert_eq!(bundle.fuel_consumed, Some(42));
    assert_eq!(
        bundle.key,
        format!("mif:blake3:{}", blake3::Hash::from(key).to_hex())
    );
    assert_eq!(bundle.artifacts.len(), 1);
    assert_eq!(bundle.artifacts[0].target, Target::Spirv);
    assert_eq!(
        bundle.artifacts[0].code("integrate"),
        Some(compute.as_slice())
    );
    assert_eq!(bundle.artifacts[0].code("other"), None);
    assert_eq!(bundle.spirv("integrate").unwrap().len() * 4, compute.len());
    assert!(bundle.spirv("other").is_err());
    let mut fields = [
        WireField {
            name: "position",
            offset: 0,
            bytes: 16,
            scalar: "float32",
            lanes: 4,
        },
        WireField {
            name: "count",
            offset: 16,
            bytes: 4,
            scalar: "uint32",
            lanes: 1,
        },
    ];
    let record = |fields: &[WireField<'_>]| {
        bundle
            .verify(&WireRecord {
                parameter: "particles",
                size: 20,
                fields,
            })
            .is_ok()
    };
    assert!(record(&fields));
    fields[1].offset = 12;
    assert!(!record(&fields));
}

#[test]
fn request_keys_match_the_blake3_derivation() {
    let guest: Vec<u8> = (0..200u32).map(|i| (i * 7) as u8).collect();
    let identity = blake3::hash(&guest);
    assert_eq!(port::guest_identity(&guest), identity.as_bytes());
    let big = "x".repeat(70_000);
    let sources = ["a", "void main() {}", "line\nbreak\u{e9}", big.as_str()];
    let entry_sets: [&[&str]; 4] = [&["main"], &["a", "b"], &["_x1", "Y2", "main_3"], &["e"; 1]];
    for targets in ALL_SELECTIONS {
        for source in sources {
            for entries in entry_sets {
                let packed = framed_names(entries);
                let key = port::request_key(
                    identity.as_bytes(),
                    targets.selection(),
                    source.as_bytes(),
                    &packed,
                    entries.len() as u64,
                );
                let want = request_key_rust(&identity, argument(targets), source, entries);
                assert_eq!(key, want.as_bytes(), "{targets:?} {entries:?}");
            }
        }
        assert_eq!(
            port::selection_argument(targets.selection()),
            argument(targets)
        );
    }
    assert!(port::selection_argument(binding::SELECT_PORTABLE + 1).is_empty());
    assert!(
        port::request_key(
            identity.as_bytes(),
            binding::SELECT_PORTABLE + 1,
            b"a",
            &[],
            0
        )
        .is_empty()
    );
    let a = request_key_rust(&identity, "vulkan", "ab", &["c"]);
    let b = request_key_rust(&identity, "vulkan", "a", &["bc"]);
    assert_ne!(a, b);
}

#[test]
fn guest_identity_is_the_blake3_digest_at_every_size() {
    for size in GUEST_SIZES {
        let wasm: Vec<u8> = (0..size).map(|i| (i % 251) as u8).collect();
        assert_eq!(
            port::guest_identity(&wasm),
            blake3::hash(&wasm).as_bytes(),
            "{size}"
        );
    }
}

#[test]
fn cache_names_checksums_and_entries_match_rust() {
    let key = blake3::hash(b"request");
    assert_eq!(
        port::cache_file_name(key.as_bytes()),
        format!("{}.slang", key.to_hex())
    );
    assert_eq!(
        port::bundle_key(key.as_bytes()),
        format!("mif:blake3:{}", key.to_hex())
    );
    assert_eq!(CACHE_HEADER, port::CACHE_HEADER);
    for size in [0usize, 1, 31, 32, 33, 1024, 100_000] {
        let data: Vec<u8> = (0..size).map(|i| (i * 13) as u8).collect();
        let checksum = port::cache_checksum(key.as_bytes(), &data);
        assert_eq!(
            checksum,
            blake3::keyed_hash(key.as_bytes(), &data).as_bytes()
        );
        let mut cached = checksum.clone();
        cached.extend_from_slice(&data);
        assert!(port::cache_entry_valid(key.as_bytes(), &cached), "{size}");
        assert!(cache_entry_valid_rust(&key, &cached));
        for flip in [0, CACHE_HEADER - 1, CACHE_HEADER, cached.len() - 1] {
            if flip < cached.len() {
                cached[flip] ^= 1;
                assert_eq!(
                    port::cache_entry_valid(key.as_bytes(), &cached),
                    cache_entry_valid_rust(&key, &cached),
                    "{size} flip {flip}"
                );
                cached[flip] ^= 1;
            }
        }
        for cut in 0..cached.len().min(CACHE_HEADER + 2) {
            assert_eq!(
                port::cache_entry_valid(key.as_bytes(), &cached[..cut]),
                cache_entry_valid_rust(&key, &cached[..cut]),
                "{size} cut {cut}"
            );
        }
        let other = blake3::hash(b"other");
        assert!(!port::cache_entry_valid(other.as_bytes(), &cached));
    }
    assert!(port::cache_checksum(&[0u8; 31], b"data").is_empty());
    assert!(!port::cache_entry_valid(&[0u8; 31], &[0u8; 64]));
}

/// A guest that ignores its arguments and writes `output` to standard out.
fn canned_guest(output: &[u8]) -> Vec<u8> {
    let escaped: String = output.iter().map(|b| format!("\\{b:02x}")).collect();
    wat::parse_str(format!(
        r#"(module
  (import "wasi_snapshot_preview1" "fd_write"
    (func $write (param i32 i32 i32 i32) (result i32)))
  (memory (export "memory") 1)
  (data (i32.const 16) "{escaped}")
  (func (export "_start")
    (i32.store (i32.const 0) (i32.const 16))
    (i32.store (i32.const 4) (i32.const {len}))
    (drop (call $write (i32.const 1) (i32.const 0) (i32.const 1) (i32.const 8)))))"#,
        len = output.len()
    ))
    .unwrap()
}

#[test]
fn the_compiler_runs_the_guest_once_then_serves_the_store_and_repairs_it() {
    let source = "void integrate() {}";
    let entries = ["integrate"];
    let compute = spirv_with_entry(ExecutionModel::GLCompute, "integrate");
    let reflection = reflection_text(&[("integrate", Some(json!("compute")))]);
    let output = bundle_of(&[reflection.as_bytes(), &compute]);
    let dir = tempfile::tempdir().unwrap();
    let guest = dir.path().join("guest.wasm");
    std::fs::write(&guest, canned_guest(&output)).unwrap();
    let store = dir.path().join("store");
    let compiler = Compiler::open(&guest, &store).unwrap();
    let first = compiler.compile(source, &entries, Targets::Vulkan).unwrap();
    assert!(first.fuel_consumed.unwrap() > 0);
    assert_eq!(first.spirv("integrate").unwrap().len() * 4, compute.len());
    let stored: Vec<_> = std::fs::read_dir(&store).unwrap().collect();
    assert_eq!(stored.len(), 1);
    let file = stored[0].as_ref().unwrap().path();
    assert!(file.to_string_lossy().ends_with(".slang"));
    let raw = std::fs::read(&file).unwrap();
    let key = request_key_rust(
        &blake3::hash(&std::fs::read(&guest).unwrap()),
        "vulkan",
        source,
        &entries,
    );
    assert_eq!(
        file.file_name().unwrap().to_string_lossy(),
        format!("{}.slang", key.to_hex())
    );
    assert!(cache_entry_valid_rust(&key, &raw));
    assert_eq!(&raw[CACHE_HEADER..], output.as_slice());
    let second = compiler.compile(source, &entries, Targets::Vulkan).unwrap();
    assert_eq!(first.key, second.key);
    assert_eq!(second.fuel_consumed, None);
    for damage in [b"truncated".to_vec(), Vec::new(), {
        let mut flipped = raw.clone();
        *flipped.last_mut().unwrap() ^= 1;
        flipped
    }] {
        std::fs::write(&file, damage).unwrap();
        let rebuilt = compiler.compile(source, &entries, Targets::Vulkan).unwrap();
        assert!(rebuilt.fuel_consumed.is_some());
        assert_eq!(std::fs::read(&file).unwrap(), raw);
    }
    // A valid checksum over bytes that are not a bundle is a miss, and the
    // guest's answer replaces it.
    let junk = b"IGNIS01\0junk".to_vec();
    let mut forged = port::cache_checksum(key.as_bytes(), &junk);
    forged.extend_from_slice(&junk);
    std::fs::write(&file, forged).unwrap();
    assert!(
        compiler
            .compile(source, &entries, Targets::Vulkan)
            .unwrap()
            .fuel_consumed
            .is_some()
    );
    assert_eq!(std::fs::read(&file).unwrap(), raw);
    // Another guest identity and another selection key different files.
    assert!(matches!(
        compiler.compile(source, &["a", "a"], Targets::Vulkan),
        Err(Error::Request(_))
    ));
    assert!(matches!(
        compiler.compile(source, &entries, Targets::Portable),
        Err(Error::Artifact(_))
    ));
    let files = std::fs::read_dir(&store).unwrap().count();
    assert_eq!(files, 1, "a failed assembly stores nothing");
}
