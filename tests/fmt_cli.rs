#[path = "../src/fmt_commands.rs"]
mod fmt_commands;
use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
};
struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "vesper-fmt-test-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
    fn file(&self) -> PathBuf {
        self.0.join("source.ves")
    }
    fn write(&self, source: &[u8]) {
        fs::write(self.file(), source).unwrap();
    }
    fn run(&self, flags: &[&str]) -> bool {
        let mut args = vec![self.file().to_string_lossy().into_owned()];
        args.extend(flags.iter().map(|s| s.to_string()));
        invoke(args)
    }
    fn unchanged(&self, source: &[u8]) {
        assert_eq!(fs::read(self.file()).unwrap(), source);
        assert_eq!(fs::read_dir(&self.0).unwrap().count(), 1);
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn invoke(args: Vec<String>) -> bool {
    if let Some(binary) = option_env!("CARGO_BIN_EXE_vesper") {
        std::process::Command::new(binary)
            .arg("fmt")
            .args(args)
            .output()
            .unwrap()
            .status
            .success()
    } else {
        // Standalone leaf validation exercises the identical source adapter.
        // Root integration runs these same cases against the actual binary.
        fmt_commands::run(args).is_ok()
    }
}
#[test]
fn strong_update_formatting_preserves_comments() {
    let fixture = Fixture::new();
    fixture.write(b"fn update(inout value:u64/*before*/~>/*after*/u8){}");
    assert!(fixture.run(&[]));
    let formatted = fs::read_to_string(fixture.file()).unwrap();
    assert!(
        formatted.contains("u64 /*before*/ ~> /*after*/ u8"),
        "{formatted}"
    );
    assert!(fixture.run(&["--check"]));
    fixture.unchanged(formatted.as_bytes());
}

#[test]
fn check_is_read_only_then_format_is_atomic_and_idempotent() {
    let f = Fixture::new();
    let source = b"fn main( )->u64{let x=1;x}";
    f.write(source);
    assert!(!f.run(&["--check", "--json"]));
    f.unchanged(source);
    assert!(f.run(&["--json"]));
    let formatted = fs::read(f.file()).unwrap();
    assert_ne!(formatted, source);
    assert!(f.run(&["--check"]));
    f.unchanged(&formatted);
    assert!(f.run(&[]));
    f.unchanged(&formatted);
}
#[test]
fn syntax_utf8_and_macro_failures_make_no_writes() {
    let f = Fixture::new();
    for source in [
        b"fn main(){let x=".as_slice(),
        b"fn main(){m!{  token /* raw */  }}",
        b"fn main(){\xff}",
        b"/* unclosed",
    ] {
        f.write(source);
        assert!(!f.run(&["--json"]));
        f.unchanged(source);
    }
    let deep = format!("fn main(){{{}true}}", "!".repeat(200));
    f.write(deep.as_bytes());
    assert!(!f.run(&[]));
    f.unchanged(deep.as_bytes());
}
/// The CLI has no size limit of its own (#5718): a source above the old
/// 256 KiB cap formats, and formats again to the same bytes.
#[test]
fn input_above_256_kib_formats() {
    const OLD_CAP: usize = 256 * 1024;
    let f = Fixture::new();
    let source = format!(
        "const BLOB: Str = \"{}\";\nfn main( )->u64{{1}}",
        "x".repeat(OLD_CAP + 1)
    );
    f.write(source.as_bytes());
    assert!(f.run(&[]));
    let formatted = fs::read(f.file()).unwrap();
    assert!(formatted.len() > OLD_CAP);
    assert_ne!(formatted, source.as_bytes());
    assert!(f.run(&["--check"]));
    assert_eq!(fs::read(f.file()).unwrap(), formatted);
}
#[test]
fn options_and_missing_files_fail() {
    // A bare `vesper fmt` formats the working directory, so it is only run
    // against the actual binary inside a disposable fixture directory.
    assert!(!invoke(vec!["--bad".into()]));
    assert!(!invoke(vec!["first".into(), "second".into()]));
    let f = Fixture::new();
    assert!(!f.run(&[]));
    assert!(invoke(vec!["--help".into()]));
    assert!(!invoke(vec!["--".into(), "--help".into()]));
    // A directory argument is walked; this one only holds a missing file.
    assert!(invoke(vec![f.0.to_string_lossy().into_owned()]));
}
#[test]
fn bare_fmt_checks_and_formats_the_working_directory() {
    let Some(binary) = option_env!("CARGO_BIN_EXE_vesper") else {
        return;
    };
    let f = Fixture::new();
    fs::create_dir(f.0.join("src")).unwrap();
    fs::write(f.0.join("src/a.ves"), "fn main( )->u64{1}").unwrap();
    fs::write(f.0.join("b.ves"), "fn main() -> u64 {\n    2\n}\n").unwrap();
    let run = |args: &[&str]| {
        std::process::Command::new(binary)
            .arg("fmt")
            .args(args)
            .current_dir(&f.0)
            .output()
            .unwrap()
    };
    let check = run(&["--check", "--json"]);
    assert!(!check.status.success());
    let report: serde_json::Value = serde_json::from_slice(&check.stdout).unwrap();
    assert_eq!(report["status"], "needs_format");
    assert_eq!(report["file_count"], 2);
    assert_eq!(report["needs_format"], 1);
    assert_eq!(
        fs::read_to_string(f.0.join("src/a.ves")).unwrap(),
        "fn main( )->u64{1}"
    );
    assert!(run(&[]).status.success());
    assert_eq!(
        fs::read_to_string(f.0.join("src/a.ves")).unwrap(),
        "fn main() -> u64 {\n    1\n}\n"
    );
    let clean = run(&["--check"]);
    assert!(
        clean.status.success(),
        "{}",
        String::from_utf8_lossy(&clean.stdout)
    );
}
#[cfg(unix)]
#[test]
fn symlink_input_never_changes_link_or_target() {
    use std::os::unix::fs::symlink;
    let f = Fixture::new();
    let target = f.0.join("target.ves");
    let source = b"fn main(){1}";
    fs::write(&target, source).unwrap();
    symlink(&target, f.file()).unwrap();
    assert!(!f.run(&[]));
    assert!(
        fs::symlink_metadata(f.file())
            .unwrap()
            .file_type()
            .is_symlink()
    );
    assert_eq!(fs::read(target).unwrap(), source);
    assert_eq!(fs::read_dir(&f.0).unwrap().count(), 2);
}
#[cfg(unix)]
#[test]
fn replacement_preserves_unix_permissions() {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    let f = Fixture::new();
    f.write(b"fn main(){1}");
    fs::set_permissions(f.file(), fs::Permissions::from_mode(0o640)).unwrap();
    assert!(f.run(&[]));
    assert_eq!(fs::metadata(f.file()).unwrap().mode() & 0o777, 0o640);
}

#[test]
fn sugar_source_formats_in_place_and_malformed_sugar_is_read_only() {
    let f = Fixture::new();
    let source = b"fn f(){let b=hex\"de ad\";let r=frame |> parse(_, in cfg);r}";
    f.write(source);
    assert!(!f.run(&["--check"]));
    f.unchanged(source);
    assert!(f.run(&[]));
    let canonical = fs::read_to_string(f.file()).unwrap();
    assert!(canonical.contains("hex\"de ad\""), "{canonical}");
    assert!(
        canonical.contains("frame |> parse(_, in cfg)"),
        "{canonical}"
    );
    assert!(f.run(&["--check"]));
    f.unchanged(canonical.as_bytes());

    let malformed = b"sugar invalid:expr {rule(bad $x:wrong)=>{x}}";
    f.write(malformed);
    assert!(!f.run(&[]));
    f.unchanged(malformed);
}
