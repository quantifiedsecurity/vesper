//! `vesper build --lib` (#878): the CLI writes the object and interface, and
//! refuses flags it does not apply to libraries instead of ignoring them.
mod support;

use serde_json::Value;

fn symbols(interface: &Value) -> Vec<&str> {
    interface["functions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|function| function["symbol"].as_str().unwrap())
        .collect()
}

fn scratch(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("vesper-lib-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("t.ves"), "pub fn one() -> i64 {\n    1\n}\n").unwrap();
    dir
}

fn build(dir: &std::path::Path, extra: &[&str]) -> std::process::Output {
    support::vesper()
        .args(["build", "--lib"])
        .arg(dir.join("t.ves"))
        .arg("-o")
        .arg(dir.join("t.o"))
        .args(extra)
        .output()
        .unwrap()
}

#[test]
fn library_build_writes_object_and_interface() {
    let dir = scratch("ok");
    let interface = dir.join("t.json");
    let out = build(&dir, &["--interface", interface.to_str().unwrap()]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let object = std::fs::read(dir.join("t.o")).unwrap();
    assert!(object.windows(12).any(|w| w == b"vesper_t_one"));
    let json: Value = serde_json::from_slice(&std::fs::read(&interface).unwrap()).unwrap();
    assert_eq!(symbols(&json), ["vesper_t_one"]);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn wide_fields_and_optional_payloads_use_two_word_cells() {
    const TARGET: &str = "x86_64-unknown-linux-gnu";
    const SOURCE: &str =
        include_str!("../../../tests/fixtures/lean_extract/wide_mirror/src/lib.ves");
    const MANIFEST: &str =
        include_str!("../../../tests/fixtures/lean_extract/wide_mirror/Loom.toml");
    let dir = scratch("wide-mirrors");
    let package = dir.join("wide");
    std::fs::create_dir_all(package.join("src")).unwrap();
    std::fs::write(package.join("src/lib.ves"), SOURCE).unwrap();
    std::fs::write(package.join("Loom.toml"), MANIFEST).unwrap();
    let interface = dir.join("wide.json");
    let binding = dir.join("wide.rs");
    let out = support::fixture_command(&dir)
        .args(["build", "--lib", "--lib-name", "wide", "--target", TARGET])
        .arg(&package)
        .arg("--interface")
        .arg(&interface)
        .arg("--rust-binding")
        .arg(&binding)
        .arg("-o")
        .arg(dir.join("wide.o"))
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let json: Value = serde_json::from_slice(&std::fs::read(interface).unwrap()).unwrap();
    let record = &json["types"]["Wide"];
    assert_eq!(record["words"], 5);
    let fields = record["variants"][0]["fields"].as_array().unwrap();
    let offsets: Vec<_> = fields
        .iter()
        .map(|field| field["offset"].as_u64().unwrap())
        .collect();
    assert_eq!(offsets, [0, 2, 3]);
    let text = std::fs::read_to_string(binding).unwrap();
    for cell in [
        "pub a: vesper_port_abi::Words<i128, 2>",
        "pub b: vesper_port_abi::Word<u8>",
        "pub c: vesper_port_abi::Words<u128, 2>",
        "OptionMirror<vesper_port_abi::Words<i128, 2>>",
    ] {
        assert!(text.contains(cell), "missing {cell} in {text}");
    }
    assert!(!text.contains("Word<i128>") && !text.contains("Word<u128>"));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn verifier_tee_and_codegen_flags_are_refused() {
    let dir = scratch("flags");
    for flag in [
        &["--verify=stack"][..],
        &["--tee"],
        &["--codegen", "verified"],
    ] {
        let out = build(&dir, flag);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(!out.status.success(), "{flag:?} was accepted");
        assert!(
            stderr.contains("do not apply to build --lib"),
            "{flag:?}: {stderr}"
        );
    }
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn instance_flag_exports_a_generic_at_a_stable_symbol() {
    let dir = scratch("instance");
    std::fs::write(
        dir.join("t.ves"),
        "pub fn pick[T: mod copy](a: T, b: T, first: bool) -> T {\n    if first { a } else { b }\n}\n",
    )
    .unwrap();
    let interface = dir.join("t.json");
    let out = build(
        &dir,
        &[
            "--instance",
            "pick[u64]",
            "--instance",
            "pick_byte = pick[u8]",
            "--interface",
            interface.to_str().unwrap(),
        ],
    );
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let json: Value = serde_json::from_slice(&std::fs::read(&interface).unwrap()).unwrap();
    let exported = symbols(&json);
    assert!(exported.contains(&"vesper_t_pick__u64"));
    assert!(exported.contains(&"vesper_t_pick_byte"));
    assert_eq!(json["abi"], "vesper.native.export-abi/2");
    // Without an instance the generic is refused by name.
    let refused = build(&dir, &[]);
    assert!(!refused.status.success());
    assert!(
        String::from_utf8_lossy(&refused.stderr).contains("cannot export generic function 'pick'"),
        "{}",
        String::from_utf8_lossy(&refused.stderr)
    );
    std::fs::remove_dir_all(&dir).ok();
}

/// `@export` directives of a dependency apply to the dependency's own
/// names, not to the root library being built (review of #921).
#[test]
fn package_builds_read_directives_from_the_root_module_only() {
    let dir = std::env::temp_dir().join(format!("vesper-lib-pkg-{}", std::process::id()));
    let write = |path: &str, text: &str| {
        let path = dir.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    write(
        "app/Loom.toml",
        "[package]\nname = \"@demo/app\"\nversion = \"0.1.0\"\nedition = \"2026\"\n\n[dependencies]\n\"@demo/dep\" = { version = \"^0.1\", path = \"../dep\" }\n",
    );
    write(
        "app/src/lib.ves",
        "use @demo/dep::twice;\n\npub fn four() -> u64 {\n    twice(2)\n}\n",
    );
    write(
        "dep/Loom.toml",
        "[package]\nname = \"@demo/dep\"\nversion = \"0.1.0\"\nedition = \"2026\"\n",
    );
    write(
        "dep/src/lib.ves",
        "// @export instance id[u64]\npub fn id[T](sink x: T) -> T {\n    x\n}\n\npub fn twice(x: u64) -> u64 {\n    wrapping_add(x, x)\n}\n",
    );
    let interface = dir.join("app.json");
    let out = support::vesper()
        .args(["build", "--lib", "--lib-name", "app"])
        .arg(dir.join("app"))
        .arg("-o")
        .arg(dir.join("app.o"))
        .arg("--interface")
        .arg(&interface)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let json: Value = serde_json::from_slice(&std::fs::read(&interface).unwrap()).unwrap();
    assert_eq!(symbols(&json), ["vesper_app_four"]);
    std::fs::remove_dir_all(&dir).ok();
}

/// Builds the package at `dir` as library `name` and returns the output and
/// the interface text (empty when the build failed).
fn build_package(dir: &std::path::Path, name: &str) -> (std::process::Output, String) {
    let interface = dir.join(format!("{name}.json"));
    let out = support::vesper()
        .args(["build", "--lib", "--lib-name", name])
        .arg(dir)
        .arg("-o")
        .arg(dir.join(format!("{name}.o")))
        .arg("--interface")
        .arg(&interface)
        .output()
        .unwrap();
    let json = std::fs::read_to_string(&interface).unwrap_or_default();
    (out, json)
}

fn ordered_package(tag: &str, lib: &str, a: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("vesper-lib-order-{tag}-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("Loom.toml"),
        "[package]\nname = \"@demo/order\"\nversion = \"0.1.0\"\nedition = \"2026\"\n",
    )
    .unwrap();
    std::fs::write(dir.join("src/lib.ves"), lib).unwrap();
    // `a.ves` sorts before `lib.ves`, so it is file 0 of the package.
    std::fs::write(dir.join("src/a.ves"), a).unwrap();
    dir
}

const ORDER_LIB: &str = "pub copy struct P {\n    a: u64,\n    b: u64\n}\n\npub fn get(in p: P) -> u64 {\n    p.a ^ p.b\n}\n";
const ORDER_A: &str = "fn helper() -> u64 {\n    1\n}\n";

/// `// @export abi 3` in `lib.ves` applies even when another file sorts
/// first (#991: it was read from file 0 and silently ignored).
#[test]
fn the_abi_directive_is_read_from_lib_ves_when_another_file_sorts_first() {
    let dir = ordered_package("root", &format!("// @export abi 3\n{ORDER_LIB}"), ORDER_A);
    let (out, json) = build_package(&dir, "order");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{stderr}");
    assert_eq!(
        serde_json::from_str::<Value>(&json).unwrap()["abi"],
        "vesper.native.export-abi/3"
    );
    assert!(!stderr.contains("warning"), "{stderr}");
    std::fs::remove_dir_all(&dir).ok();
}

/// The directive in another file of the package still applies, as it did
/// for the ports that moved it to file 0, but with a warning.
#[test]
fn the_abi_directive_outside_lib_ves_applies_with_a_warning() {
    let dir = ordered_package("moved", ORDER_LIB, &format!("// @export abi 3\n{ORDER_A}"));
    let (out, json) = build_package(&dir, "order");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{stderr}");
    assert_eq!(
        serde_json::from_str::<Value>(&json).unwrap()["abi"],
        "vesper.native.export-abi/3"
    );
    assert!(
        stderr.contains("warning:") && stderr.contains("belongs in the root module"),
        "{stderr}"
    );
    std::fs::remove_dir_all(&dir).ok();
}

/// A port that names the ABI in every file (the serde port does) still
/// builds: the root module's directive is the one read, and the copies in
/// other files only warn instead of naming the ABI twice.
#[test]
fn the_abi_directive_in_every_file_is_read_once() {
    let dir = ordered_package(
        "every",
        &format!("// @export abi 3\n{ORDER_LIB}"),
        &format!("// @export abi 3\n{ORDER_A}"),
    );
    let (out, json) = build_package(&dir, "order");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{stderr}");
    assert_eq!(
        serde_json::from_str::<Value>(&json).unwrap()["abi"],
        "vesper.native.export-abi/3"
    );
    assert!(!stderr.contains("named twice"), "{stderr}");
    std::fs::remove_dir_all(&dir).ok();
}

/// `instance` and `vsys` directives name items, so outside the root module
/// they are an error instead of being ignored.
#[test]
fn item_directives_outside_lib_ves_are_refused() {
    let dir = ordered_package(
        "instance",
        ORDER_LIB,
        &format!("// @export instance get_u64 = get[u64]\n{ORDER_A}"),
    );
    let (out, _) = build_package(&dir, "order");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "{stderr}");
    assert!(stderr.contains("is outside the root module"), "{stderr}");
    std::fs::remove_dir_all(&dir).ok();
}
