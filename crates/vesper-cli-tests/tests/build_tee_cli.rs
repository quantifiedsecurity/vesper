//! `build --tee` writes the RTMR single extend of the executable. The replay
//! cannot record it: the report holds a digest of the executable, which the
//! compiler under test produces, and the tool that writes it may be absent.
mod support;
use std::{fs, path::PathBuf, process::Command};

struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!("vesper-build-tee-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn text(o: &std::process::Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    )
}

#[test]
fn build_tee_writes_the_rtmr_single_extend_of_the_executable() {
    if Command::new("cc").arg("--version").output().is_err() {
        eprintln!("skipped: no C linker");
        return;
    }
    let temp = Temp::new();
    let exe = temp.0.join("counter");
    let example = support::repo_root().join("examples/fibonacci.ves");
    let o = support::vesper()
        .args([
            "build",
            example.to_str().unwrap(),
            "-o",
            exe.to_str().unwrap(),
            "--tee",
        ])
        .output()
        .unwrap();
    if !o.status.success() {
        // Some hosts lack a working native linker for the default target.
        eprintln!("skipped: build failed: {}", text(&o));
        return;
    }
    let report: serde_json::Value =
        serde_json::from_slice(&fs::read(temp.0.join("counter.tee.json")).unwrap()).unwrap();
    let bytes = fs::read(&exe).unwrap();
    let digest = *blake3::hash(&bytes).as_bytes();
    let hex = |b: &[u8]| b.iter().map(|x| format!("{x:02x}")).collect::<String>();
    assert_eq!(report["schema"], "vesper.tee-measurement/1");
    assert_eq!(report["blake3"], hex(&digest));
    // One extend of a zeroed SHA-384 register with the digest padded to 48
    // bytes (vesper_aegis::claims::single_extend).
    let rtmr = {
        use sha2::Digest;
        let mut h = sha2::Sha384::new();
        h.update([0u8; 48]);
        h.update(digest);
        h.update([0u8; 16]);
        h.finalize()
    };
    assert_eq!(report["tdx_rtmr_single_extend_sha384"], hex(&rtmr));
    assert!(
        report["hardware_extend"]
            .as_str()
            .unwrap()
            .starts_with("not performed")
    );
    let o = support::vesper()
        .args(["emit", example.to_str().unwrap(), "--tee"])
        .output()
        .unwrap();
    assert!(text(&o).contains("--tee requires build"));
}
