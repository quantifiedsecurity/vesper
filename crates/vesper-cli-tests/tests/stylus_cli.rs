//! Actual macro/partial-buffer formatting, atomic CLI and current stdio edits.
mod support;
use std::{
    fs,
    io::Read,
    path::PathBuf,
    process::{Command, Output, Stdio},
    sync::atomic::{AtomicU64, Ordering},
    thread,
    time::{Duration, Instant},
};
const RECOVERY: &str = include_str!("../../../tests/fixtures/stylus/recovery.ves");
fn binary() -> PathBuf {
    let path = std::env::var_os("VESPER_STYLUS_BINARY")
        .map(PathBuf::from)
        .unwrap_or_else(support::vesper_path);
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
            panic!("Stylus CLI timed out");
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
    fn new(source: &[u8]) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "vesper-stylus-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).unwrap();
        let path = dir.join("source.ves");
        fs::write(&path, source).unwrap();
        Self { dir, path }
    }
    fn fmt(&self, flags: &[&str]) -> Output {
        output(
            support::command(&binary())
                .arg("fmt")
                .arg(&self.path)
                .args(flags),
        )
    }
    fn unchanged(&self, source: &[u8]) {
        assert_eq!(fs::read(&self.path).unwrap(), source);
        assert_eq!(fs::read_dir(&self.dir).unwrap().count(), 1);
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}
#[test]
fn malformed_unsupported_and_resource_failures_leave_inputs_unchanged() {
    for source in [
        b"fn main(){/* unclosed".as_slice(),
        b"fn main(){\xff}",
        b"macro m($x:ty)->expr{quote{$x}} fn main(){m!(i64)}",
        b"macro m($x:expr)->expr{quote{$x}} fn main(){m!(m!(42))}",
    ] {
        let f = Fixture::new(source);
        assert!(!f.fmt(&["--json"]).status.success());
        f.unchanged(source);
    }
    let large = vec![b' '; 256 * 1024 + 1];
    let f = Fixture::new(&large);
    for flags in [&["--json"][..], &["--recovery", "--json"][..]] {
        assert!(!f.fmt(flags).status.success());
        f.unchanged(&large);
    }
    let f = Fixture::new(b"fn main(){42}");
    assert!(!f.fmt(&["--unknown"]).status.success());
    f.unchanged(b"fn main(){42}");
    assert!(
        !output(
            support::command(&binary())
                .arg("fmt")
                .arg(&f.dir)
                .arg("--recovery")
                .arg("--check")
        )
        .status
        .success()
    );
    f.unchanged(b"fn main(){42}");
}
#[cfg(unix)]
#[test]
fn recovery_symlink_input_preserves_link_and_target() {
    use std::os::unix::fs::symlink;
    let f = Fixture::new(RECOVERY.as_bytes());
    let target = f.dir.join("target.ves");
    fs::rename(&f.path, &target).unwrap();
    symlink(&target, &f.path).unwrap();
    assert!(!f.fmt(&["--recovery", "--json"]).status.success());
    assert!(
        fs::symlink_metadata(&f.path)
            .unwrap()
            .file_type()
            .is_symlink()
    );
    assert_eq!(fs::read(target).unwrap(), RECOVERY.as_bytes());
}
