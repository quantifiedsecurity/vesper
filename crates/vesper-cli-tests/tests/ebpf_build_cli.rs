//! The compiler eBPF target from the command line (§27, §7; lane 26,
//! #349): `vesper build --target bpf` writes an object `vesper ebpf check`
//! accepts, and an out-of-subset source fails with its rule id.
mod support;

const PRELUDE: &str = "copy enum XdpAction { Aborted, Drop, Pass, Tx, Redirect }
copy enum BpfMapKind { Hash, Array, PerCpuHash, PerCpuArray, LruHash }
copy struct BpfMapSpec { kind: BpfMapKind, max_entries: u32 }
effect Packet { fn load_u8(offset: u32) -> Option[u8]; }
";

#[test]
fn build_target_bpf_writes_an_object_the_ebpf_checker_accepts() {
    let dir = std::env::temp_dir().join(format!("vesper-ebpf-backend-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let out = dir.join("firewall.o");
    let src = support::repo_root().join("tests/fixtures/ebpf_backend/firewall.ves");
    let r = support::vesper()
        .args(["build", "--target", "bpf"])
        .arg(&src)
        .arg("-o")
        .arg(&out)
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&r.stdout);
    assert!(
        r.status.success(),
        "{stdout}\n{}",
        String::from_utf8_lossy(&r.stderr)
    );
    assert!(stdout.contains("verifier model: accepted"), "{stdout}");
    assert!(
        stdout.contains("map blocklist <- effect Blocklist"),
        "{stdout}"
    );
    let r = support::vesper()
        .args(["ebpf", "check"])
        .arg(&out)
        .output()
        .unwrap();
    assert!(
        r.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&r.stdout),
        String::from_utf8_lossy(&r.stderr)
    );

    // Out-of-subset source fails with the rule id.
    let bad = dir.join("bad.ves");
    std::fs::write(
        &bad,
        format!("{PRELUDE}fn main(x: u32) -> XdpAction {{ XdpAction::Pass }}"),
    )
    .unwrap();
    let r = support::vesper()
        .args(["build", "--target", "bpf"])
        .arg(&bad)
        .output()
        .unwrap();
    assert!(!r.status.success());
    assert!(String::from_utf8_lossy(&r.stderr).contains("[ebpf.entry]"));
    std::fs::remove_dir_all(&dir).ok();
}
