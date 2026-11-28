//! P3b gaps lane 8 (#1093): a library package exports submodule items
//! through `pub use` in its root module (Flux gap 2), names `.vsys`
//! libraries from every module (Kinetic gap 5), and reports the errors of
//! a `.vsys` package build at their own file and line.
mod support;
use std::{path::PathBuf, process::Command};

fn cli() -> Command {
    support::vesper()
}

fn package(tag: &str, files: &[(&str, &str)]) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "vesper-submodule-exports-{tag}-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    for (path, text) in files {
        let path = dir.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    dir
}

const MANIFEST: &str = "[package]\nname = \"@demo/exp\"\nversion = \"0.1.0\"\nedition = \"2026\"\ncapability_ceiling = []\n";

const VSYS: &str = "// @export vsys direct
// | sys library Libm (
// |     target = \"@TARGET@\", abi = \"@ABI@\",
// |     link = \"static\", name = \"demo_libm\",
// |     artifact = \"blake3:0000000000000000000000000000000000000000000000000000000000000000\"
// | ) {
// |     fn demo_expf(bits: u32) -> ForeignVal[u32];
// | }
pub use self::fastmath::fexp;
pub fn exp_bits(b: u32) -> u32 eff [Ffi[Libm]] { self::fastmath::fexp(b) }
";

#[test]
fn a_submodule_names_a_vsys_library_without_an_import() {
    let dir = package(
        "vsys",
        &[
            ("Loom.toml", MANIFEST),
            ("src/lib.ves", VSYS),
            (
                "src/fastmath.ves",
                "pub fn fexp(b: u32) -> u32 eff [Ffi[Libm]] { Libm::demo_expf(b) }\n",
            ),
        ],
    );
    let object = dir.join("exp.o");
    let interface = dir.join("exp.json");
    let o = cli()
        .arg("build")
        .arg("--lib")
        .arg(&dir)
        .arg("-o")
        .arg(&object)
        .arg("--interface")
        .arg(&interface)
        .output()
        .unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let json = std::fs::read_to_string(&interface).unwrap();
    assert!(
        json.contains("\"fexp\"") && json.contains("\"exp_bits\""),
        "{json}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_vsys_package_build_reports_errors_at_their_file_and_line() {
    let dir = package(
        "vsys-error",
        &[
            ("Loom.toml", MANIFEST),
            ("src/lib.ves", VSYS),
            (
                "src/fastmath.ves",
                "pub fn fexp(b: u32) -> u32 eff [Ffi[Libm]] {\n    let x: u64 = Libm::demo_expf(b);\n    b\n}\n",
            ),
        ],
    );
    let o = cli()
        .arg("build")
        .arg("--lib")
        .arg("--json")
        .arg(&dir)
        .arg("-o")
        .arg(dir.join("exp.o"))
        .output()
        .unwrap();
    assert!(!o.status.success());
    let stdout = String::from_utf8_lossy(&o.stdout);
    let value: serde_json::Value = serde_json::from_str(stdout.lines().next().unwrap_or("[]"))
        .unwrap_or_else(|e| panic!("{e}: {stdout} {}", String::from_utf8_lossy(&o.stderr)));
    let first = &value[0];
    assert!(
        first["file"]
            .as_str()
            .unwrap()
            .ends_with("src/fastmath.ves"),
        "{stdout}"
    );
    let text = std::fs::read_to_string(dir.join("src/fastmath.ves")).unwrap();
    let start = first["span"]["start"].as_u64().unwrap() as usize;
    assert_eq!(&text[start..start + 4], "Libm", "{stdout}");
    let _ = std::fs::remove_dir_all(&dir);
}
