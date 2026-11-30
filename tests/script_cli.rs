use std::{
    fs,
    path::PathBuf,
    process::{Command, Output},
    sync::atomic::{AtomicU64, Ordering},
};

const SHEBANG: &str = "#!/usr/bin/env vesper";
const ARGUMENT_SCRIPT: &str = r#"use @vesper-std/env::{arg_count, arg_bytes};
fn main() -> u64 eff [Ffi[StdEnv]] {
    match arg_bytes(1) {
        Option::Some(arg) => wrapping_add(arg_count(), arg.len()),
        Option::None => 100,
    }
}
"#;

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "vesper-script-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn script(&self, name: &str, source: &str) -> PathBuf {
        let path = self.0.join(name);
        fs::write(&path, source).unwrap();
        path
    }

    fn vesper(&self) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_vesper"));
        command.env_remove("VESPER_AGENT_MODE");
        command.env("VESPER_SCRIPT_CACHE", self.0.join("cache"));
        if let Some(root) = option_env!("CARGO_MANIFEST_DIR") {
            let std = PathBuf::from(root).join("packages/vesper-std");
            if std.is_dir() {
                command.env("VESPER_STD_PATH", std);
            }
        }
        command
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn assert_code(output: Output, code: i32) {
    assert_eq!(
        output.status.code(),
        Some(code),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn hosted_caller_object_gives_each_function_its_own_section() {
    use object::{Object, ObjectSection};
    use vesper::{check, native, parser};

    let parsed = parser::parse(
        "fn step(n: i64) -> i64 {
            if n <= 1 { 1 } else { wrapping_add(n, step(wrapping_sub(n, 1))) }
        }
        fn main() -> i64 { step(9) }",
    );
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    let checked = check::check(&parsed.module);
    assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
    let bytes = native::script_caller_object(
        &checked.world,
        "main",
        Some("x86_64-unknown-linux-gnu"),
        &Default::default(),
    )
    .unwrap();
    let object = object::File::parse(bytes.as_slice()).unwrap();
    let text_sections = object
        .sections()
        .filter(|section| section.name().is_ok_and(|name| name.starts_with(".text.")))
        .count();
    assert!(
        text_sections >= 2,
        "found {text_sections} function sections"
    );
}

#[test]
fn aot_reuses_the_caller_object_across_leaf_implementation_changes() {
    let scratch = Scratch::new();
    let leaf = scratch.0.join("leaf");
    fs::create_dir_all(leaf.join("src")).unwrap();
    fs::write(
        leaf.join("Loom.toml"),
        "[package]\nname = '@test/leaf'\nversion = '1.0.0'\nedition = '2026'\n",
    )
    .unwrap();
    let dependency = leaf.join("src/lib.ves");
    fs::write(
        &dependency,
        "fn private(x: i64) -> i64 { x }\npub fn value(in x: i64) -> i64 { private(x) }\n",
    )
    .unwrap();
    let script = scratch.script(
        "interface-cache.ves",
        r#"//! ```loom
//! [dependencies."@test/leaf"]
//! version = "1"
//! path = "leaf"
//! ```
use @test/leaf::value;
fn main() -> i64 { value(10) }
"#,
    );
    let invoke = || scratch.vesper().arg(&script).output().unwrap();
    let records = || {
        let cas = vesper_loom_cas::Store::open(scratch.0.join("cache/cas")).unwrap();
        let report = cas.verify_all().unwrap();
        assert!(report.is_clean());
        report.verified_derivations
    };
    let headers = || {
        let mut result = Vec::new();
        for shard in fs::read_dir(scratch.0.join("cache/cas/objects/v1/interface/blob")).unwrap() {
            for file in fs::read_dir(shard.unwrap().path()).unwrap() {
                result.push(fs::read(file.unwrap().path()).unwrap());
            }
        }
        result.sort();
        result
    };
    assert_code(invoke(), 10);
    assert_eq!(records(), 3);
    let original = headers();
    assert_eq!(original.len(), 1);
    let header: serde_json::Value =
        ciborium::from_reader(original[0].strip_prefix(b"VESI\x01").unwrap()).unwrap();
    assert_eq!(header["package"], "@test/leaf");
    let value = &header["functions"]["test__leaf__value"];
    assert_eq!(value["fip"], false);
    assert_eq!(value["effects"]["instances"], serde_json::json!([]));
    assert_eq!(value["native"]["result"]["name"], "i64");

    let libraries = || {
        let mut ids = Vec::new();
        for shard in fs::read_dir(scratch.0.join("cache/cas/objects/v1/artifact/blob")).unwrap() {
            for file in fs::read_dir(shard.unwrap().path()).unwrap() {
                let file = file.unwrap();
                let bytes = fs::read(file.path()).unwrap();
                if let Some(payload) = bytes.strip_prefix(b"VLIB\x01") {
                    let (length, contents) = payload.split_at(size_of::<u64>());
                    let len = u64::from_le_bytes(length.try_into().unwrap()) as usize;
                    let (header, object) = contents.split_at(len);
                    assert!(header.starts_with(b"VESI\x01"));
                    let offset = (bytes.len() - object.len()).next_multiple_of(align_of::<u64>());
                    object::File::parse(&bytes[offset..]).unwrap();
                    ids.push(file.file_name());
                }
            }
        }
        ids.sort();
        ids
    };
    let first_library = libraries();
    assert_eq!(first_library.len(), 1);
    let original_script = fs::read_to_string(&script).unwrap();
    // Move every dependency's global base as well as changing the caller.
    let edited = original_script
        .replace("fn main()", "// a longer caller\nfn main()")
        .replace("value(10)", "value(12)");
    fs::write(&script, edited).unwrap();
    assert_code(invoke(), 12);
    assert_eq!(libraries(), first_library);
    assert_eq!(records(), 5);
    fs::write(&script, original_script).unwrap();

    fs::write(
        &dependency,
        "fn private() -> i64 { 1 }\npub fn value(in x: i64) -> i64 { wrapping_add(x, private()) }\n",
    )
    .unwrap();
    assert_code(invoke(), 11);
    assert_eq!(records(), 7);
    assert_eq!(headers(), original);
    assert_eq!(libraries().len(), 2);

    fs::write(
        &dependency,
        "fn private() -> i64 { 2 }\npub fn value(in x: i64) -> i64 { wrapping_add(x, private()) }\npub fn new_export() -> i64 { private() }\n",
    )
    .unwrap();
    assert_code(invoke(), 12);
    assert_eq!(records(), 10);
    assert_eq!(headers().len(), 2);

    fs::write(
        &dependency,
        "fn private() -> i64 { 13 }\npub fn value(in x: u32) -> i64 { private() }\n",
    )
    .unwrap();
    assert_code(invoke(), 13);
    assert_eq!(records(), 13);
    let scalar_headers = headers();
    assert_eq!(scalar_headers.len(), 3);

    // The independently checked body supplies the scalar FIP contract.
    fs::write(&dependency, "pub @fip fn value(in x: i64) -> i64 { x }\n").unwrap();
    assert_code(invoke(), 10);
    let changed = headers();
    let new_headers: Vec<_> = changed
        .iter()
        .filter(|h| !scalar_headers.contains(h))
        .collect();
    assert_eq!(new_headers.len(), 1);
    let header: serde_json::Value =
        ciborium::from_reader(new_headers[0].strip_prefix(b"VESI\x01").unwrap()).unwrap();
    assert_eq!(header["functions"]["test__leaf__value"]["fip"], true);
    fs::write(
        &dependency,
        "pub @fip fn value(in x: i64) -> i64 { let Box(v) = Box::new(x); v }\n",
    )
    .unwrap();
    let rejected = invoke();
    assert!(!rejected.status.success());
    assert!(String::from_utf8_lossy(&rejected.stderr).contains("E0804"));
    assert_eq!(headers(), changed);
}

#[test]
fn package_check_reuses_only_successful_assembled_inputs() {
    let scratch = Scratch::new();
    let cache = scratch.0.join("check-cache");
    let app = scratch.0.join("app");
    let leaf = scratch.0.join("leaf");
    for dir in [&app, &leaf] {
        fs::create_dir_all(dir.join("src")).unwrap();
    }
    fs::write(app.join("Loom.toml"), "[package]\nname='@test/app'\nversion='1.0.0'\nedition='2026'\n[dependencies.'@test/leaf']\nversion='1'\npath='../leaf'").unwrap();
    fs::write(
        leaf.join("Loom.toml"),
        "[package]\nname='@test/leaf'\nversion='1.0.0'\nedition='2026'",
    )
    .unwrap();
    fs::write(
        app.join("src/main.ves"),
        "use @test/leaf::value;\nfn main() -> i64 { value() }",
    )
    .unwrap();
    let source = leaf.join("src/lib.ves");
    fs::write(&source, "pub fn value() -> i64 { 1 }").unwrap();
    let check = || {
        scratch
            .vesper()
            .env("VESPER_NATIVE_CODE_CACHE", &cache)
            .arg("check")
            .arg(&app)
            .arg("--json")
            .output()
            .unwrap()
    };
    let first = check();
    assert!(
        first.status.success(),
        "{}",
        String::from_utf8_lossy(&first.stderr)
    );
    assert_eq!(check().stdout, first.stdout);
    let store = vesper_loom_cas::Store::open(cache.join("checks/cas")).unwrap();
    assert_eq!(store.verify_all().unwrap().verified_derivations, 1);
    fs::write(&source, "pub fn value() -> i64 { missing }").unwrap();
    for _ in 0..2 {
        let result = check();
        assert!(!result.status.success());
        assert!(
            String::from_utf8_lossy(&result.stdout).contains("missing")
                || String::from_utf8_lossy(&result.stderr).contains("missing")
        );
    }
    assert_eq!(store.verify_all().unwrap().verified_derivations, 1);
    fs::write(&source, "pub fn value() -> i64 { 2 }").unwrap();
    assert!(check().status.success());
    assert_eq!(store.verify_all().unwrap().verified_derivations, 2);
}

#[test]
fn native_package_recheck_retains_full_world_diagnostics_at_moved_locations() {
    let scratch = Scratch::new();
    let cache = scratch.0.join("recheck-cache");
    let app = scratch.0.join("app");
    let leaf = scratch.0.join("leaf");
    for dir in [&app, &leaf] {
        fs::create_dir_all(dir.join("src")).unwrap();
    }
    fs::write(app.join("Loom.toml"), "[package]\nname='@test/app'\nversion='1.0.0'\nedition='2026'\n[dependencies.'@test/leaf']\nversion='1'\npath='../leaf'").unwrap();
    fs::write(
        leaf.join("Loom.toml"),
        "[package]\nname='@test/leaf'\nversion='1.0.0'\nedition='2026'",
    )
    .unwrap();
    fs::write(
        app.join("src/main.ves"),
        "use @test/leaf::value;\nfn main() -> i64 { value() }",
    )
    .unwrap();
    let source = leaf.join("src/lib.ves");
    let write_leaf = |body| {
        fs::write(
            &source,
            format!("{body}\npub fn value() -> i64 {{ private() }}\n"),
        )
        .unwrap();
    };
    let output = scratch
        .0
        .join(format!("program{}", std::env::consts::EXE_SUFFIX));
    let build = |cache: &std::path::Path| {
        scratch
            .vesper()
            .env("VESPER_NATIVE_CODE_CACHE", cache)
            .arg("build")
            .arg(&app)
            .arg("--json")
            .arg("-o")
            .arg(&output)
            .output()
            .unwrap()
    };
    write_leaf("fn private() -> i64 { 1 }");
    assert_code(build(&cache), 0);
    write_leaf("// Move the diagnostic to a new line.\n\nfn private() -> i64 { true }");
    let warm = build(&cache);
    let cold = build(&scratch.0.join("empty-cache"));
    assert!(!warm.status.success());
    assert_eq!(warm.status, cold.status);
    assert_eq!(warm.stdout, cold.stdout);
    assert_eq!(warm.stderr, cold.stderr);
    let stdout = String::from_utf8(warm.stdout).unwrap();
    assert!(stdout.contains("E0200"), "{stdout}");
    assert!(stdout.contains("lib.ves"), "{stdout}");
}

#[test]
fn transitive_package_objects_reuse_the_importing_library_after_a_private_edit() {
    let scratch = Scratch::new();
    let write_package = |name: &str, dependency: Option<&str>, source: &str| {
        let path = scratch.0.join(name);
        fs::create_dir_all(path.join("src")).unwrap();
        let mut manifest =
            format!("[package]\nname = '@test/{name}'\nversion = '1.0.0'\nedition = '2026'\n");
        if let Some(dep) = dependency {
            manifest.push_str(&format!(
                "[dependencies.'@test/{dep}']\nversion = '1'\npath = '../{dep}'\n"
            ));
        }
        fs::write(path.join("Loom.toml"), manifest).unwrap();
        let entry = if name == "app" { "main.ves" } else { "lib.ves" };
        fs::write(path.join("src").join(entry), source).unwrap();
    };
    let write_leaf = |value: &str| {
        write_package(
            "leaf",
            None,
            &format!(
                "{value}\npub copy struct Pair {{ first: i64, second: i64 }}\npub copy enum Choice {{ Empty, Value(i64) }}\npub fn scale(x: f32) -> f32 {{ x * 2.0 }}\npub fn shift(x: f64) -> f64 {{ x - 0.5 }}"
            ),
        );
    };
    write_leaf("fn private() -> i64 { 1 }\npub fn value(x: i64) -> i64 { x +% private() }");
    write_package(
        "middle",
        Some("leaf"),
        "use @test/leaf::{value, scale, shift, Pair};\npub fn compute(x: i64) -> i64 { let pair = Pair { first: x, second: 2 }; if scale(1.25) == 2.5 && shift(4.5) == 4.0 { value(pair.first) +% pair.second } else { 0 } }",
    );
    write_package(
        "app",
        Some("middle"),
        "use @test/middle::compute;\nfn main() -> i64 { compute(3) }",
    );
    let cache = scratch.0.join("package-cache");
    let output = scratch
        .0
        .join(format!("program{}", std::env::consts::EXE_SUFFIX));
    let build = |value| {
        assert_code(
            scratch
                .vesper()
                .env("VESPER_NATIVE_CODE_CACHE", &cache)
                .arg("build")
                .arg(scratch.0.join("app"))
                .arg("-o")
                .arg(&output)
                .output()
                .unwrap(),
            0,
        );
        assert_code(Command::new(&output).output().unwrap(), value);
    };
    build(6);
    let store = vesper_loom_cas::Store::open(cache.join("packages/cas")).unwrap();
    assert_eq!(store.verify_all().unwrap().verified_derivations, 4);
    let interface = cache.join("packages/cas/objects/v1/interface/blob");
    let leaf_header = fs::read_dir(interface)
        .unwrap()
        .flat_map(|shard| fs::read_dir(shard.unwrap().path()).unwrap())
        .map(|file| {
            let bytes = fs::read(file.unwrap().path()).unwrap();
            ciborium::from_reader::<serde_json::Value, _>(bytes.strip_prefix(b"VESI\x01").unwrap())
                .unwrap()
        })
        .find(|header| header["package"] == "@test/leaf")
        .unwrap();
    let pair = &leaf_header["types"]["test__leaf__Pair"];
    assert_eq!(pair["mode"], "Copy");
    assert_eq!(pair["layout"]["size"], 16);
    let choice = &leaf_header["types"]["test__leaf__Choice"];
    assert_eq!(choice["layout"]["kind"]["Enum"][1]["name"], "Value");
    // A warm build relinks to the requested destination. Removing the receipt
    // tree forces the normal path to restore it from the checked objects.
    fs::remove_file(&output).unwrap();
    let missing_linker = scratch.0.join("missing-linker");
    let failed = scratch
        .vesper()
        .env("VESPER_NATIVE_CODE_CACHE", &cache)
        .arg("build")
        .arg(scratch.0.join("app"))
        .arg("--linker")
        .arg(&missing_linker)
        .arg("-o")
        .arg(&output)
        .output()
        .unwrap();
    assert!(!failed.status.success());
    assert!(!output.exists());
    build(6);
    let trees = cache.join("packages/cas/objects/v1/artifact/tree");
    let shard = fs::read_dir(trees).unwrap().next().unwrap().unwrap().path();
    let receipt = fs::read_dir(shard).unwrap().next().unwrap().unwrap().path();
    fs::remove_file(&receipt).unwrap();
    build(6);
    assert!(receipt.is_file());
    assert_eq!(store.verify_all().unwrap().verified_derivations, 4);
    write_leaf("fn private() -> i64 { 4 }\npub fn value(x: i64) -> i64 { x +% private() }");
    build(9);
    assert_eq!(store.verify_all().unwrap().verified_derivations, 6);
    // A public header change invalidates the importing library and caller.
    write_leaf("fn private() -> i64 { 4 }\npub fn value(next: i64) -> i64 { next +% private() }");
    build(9);
    assert_eq!(store.verify_all().unwrap().verified_derivations, 10);

    // The caller and importer must both see a changed field layout.
    let source = scratch.0.join("leaf/src/lib.ves");
    let reordered = fs::read_to_string(&source)
        .unwrap()
        .replace("first: i64, second: i64", "second: i64, first: i64");
    fs::write(source, reordered).unwrap();
    build(9);
    assert_eq!(store.verify_all().unwrap().verified_derivations, 14);
}

#[cfg(target_os = "linux")]
#[test]
fn aot_foreign_objects_follow_transitive_headers_on_cache_hits() {
    let scratch = Scratch::new();
    let package = scratch.0.join("foreign");
    fs::create_dir_all(package.join("src")).unwrap();
    fs::write(
        package.join("Loom.toml"),
        r#"[package]
name = '@test/foreign'
version = '1.0.0'
edition = '2026'
capability_ceiling = ["Ffi[Probe]"]
vsys = ["probe.vsys"]
objects = ["value.c"]
"#,
    )
    .unwrap();
    fs::write(package.join("probe.vsys"), r#"sys library Probe (target = "@TARGET@", abi = "@ABI@", link = "static", name = "probe", artifact = "blake3:0000000000000000000000000000000000000000000000000000000000000000") {
    fn probe_value() -> ForeignVal[u64];
}"#).unwrap();
    fs::write(
        package.join("src/lib.ves"),
        "pub fn value() -> u64 eff [Ffi[Probe]] { Probe::probe_value() }",
    )
    .unwrap();
    fs::write(
        package.join("value.c"),
        "#include \"value.h\"\nunsigned long long probe_value(void) { return ANSWER; }\n",
    )
    .unwrap();
    fs::write(package.join("value.h"), "#include \"inner.h\"\n").unwrap();
    let script = scratch.script(
        "probe.ves",
        r#"//! ```loom
//! capability_ceiling = ["Ffi[Probe]"]
//! forbid_unsafe_ffi = false
//! [dependencies.'@test/foreign']
//! version = '1'
//! path = 'foreign'
//! effects = ["Ffi[Probe]"]
//! ```
use @test/foreign::value;
fn main() -> u64 eff [Ffi[Probe]] { value() }
"#,
    );
    let run = || {
        scratch
            .vesper()
            .env("VESPER_NATIVE_CODE_CACHE", scratch.0.join("objects"))
            .arg(&script)
            .output()
            .unwrap()
    };
    fs::write(package.join("inner.h"), "#define ANSWER 37\n").unwrap();
    assert_code(run(), 37);
    assert_code(run(), 37);
    fs::write(package.join("inner.h"), "#define ANSWER 43\n").unwrap();
    assert_code(run(), 43);
}

#[test]
fn a_private_edit_rebuilds_only_its_own_native_library() {
    let scratch = Scratch::new();
    for name in ["left", "right"] {
        let package = scratch.0.join(name);
        fs::create_dir_all(package.join("src")).unwrap();
        fs::write(
            package.join("Loom.toml"),
            format!("[package]\nname = '@test/{name}'\nversion = '1.0.0'\nedition = '2026'\n"),
        )
        .unwrap();
        fs::write(
            package.join("src/lib.ves"),
            format!("fn private() -> i64 {{ 1 }}\npub fn {name}() -> i64 {{ private() }}\n"),
        )
        .unwrap();
    }
    const MAIN: &str = r#"use @test/left::left;
use @test/right::right;
fn main() -> i64 { wrapping_add(left(), right()) }
"#;
    let manifest = r#"//! ```loom
//! [dependencies."@test/left"]
//! version = "1"
//! path = "left"
//! [dependencies."@test/right"]
//! version = "1"
//! path = "right"
//! ```
"#;
    let script = scratch.script("two-leaves.ves", &format!("{manifest}{MAIN}"));
    let invoke = || scratch.vesper().arg(&script).output().unwrap();
    assert_code(invoke(), 2);
    let store = vesper_loom_cas::Store::open(scratch.0.join("cache/cas")).unwrap();
    assert_eq!(store.verify_all().unwrap().verified_derivations, 4);

    let app = scratch.0.join("app");
    fs::create_dir_all(app.join("src")).unwrap();
    fs::write(
        app.join("Loom.toml"),
        "[package]\nname = '@test/app'\nversion = '1.0.0'\nedition = '2026'\n\
         [dependencies.'@test/left']\nversion = '1'\npath = '../left'\n\
         [dependencies.'@test/right']\nversion = '1'\npath = '../right'\n",
    )
    .unwrap();
    fs::write(app.join("src/main.ves"), MAIN).unwrap();
    let cache = scratch.0.join("native-cache");
    let output = app.join(format!("program{}", std::env::consts::EXE_SUFFIX));
    let build = |cache: &std::path::Path| {
        assert_code(
            scratch
                .vesper()
                .env("VESPER_NATIVE_CODE_CACHE", cache)
                .arg("build")
                .arg(&app)
                .arg("-o")
                .arg(&output)
                .output()
                .unwrap(),
            0,
        );
        Command::new(&output).output().unwrap()
    };
    assert_code(build(&cache), 2);
    let package_store = vesper_loom_cas::Store::open(cache.join("packages/cas")).unwrap();
    assert_eq!(package_store.verify_all().unwrap().verified_derivations, 4);

    fs::write(
        scratch.0.join("left/src/lib.ves"),
        "copy struct Pair { x: i64, y: i64 }\ncopy enum Choice { One, Two }\n\
         fn private(p: Pair, c: Choice) -> i64 { match c { Choice::One => p.x, Choice::Two => p.y } }\n\
         pub fn left() -> i64 { private(Pair { x: 3, y: 5 }, Choice::Two) }\n",
    )
    .unwrap();
    assert_code(invoke(), 6);
    let report = store.verify_all().unwrap();
    assert!(report.is_clean());
    assert_eq!(report.verified_derivations, 6);
    assert_code(build(&cache), 6);
    let report = package_store.verify_all().unwrap();
    assert!(report.is_clean());
    assert_eq!(report.verified_derivations, 6);

    let unavailable = scratch.0.join("not-a-directory");
    fs::write(&unavailable, "").unwrap();
    assert_code(build(&unavailable), 6);
}

#[test]
fn native_package_templates_survive_warm_links_and_bind_body_changes() {
    use object::{Object, ObjectSection, ObjectSymbol, RelocationTarget};

    let scratch = Scratch::new();
    let dep = scratch.0.join("dep");
    fs::create_dir_all(dep.join("src")).unwrap();
    fs::write(
        dep.join("Loom.toml"),
        "[package]\nname = '@test/dep'\nversion = '1.0.0'\nedition = '2026'\n",
    )
    .unwrap();
    let library = dep.join("src/lib.ves");
    let publish = |generic: &str, number: i64, private: i64| {
        fs::write(
            &library,
            format!(
                "pub fn select[T: mod copy](x: T, y: T) -> T {{ {generic} }}\n\
                 pub fn add(x: i64) -> i64 {{ wrapping_add(x, {number}) }}\n\
                 fn private() -> i64 {{ {private} }}\n",
            ),
        )
        .unwrap();
    };
    const CALLER: &str = "use @test/dep::{select, add};\n\
        fn main() -> i64 { if select[bool](true, false) { add(select[i64](3, 7)) } else { add(11) } }\n";
    let script = scratch.script(
        "templates.ves",
        &format!(
            r#"//! ```loom
//! [dependencies."@test/dep"]
//! version = "1"
//! path = "dep"
//! ```
{CALLER}"#
        ),
    );
    let run = || scratch.vesper().arg(&script).output().unwrap();
    let store = vesper_loom_cas::Store::open(scratch.0.join("cache/cas")).unwrap();
    let derivations = || {
        let report = store.verify_all().unwrap();
        assert!(report.is_clean());
        report.verified_derivations
    };
    publish("x", 2, 41);
    assert_code(run(), 5);
    assert_code(run(), 5);
    // An executable, a split caller object and the template-bearing library.
    assert_eq!(derivations(), 3);
    let blobs = scratch.0.join("cache/cas/objects/v1/artifact/blob");
    let artifacts: Vec<_> = fs::read_dir(blobs)
        .unwrap()
        .flat_map(|dir| fs::read_dir(dir.unwrap().path()).unwrap())
        .map(|file| fs::read(file.unwrap().path()).unwrap())
        .collect();
    assert!(artifacts.iter().any(|bytes| bytes.starts_with(b"VLIB\x02")));
    let caller = artifacts
        .iter()
        .find_map(|bytes| {
            let object = object::File::parse(bytes.as_slice()).ok()?;
            (object.kind() == object::ObjectKind::Relocatable).then_some(object)
        })
        .unwrap();
    assert!(!caller.sections().flat_map(|section| section.relocations()).any(|(_, relocation)| {
        matches!(relocation.target(), RelocationTarget::Symbol(index)
            if caller.symbol_by_index(index).is_ok_and(|sym| sym.name().is_ok_and(|name| name.ends_with("__add"))))
    }));
    publish("x", 2, 43);
    assert_code(run(), 5);
    // A private edit rebuilds the leaf and the executable, reusing the caller.
    assert_eq!(derivations(), 5);
    publish("x", 4, 43);
    assert_code(run(), 7);
    // A concrete inline candidate body edit also rebuilds the caller.
    assert_eq!(derivations(), 8);
    publish("y", 4, 43);
    assert_code(run(), 15);
    assert_eq!(derivations(), 11);

    let app = scratch.0.join("app");
    fs::create_dir_all(app.join("src")).unwrap();
    fs::write(
        app.join("Loom.toml"),
        "[package]\nname = '@test/app'\nversion = '1.0.0'\nedition = '2026'\n\
         [dependencies.'@test/dep']\nversion = '1'\npath = '../dep'\n",
    )
    .unwrap();
    fs::write(app.join("src/main.ves"), CALLER).unwrap();
    let cache = scratch.0.join("native-cache");
    let executable = app.join(format!("program{}", std::env::consts::EXE_SUFFIX));
    for _ in 0..2 {
        assert_code(
            scratch
                .vesper()
                .env("VESPER_NATIVE_CODE_CACHE", &cache)
                .arg("build")
                .arg(&app)
                .arg("-o")
                .arg(&executable)
                .output()
                .unwrap(),
            0,
        );
        assert_code(Command::new(&executable).output().unwrap(), 15);
    }
    let package_store = vesper_loom_cas::Store::open(cache.join("packages/cas")).unwrap();
    assert_eq!(package_store.verify_all().unwrap().verified_derivations, 3);

    publish("if true { x } else { y }", 4, 43);
    assert_code(run(), 7);
    // A generic outside the template ABI uses whole-program compilation.
    assert_eq!(derivations(), 12);
}

#[test]
fn script_object_uses_the_windows_standard_library_sources() {
    let scratch = Scratch::new();
    let script = scratch.script(
        "windows-target.ves",
        &format!("{SHEBANG}\npub {ARGUMENT_SCRIPT}"),
    );
    assert_code(
        scratch
            .vesper()
            .args(["build", "--lib", "--target", "x86_64-pc-windows-msvc", "-o"])
            .arg(scratch.0.join("windows-target.obj"))
            .arg(&script)
            .output()
            .unwrap(),
        0,
    );
}

#[test]
fn jit_forwards_arguments_and_embedded_source_locks_round_trip() {
    let scratch = Scratch::new();
    let headerless = scratch.script("headerless.ves", ARGUMENT_SCRIPT);
    assert_code(
        scratch
            .vesper()
            .arg("jit")
            .arg(headerless)
            .output()
            .unwrap(),
        100,
    );
    let script = scratch.script(
        "script with spaces.ves",
        &format!("{SHEBANG}\n{ARGUMENT_SCRIPT}"),
    );
    assert_code(
        scratch
            .vesper()
            .arg("--jit")
            .arg(&script)
            .args(["--a b", "tail"])
            .output()
            .unwrap(),
        8,
    );
    assert_code(
        scratch
            .vesper()
            .args(["resolve", "--embed"])
            .arg(&script)
            .output()
            .unwrap(),
        0,
    );
    let locked = fs::read_to_string(&script).unwrap();
    assert!(locked.contains("[lock.\"@vesper-std/env\"]"));
    assert!(locked.contains("interface_mif = \"mif:blake3:"));
    assert!(locked.ends_with(ARGUMENT_SCRIPT));
    assert_code(
        scratch
            .vesper()
            .args(["run", "--jit", "--locked"])
            .arg(&script)
            .args(["--", "--a b", "tail"])
            .output()
            .unwrap(),
        8,
    );
    fs::write(
        &script,
        locked.replacen("source_blake3 = \"", "source_blake3 = \"0", 1),
    )
    .unwrap();
    let rejected = scratch
        .vesper()
        .args(["run", "--jit", "--locked"])
        .arg(&script)
        .output()
        .unwrap();
    assert!(!rejected.status.success());
    assert!(String::from_utf8_lossy(&rejected.stderr).contains("source lock mismatch"));
}

#[test]
fn an_explicit_ceiling_and_malformed_frontmatter_fail_before_launch() {
    let scratch = Scratch::new();
    let denied = scratch.script("denied.ves", &format!("{SHEBANG}\n//! ```loom\n//! capability_ceiling = [\"Ffi[StdProcess]\"]\n//! ```\nfn main() -> i64 {{ 0 }}\n"));
    let rejected = scratch
        .vesper()
        .args(["run", "--sandbox"])
        .arg(&denied)
        .output()
        .unwrap();
    assert!(!rejected.status.success());
    assert!(String::from_utf8_lossy(&rejected.stderr).contains("outside its capability ceiling"));
    let agent = scratch
        .vesper()
        .env("VESPER_AGENT_MODE", "1")
        .arg("--jit")
        .arg(&denied)
        .output()
        .unwrap();
    assert!(!agent.status.success());
    assert!(String::from_utf8_lossy(&agent.stderr).contains("outside its capability ceiling"));
    let malformed = scratch.script(
        "malformed.ves",
        &format!("{SHEBANG}\n//! ```loom\nfn main() -> i64 {{ 0 }}\n"),
    );
    let rejected = scratch.vesper().arg(malformed).output().unwrap();
    assert!(!rejected.status.success());
    assert!(String::from_utf8_lossy(&rejected.stderr).contains("E0115: unterminated loom fence"));
}

#[test]
fn typed_cli_checks_values_and_generates_help_in_aot_and_jit() {
    let scratch = Scratch::new();
    let source = r#"/// Count or report an input.
@cli
struct Arguments {
    /// A bounded signed count.
    count: i8 is -4..=12,
    /// Preserve the path as an OS string.
    path: OsStr,
    quiet: bool,
    tag: Option[String],
}

use @vesper-std/script::OsStr;

fn main(in config: Arguments) -> i64 {
    if !config.quiet { return 90; }
    match config.path.to_utf8() {
        Result::Ok(path) => { if path != "--help" { return 91; } },
        Result::Err(_) => return 92,
    }
    match config.tag {
        Option::Some(tag) => { if tag != "two words" { return 93; } },
        Option::None => return 94,
    }
    wrapping_i64(config.count)
}
"#;
    let script = scratch.script("typed-cli.ves", source);
    assert_code(
        scratch.vesper().arg("fmt").arg(&script).output().unwrap(),
        0,
    );
    assert_code(
        scratch
            .vesper()
            .args(["fmt", "--check"])
            .arg(&script)
            .output()
            .unwrap(),
        0,
    );
    for tier in ["--aot", "--jit"] {
        let run = |args: &[&str]| {
            scratch
                .vesper()
                .args(["run", tier])
                .arg(&script)
                .arg("--")
                .args(args)
                .output()
                .unwrap()
        };
        assert_code(
            run(&["-q", "--count=7", "--tag", "two words", "--", "--help"]),
            7,
        );
        assert_code(
            run(&["--quiet", "-c", "9", "-t=two words", "--path=--help"]),
            9,
        );
        let help = run(&["--help"]);
        assert!(
            help.status.success(),
            "{}",
            String::from_utf8_lossy(&help.stderr)
        );
        let text = String::from_utf8(help.stdout).unwrap();
        assert!(text.contains("Count or report an input."));
        assert!(text.contains("A bounded signed count."));
        assert!(text.contains("[-4..=12]"));
        let invalid = run(&["--count=13", "--path=x"]);
        assert!(String::from_utf8_lossy(&invalid.stderr).contains("invalid value for --count"));
        assert_code(invalid, 2);
        assert_code(run(&["--path=x"]), 2);
        assert_code(run(&["--bogus"]), 2);
        assert_code(run(&["--quiet", "--quiet"]), 2);
    }
}

#[test]
#[cfg(unix)]
fn typed_cli_passes_native_bytes_to_command_literals() {
    use std::{ffi::OsString, os::unix::ffi::OsStringExt};

    let scratch = Scratch::new();
    let source = r#"use @vesper-std/fs::IoError;
use @vesper-std/process::{output, success};
use @vesper-std/script::OsStr;

fn original_byte(in bytes: ChunkSeq[u8]) -> bool {
    bytes.len() == 1 && bytes.try_get(0) == Option::Some(255)
}

fn main(in options: Config) -> i64 eff [Ffi[StdProcess]] {
    if !options.input.with_bytes(original_byte) { return 95; }
    handle Fail[IoError] in {
        let result = output(cmd"/usr/bin/printf '%s' {options.input}");
        if success(result.status) {
            match result.stdout.try_get(0) {
                Option::Some(byte) => if byte == 255 && result.stdout.len() == 1 { 0 } else { 99 },
                Option::None => 97,
            }
        } else {
            98
        }
    } with {
        return status => status,
        raise(error, resume) => 96,
    }
}

@cli
struct Config { input: OsStr }
"#;
    let script = scratch.script("native-args.ves", source);
    for tier in ["--aot", "--jit"] {
        assert_code(
            scratch
                .vesper()
                .args(["run", tier])
                .arg(&script)
                .arg("--")
                .arg(OsString::from_vec(vec![255]))
                .output()
                .unwrap(),
            0,
        );
    }
}

#[test]
#[cfg(unix)]
fn command_literals_preserve_argument_boundaries_and_splices() {
    let scratch = Scratch::new();
    let source = r#"use @vesper-std/process::{capture, release, spawn, stdio, stdout, stdout_stream, wait};
use @vesper-std/script::{OsStr, os_text};
fn main() -> i64 eff [Ffi[StdProcess]] {
    let value = ";two words|";
    let count: i64 = 7;
    let mut more = ChunkSeq::new[OsStr]();
    more.push(os_text(in "one two"));
    more.push(os_text(in "three"));
    let mut command = cmd"/usr/bin/printf '<%s>' {value} --label={value} *{more.as_slice()} '' {{tag}} {count}";
    stdio(inout command, stdout_stream(), capture());
    match spawn(sink command) {
        Result::Ok(child) => {
            let mut child = child;
            let _ = wait(inout child);
            let bytes = stdout(in child);
            release(sink child);
            match String::from_utf8(in bytes.as_slice()) {
                Option::Some(text) => {
                    if text == "<;two words|><--label=;two words|><one two><three><><{tag}><7>" {
                        0
                    } else {
                        1
                    }
                },
                Option::None => 2,
            }
        },
        Result::Err(_) => 3,
    }
}
"#;
    let script = scratch.script("argv.ves", source);
    for tier in ["--jit", "--aot"] {
        assert_code(
            scratch
                .vesper()
                .args(["run", tier])
                .arg(&script)
                .output()
                .unwrap(),
            0,
        );
    }
}

#[test]
fn borrowed_os_strings_accept_text_and_native_bytes() {
    let scratch = Scratch::new();
    let script = scratch.script(
        "os-view.ves",
        r#"fn byte_count(in path: OsStrView) -> u64 { path.len() }

fn from_text(in path: Str) -> u64 { byte_count(in path) }

fn main() -> u64 {
    let text = "hé";
    let mut raw = ChunkSeq::new[u8]();
    raw.push(255);
    let total = wrapping_add(byte_count(in text), from_text(in text));
    wrapping_add(total, byte_count(in raw.as_slice()))
}
"#,
    );
    assert_code(
        scratch.vesper().arg("check").arg(&script).output().unwrap(),
        0,
    );
    for tier in ["--aot", "--jit"] {
        assert_code(
            scratch
                .vesper()
                .args(["run", tier])
                .arg(&script)
                .output()
                .unwrap(),
            7,
        );
    }
    let escape = scratch.script(
        "escaping-os-view.ves",
        "fn escape(in path: OsStrView) -> Slice[u8] { path }\nfn main() -> i64 { 0 }\n",
    );
    let checked = scratch.vesper().arg("check").arg(escape).output().unwrap();
    assert!(!checked.status.success());
    assert!(String::from_utf8_lossy(&checked.stderr).contains("E1520"));
}

#[test]
#[cfg(target_os = "linux")]
fn process_pipelines_stream_and_clean_up_on_failure() {
    let scratch = Scratch::new();
    let headerless = scratch.script(
        "configured-pipeline.ves",
        r#"use @vesper-std/process::{command, run_checked};

fn main() -> i64 eff [Ffi[StdProcess]] {
    let first = command(in "/usr/bin/true");
    let next = command(in "/usr/bin/cat");
    match run_checked(first | next) {
        Result::Ok(_) => 0,
        Result::Err(_) => 1,
    }
}
"#,
    );
    assert_code(
        scratch
            .vesper()
            .arg("run")
            .arg(headerless)
            .output()
            .unwrap(),
        0,
    );
    let source = r#"use @vesper-std/process::{capture, pipe_append, pipeline, PipelineError, run_checked, run_checked_timeout, stdio, stdout_stream};

fn main() -> i64 eff [Ffi[StdProcess]] {
    if (1 | 2) != 3 { return 16; }
    let first = cmd"/usr/bin/head -c 262144 /dev/zero";
    let middle = cmd"/usr/bin/cat";
    let mut last = cmd"/usr/bin/wc -c";
    stdio(inout last, stdout_stream(), capture());
    match run_checked(first | middle | last) {
        Result::Ok(output) => match String::from_utf8(in output.stdout.as_slice()) {
            Option::Some(count) => { if count != "262144\n" { return 8; } },
            Option::None => return 9,
        },
        Result::Err(_) => return 10,
    }

    let fails = cmd"/usr/bin/false" | cmd"/usr/bin/sleep 30";
    match run_checked_timeout(sink fails, Option::Some(1000)) {
        Result::Err(PipelineError::PipelineStageFailed(stage, status)) => {
            if stage != 0 || status.code != 1 { return 11; }
        },
        _ => return 12,
    }

    let mut missing = pipeline(cmd"/vesper-no-such-pipeline-executable");
    pipe_append(inout missing, cmd"/usr/bin/sleep 30");
    match run_checked(sink missing) {
        Result::Err(PipelineError::PipelineSpawnFailed(stage, _)) => { if stage != 0 { return 13; } },
        _ => return 14,
    }

    let mut times_out = pipeline(cmd"/usr/bin/sleep 30");
    pipe_append(inout times_out, cmd"/usr/bin/cat");
    match run_checked_timeout(sink times_out, Option::Some(20)) {
        Result::Err(PipelineError::PipelineTimedOut) => 0,
        _ => 15,
    }
}
"#;
    let script = scratch.script("pipeline.ves", source);
    for tier in ["--aot", "--jit"] {
        assert_code(
            scratch
                .vesper()
                .args(["run", tier])
                .arg(&script)
                .output()
                .unwrap(),
            0,
        );
    }
}

#[test]
#[cfg(target_os = "linux")]
fn checked_pipelines_reap_their_stages_on_interrupt_and_termination() {
    use std::{
        os::unix::process::ExitStatusExt,
        thread,
        time::{Duration, Instant},
    };

    const STARTUP_TIMEOUT: Duration = Duration::from_secs(60);
    const CHECK_INTERVAL: Duration = Duration::from_millis(10);
    fn sleeping_stages(parent: u32) -> Vec<u32> {
        fs::read_dir("/proc")
            .unwrap()
            .filter_map(Result::ok)
            .filter_map(|process| {
                let pid = process.file_name().to_str()?.parse().ok()?;
                let stat = fs::read_to_string(process.path().join("stat")).ok()?;
                let (name, fields) = stat.rsplit_once(") ")?;
                let mut fields = fields.split_ascii_whitespace();
                let _state = fields.next()?;
                let owner: u32 = fields.next()?.parse().ok()?;
                (name.ends_with(" (sleep") && owner == parent).then_some(pid)
            })
            .collect()
    }

    let scratch = Scratch::new();
    let script = scratch.script(
        "interrupt-pipeline.ves",
        r#"use @vesper-std/process::run_checked;
fn main() -> i64 eff [Ffi[StdProcess]] {
    match run_checked(cmd"/usr/bin/sleep 30" | cmd"/usr/bin/sleep 30") {
        Result::Ok(_) => 0,
        Result::Err(_) => 1,
    }
}
"#,
    );
    for tier in ["--aot", "--jit"] {
        for signal in [libc::SIGINT, libc::SIGTERM] {
            let mut script_child = scratch
                .vesper()
                .args(["run", tier])
                .arg(&script)
                .spawn()
                .unwrap();
            let deadline = Instant::now() + STARTUP_TIMEOUT;
            let stages = loop {
                let stages = sleeping_stages(script_child.id());
                if stages.len() == 2 {
                    break stages;
                }
                assert_eq!(script_child.try_wait().unwrap(), None, "{tier}");
                if Instant::now() >= deadline {
                    let _ = script_child.kill();
                    let _ = script_child.wait();
                    panic!("{tier}: pipeline stages did not start");
                }
                thread::sleep(CHECK_INTERVAL);
            };
            // SAFETY: the child is still owned and unwaited, so its PID cannot be reused.
            assert_eq!(unsafe { libc::kill(script_child.id() as i32, signal) }, 0);
            let status = script_child.wait().unwrap();
            assert_eq!(status.signal(), Some(signal), "{tier}");
            for pid in stages {
                assert!(
                    !std::path::Path::new(&format!("/proc/{pid}")).exists(),
                    "{tier}"
                );
            }
        }
    }
}

#[test]
#[cfg(windows)]
fn windows_pipeline_passes_only_the_connected_streams() {
    let scratch = Scratch::new();
    let input = scratch.script("input with spaces.txt", "beta\r\nalpha\r\n");
    let source = r#"use @vesper-std/env::arg_bytes;
use @vesper-std/process::{capture, run_checked, stdio, stdout_stream};
use @vesper-std/script::os_bytes;

fn main() -> i64 eff [Ffi[StdEnv], Ffi[StdProcess]] {
    let path = match arg_bytes(1) {
        Option::Some(path) => os_bytes(in path.as_slice()),
        Option::None => return 1,
    };
    let first = cmd"findstr.exe . {path}";
    let mut sorter = cmd"sort.exe";
    stdio(inout sorter, stdout_stream(), capture());
    match run_checked(first | sorter) {
        Result::Ok(output) => match String::from_utf8(in output.stdout.as_slice()) {
            Option::Some(sorted) => {
                if sorted == "alpha\r\nbeta\r\n" || sorted == "alpha\nbeta\n" { 0 } else { 2 }
            },
            Option::None => 3,
        },
        Result::Err(error) => 4,
    }
}
"#;
    let script = scratch.script("windows-pipeline.ves", source);
    for tier in ["--aot", "--jit"] {
        assert_code(
            scratch
                .vesper()
                .args(["run", tier])
                .arg(&script)
                .arg("--")
                .arg(&input)
                .output()
                .unwrap(),
            0,
        );
    }
}

#[test]
fn malformed_command_literal_is_rejected_at_its_source_line() {
    let scratch = Scratch::new();
    let script = scratch.script(
        "bad-cmd.ves",
        &format!("{SHEBANG}\nfn main() -> i64 {{ let _ = cmd\"tool *{{args}}suffix\"; 0 }}\n"),
    );
    let output = scratch.vesper().arg(&script).output().unwrap();
    assert!(!output.status.success());
    let diagnostic = String::from_utf8_lossy(&output.stderr);
    assert!(diagnostic.contains("E0116"), "{diagnostic}");
    assert!(diagnostic.contains("bad-cmd.ves:2:"), "{diagnostic}");
}

#[test]
#[cfg(unix)]
fn direct_launch_reuses_aot_artifact_after_line_ending_and_shebang_changes() {
    let scratch = Scratch::new();
    let main = "fn main() -> i64 { 7 }";
    let script = scratch.script("extensionless", &format!("{SHEBANG}\n{main}\n"));
    assert_code(scratch.vesper().arg(&script).output().unwrap(), 7);
    let derivations = scratch.0.join("cache/cas/derivations");
    let initial = fs::read_dir(&derivations).unwrap().count();
    assert!(initial > 0);
    fs::write(&script, format!("\u{feff}#!vesper\r\n{main}\r\n")).unwrap();
    assert_code(scratch.vesper().arg(&script).output().unwrap(), 7);
    assert_eq!(fs::read_dir(derivations).unwrap().count(), initial);
}
