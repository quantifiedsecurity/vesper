//! Real source parser/typed-host/resolved-lowering/checker/authority CLI pipeline.
use serde_json::Value;
use std::{
    fs,
    io::Read,
    path::PathBuf,
    process::{Command, Output, Stdio},
    sync::atomic::{AtomicU64, Ordering},
    thread,
    time::{Duration, Instant},
};
fn binary() -> PathBuf {
    let path = std::env::var_os("VESPER_SOURCE_MACROS_BINARY")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_BIN_EXE_vesper")));
    let exe = PathBuf::from(format!("{}.exe", path.display()));
    if exe.is_file() { exe } else { path }
}
fn output(command: &mut Command) -> Output {
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdout = child.stdout.take().unwrap();
    let reader = thread::spawn(move || {
        let mut bytes = Vec::new();
        stdout
            .by_ref()
            .take(2 * 1024 * 1024 + 1)
            .read_to_end(&mut bytes)
            .unwrap();
        bytes
    });
    let mut stderr = child.stderr.take().unwrap();
    let errors = thread::spawn(move || {
        let mut bytes = Vec::new();
        stderr
            .by_ref()
            .take(2 * 1024 * 1024 + 1)
            .read_to_end(&mut bytes)
            .unwrap();
        bytes
    });
    let started = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        if started.elapsed() > Duration::from_secs(45) {
            child.kill().unwrap();
            child.wait().unwrap();
            panic!("source macro CLI timed out");
        }
        thread::sleep(Duration::from_millis(10));
    };
    let stdout = reader.join().unwrap();
    let stderr = errors.join().unwrap();
    assert!(stdout.len() <= 2 * 1024 * 1024 && stderr.len() <= 2 * 1024 * 1024);
    Output {
        status,
        stdout,
        stderr,
    }
}
struct Fixture {
    dir: PathBuf,
    path: PathBuf,
}
impl Fixture {
    fn new(source: &str) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "vesper-source-macros-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).unwrap();
        let path = dir.join("original.ves");
        fs::write(&path, source.as_bytes()).unwrap();
        Self { dir, path }
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

#[test]
fn forge_migrates_legacy_expression_macro_source() {
    let source =
        "macro twice(/* slot */ $x: expr) -> expr { quote { wrapping_add(/* body */ $x, $x) } }
fn main() -> u64 { twice!(21) }";
    let original = Fixture::new(source);
    let migrated = output(
        Command::new(binary())
            .args(["forge", "migrate"])
            .arg(&original.path),
    );
    assert!(
        migrated.status.success(),
        "{}",
        String::from_utf8_lossy(&migrated.stderr)
    );
    let text = String::from_utf8(migrated.stdout).unwrap();
    assert!(text.contains("sugar twice: call"));
    assert!(text.contains("$x:expr_syntax"));
    assert!(text.contains("/* slot */"));
    assert!(text.contains("/* body */"));
    let file = Fixture::new(&text);
    let result = output(Command::new(binary()).arg("run").arg(&file.path));
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert_eq!(String::from_utf8(result.stdout).unwrap().trim(), "42");
}

#[test]
fn forge_migrates_consuming_macro_argument_places() {
    let source = r#"
linear struct Ticket {}
macro keep($x:expr) -> expr { quote { $x } }
fn transfer(sink ticket: Ticket) -> Ticket { keep!((/* ownership */ ticket)) }
fn finish(sink ticket: Ticket) -> u64 { let Ticket {} = ticket; 40 }
fn read(n: u64) -> u64 { keep!(n) }
fn main() -> u64 { wrapping_add(finish(transfer(Ticket {})), read(2)) }
"#;
    let original = Fixture::new(source);
    let migrated = output(
        Command::new(binary())
            .args(["forge", "migrate"])
            .arg(&original.path),
    );
    assert!(
        migrated.status.success(),
        "{}",
        String::from_utf8_lossy(&migrated.stderr)
    );
    let text = String::from_utf8(migrated.stdout).unwrap();
    assert!(text.contains("rule (keep!(sink $x:place))"));
    assert!(text.contains("keep!(sink (/* ownership */ ticket))"));
    assert!(text.contains("keep!(n)"));
    let fixture = Fixture::new(&text);
    let evaluated = output(Command::new(binary()).arg("run").arg(&fixture.path));
    assert!(
        evaluated.status.success(),
        "{}",
        String::from_utf8_lossy(&evaluated.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&evaluated.stdout).trim(), "42");
}

#[test]
fn forge_migrates_legacy_macros_in_mixed_sugar_source() {
    use std::fmt::Write;

    // Each declaration has two backticks, so the core lexer would exhaust
    // its 128-diagnostic budget before reaching the legacy call.
    let mut source = String::new();
    for index in 0..65 {
        let operator = format!(".{index:07b}").replace('0', "+").replace('1', "-");
        writeln!(
            source,
            "sugar op_{index}: infix(`{operator}`, additive, left) {{ rule ($a:expr {operator} $b:expr) => {{ $b }} }}"
        )
        .unwrap();
    }
    source.push_str(
        r#"
sugar twice: call { rule (twice!($x:expr_syntax)) => { wrapping_add($x, $x) } }
macro keep($x:expr) -> expr { quote { $x } }
fn main() -> u64 { keep!(twice!(21)) }
"#,
    );
    let fixture = Fixture::new(&source);
    let rejected = output(Command::new(binary()).arg("check").arg(&fixture.path));
    assert!(!rejected.status.success());
    let diagnostic = String::from_utf8_lossy(&rejected.stderr);
    assert!(diagnostic.contains("E0145"), "{diagnostic}");
    assert!(diagnostic.contains("vesper forge migrate"), "{diagnostic}");
    let migrated = output(
        Command::new(binary())
            .args(["forge", "migrate"])
            .arg(&fixture.path),
    );
    assert!(
        migrated.status.success(),
        "{}",
        String::from_utf8_lossy(&migrated.stderr)
    );
    let migrated = String::from_utf8(migrated.stdout).unwrap();
    assert!(migrated.contains("sugar op_64: infix"));
    assert!(migrated.contains("sugar twice: call"));
    assert!(migrated.contains("sugar keep: call"));
    assert!(migrated.contains("keep!(twice!(21))"));
    let fixture = Fixture::new(&migrated);
    let evaluated = output(Command::new(binary()).arg("run").arg(&fixture.path));
    assert!(
        evaluated.status.success(),
        "{}",
        String::from_utf8_lossy(&evaluated.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&evaluated.stdout).trim(), "42");
}

#[test]
fn source_sugar_runs_and_builds_through_the_normal_compiler() {
    let source = "sugar take_right: infix(`.+`, additive, left) { rule ($a:expr .+ $b:expr) => { $b } }\nfn main() -> i64 { 1 .+ 42 }";
    let snapshot =
        vesper::forge_frontend::check_compiler_source(source, Default::default()).unwrap();
    assert!(snapshot.world().functions.contains_key("main"));
    assert!(!snapshot.source().contains("sugar take_right"));
    assert!(vesper::tooling::frontend::check_source(source, Default::default()).is_err());
    let fixture = Fixture::new(source);
    let checked = output(
        Command::new(binary())
            .arg("check")
            .arg(&fixture.path)
            .arg("--json"),
    );
    assert!(
        checked.status.success(),
        "{}",
        String::from_utf8_lossy(&checked.stderr)
    );
    let evaluated = output(Command::new(binary()).arg("run").arg(&fixture.path));
    assert!(
        evaluated.status.success(),
        "{}",
        String::from_utf8_lossy(&evaluated.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&evaluated.stdout).trim(), "42");

    let object = fixture.dir.join("main.wasm");
    let built = output(
        Command::new(binary())
            .args(["build", "--target", "wasm32-wasip2"])
            .arg(&fixture.path)
            .arg("-o")
            .arg(&object),
    );
    assert!(
        built.status.success(),
        "{}",
        String::from_utf8_lossy(&built.stderr)
    );
    assert!(fs::read(object).unwrap().starts_with(b"\0asm"));

    let bad = Fixture::new(&source.replace("1 .+ 42", "1 .+ true"));
    let rejected = output(
        Command::new(binary())
            .arg("check")
            .arg(&bad.path)
            .arg("--json"),
    );
    assert!(!rejected.status.success());
    let diagnostics: Vec<Value> = serde_json::from_slice(&rejected.stdout).unwrap();
    assert!(
        diagnostics
            .iter()
            .any(|d| d["code"].as_str().is_some_and(|c| c.starts_with("E02"))),
        "{diagnostics:?}"
    );
}
