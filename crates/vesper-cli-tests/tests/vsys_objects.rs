//! `vesper emit --emit object` and `--emit clif` of a package with `.vsys`
//! imports (#6894, follow-up of #6851 and #6801).
//!
//! The Rust tests of the Bridge lowering (`ffi_lowering`, `ffi_callbacks`,
//! `ffi_runtime_imports`) read objects for several targets through the Rust
//! `object(entry, target)` API, because the CLI refused `.vsys` packages:
//! "not supported for packages with .vsys imports yet". The Stage 2 CLI
//! builds the object from the package directory, as `build` does before it
//! links: the C symbols stay undefined and the link plan is not written.
//!
//! The tests need that CLI; one run against a compiler that still refuses
//! says so and returns (the Rust CLI is retired with the flip).
mod support;

use std::{fs, path::PathBuf};

/// What the Rust CLI says for a `.vsys` package's `emit`.
const REFUSED: &str = "not supported for packages with .vsys imports yet";
/// What the hybrid driver says for it: it leaves the package to a check it
/// does not have.
const HYBRID_REFUSED: &str = "driver: no check yet";

/// A scratch directory, removed on drop.
struct Temp(PathBuf);

impl Temp {
    fn new(tag: &str) -> Self {
        let dir =
            std::env::temp_dir().join(format!("vesper-vsys-objects-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn write(&self, path: &str, text: &str) {
        let path = self.0.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// The object formats of the four targets the Bridge lowers for.
struct Target {
    triple: &'static str,
    abi: &'static str,
    /// The file's leading bytes: the ELF magic, the 64-bit Mach-O magic, or
    /// the COFF machine word.
    magic: &'static [u8],
    /// Where `machine` is, and its bytes: the ELF `e_machine`, the Mach-O
    /// CPU type or the COFF machine again.
    machine_at: usize,
    machine: &'static [u8],
}

const TARGETS: [Target; 4] = [
    Target {
        triple: "x86_64-unknown-linux-gnu",
        abi: "sysv64",
        magic: b"\x7fELF",
        machine_at: 18,
        machine: &[0x3e, 0x00],
    },
    Target {
        triple: "aarch64-unknown-linux-gnu",
        abi: "aapcs64",
        magic: b"\x7fELF",
        machine_at: 18,
        machine: &[0xb7, 0x00],
    },
    Target {
        triple: "aarch64-apple-darwin",
        abi: "darwin64",
        magic: &[0xcf, 0xfa, 0xed, 0xfe],
        machine_at: 4,
        machine: &[0x0c, 0x00, 0x00, 0x01],
    },
    Target {
        triple: "x86_64-pc-windows-msvc",
        abi: "win64",
        magic: &[0x64, 0x86],
        machine_at: 0,
        machine: &[0x64, 0x86],
    },
];

impl Target {
    fn is_format(&self, object: &[u8]) -> bool {
        object.starts_with(self.magic)
            && object.get(self.machine_at..self.machine_at + self.machine.len())
                == Some(self.machine)
    }
}

const MANIFEST: &str = "[package]\nname = \"@t/objects\"\nversion = \"0.1.0\"\nedition = \"2026\"\n\
    capability_ceiling = [\"Ffi[LibC]\"]\nvsys = [\"sys/libc.vsys\"]\n";

/// Word signatures the runtime of a `ChunkSeq` also declares.
fn libc(target: &Target) -> String {
    format!(
        "sys library LibC (target = \"{}\", abi = \"{}\", link = \"dynamic\", name = \"c\", \
         artifact = \"blake3:0000000000000000000000000000000000000000000000000000000000000000\") {{
    fn write(fd: i32, nocapture in buf: CSlice[u8]) -> ForeignVal[i64];
    fn malloc(size: usize) -> ForeignVal[u64];
    fn free(p: u64) -> ForeignVal[Unit];
}}\n",
        target.triple, target.abi
    )
}

/// `count` makes a `ChunkSeq`, whose runtime imports `write`, `malloc` and
/// `free`: before `main` (the runtime declares them first) or after it (the
/// imports do).
fn main_source(seq_first: bool) -> String {
    let count = "fn count() -> u64 {\n    let mut a: ChunkSeq[u64] = ChunkSeq::new[u64]();\n    a.push(1);\n    a.push(2);\n    a.len()\n}\n";
    let main = "\
pub fn main() -> u64 eff [Ffi[LibC]] {
    let p = LibC::malloc(16);
    LibC::free(p);
    let n = LibC::write(1, in \"hi from vesper\\n\".as_bytes());
    wrapping_add(wrapping_u64(n), count())
}
";
    if seq_first {
        format!("{count}{main}")
    } else {
        format!("{main}{count}")
    }
}

/// Emits `dir` for `target`; `None` when this compiler still refuses.
fn emit(dir: &Temp, target: Option<&Target>, kind: &str) -> Option<Vec<u8>> {
    let output = dir.0.join("out.bin");
    let mut command = support::vesper();
    command
        .args(["emit", "--emit", kind])
        .arg(&dir.0)
        .arg("-o")
        .arg(&output);
    if let Some(target) = target {
        command.args(["--target", target.triple]);
    }
    let out = command.output().unwrap();
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    if text.contains(REFUSED) || text.contains(HYBRID_REFUSED) {
        eprintln!("this compiler refuses .vsys packages in emit; Stage 2 evidence unavailable");
        return None;
    }
    assert!(out.status.success(), "{text}");
    Some(fs::read(&output).unwrap())
}

/// Objects for every target import `write` whether the runtime or the
/// package's import declares it first.
#[test]
fn objects_share_the_runtime_declaration() {
    for target in &TARGETS {
        for seq_first in [true, false] {
            let t = Temp::new("write");
            t.write("Loom.toml", MANIFEST);
            t.write("sys/libc.vsys", &libc(target));
            t.write("src/main.ves", &main_source(seq_first));
            let Some(object) = emit(&t, Some(target), "object") else {
                return;
            };
            assert!(
                target.is_format(&object),
                "{} {seq_first}: not a {} object",
                target.triple,
                target.triple
            );
            assert!(
                object.windows(5).any(|w| w == b"write"),
                "{} {seq_first}",
                target.triple
            );
        }
    }
}

const BRIDGE_VSYS: &str = "sys library Bridge (target = \"@TARGET@\", abi = \"@ABI@\", link = \"static\", name = \"vesper_bridge\", \
     artifact = \"blake3:0000000000000000000000000000000000000000000000000000000000000000\") {
    fn bridge_tick() -> ForeignVal[u64];
}\n";

const BRIDGE_MANIFEST: &str = "[package]\nname = \"@t/objects\"\nversion = \"0.1.0\"\nedition = \"2026\"\n\
    capability_ceiling = [\"Ffi[Bridge]\"]\nvsys = [\"sys/bridge.vsys\"]\n";

/// A foreign import is an undefined C symbol of the object, and a Vesper
/// function of the same name does not take its place (the Rust lowering
/// refused the program; Stage 2 keeps Vesper's own symbols apart).
#[test]
fn an_object_imports_the_c_symbol() {
    for source in [
        "pub fn main() -> u64 eff [Ffi[Bridge]] { Bridge::bridge_tick() }\n",
        "pub fn bridge_tick() -> u64 eff [Ffi[Bridge]] { Bridge::bridge_tick() }\n\
         pub fn main() -> u64 eff [Ffi[Bridge]] { bridge_tick() }\n",
    ] {
        let t = Temp::new("tick");
        t.write("Loom.toml", BRIDGE_MANIFEST);
        t.write("sys/bridge.vsys", BRIDGE_VSYS);
        t.write("src/main.ves", source);
        let Some(object) = emit(&t, Some(&TARGETS[0]), "object") else {
            return;
        };
        assert!(TARGETS[0].is_format(&object));
        assert!(
            object.windows(11).any(|w| w == b"bridge_tick"),
            "the object imports the C symbol"
        );
    }
}

/// The CLIF text of a package with imports calls the foreign function.
#[test]
fn clif_of_a_vsys_package_calls_the_import() {
    let t = Temp::new("clif");
    t.write("Loom.toml", BRIDGE_MANIFEST);
    t.write("sys/bridge.vsys", BRIDGE_VSYS);
    t.write(
        "src/main.ves",
        "pub fn main() -> u64 eff [Ffi[Bridge]] { Bridge::bridge_tick() }\n",
    );
    let Some(clif) = emit(&t, None, "clif") else {
        return;
    };
    let clif = String::from_utf8(clif).unwrap();
    assert!(clif.contains("function "), "{clif}");
    assert!(clif.contains("call fn0"), "{clif}");
}

/// A library declared for one target is not lowered for another: the Rust
/// lowering reported `TargetMismatch` for an object of `aarch64` over a
/// `x86_64` `.vsys`. Stage 2 refuses it with the same text (#6909).
#[test]
fn a_library_for_another_target_is_refused() {
    let t = Temp::new("mismatch");
    t.write("Loom.toml", BRIDGE_MANIFEST);
    t.write(
        "sys/bridge.vsys",
        &BRIDGE_VSYS
            .replace("@TARGET@", TARGETS[0].triple)
            .replace("@ABI@", TARGETS[0].abi),
    );
    t.write(
        "src/main.ves",
        "pub fn main() -> u64 eff [Ffi[Bridge]] { Bridge::bridge_tick() }\n",
    );
    let out = support::vesper()
        .args(["emit", "--emit", "object"])
        .arg(&t.0)
        .arg("-o")
        .arg(t.0.join("out.o"))
        .args(["--target", TARGETS[1].triple])
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "accepted: {err}");
    assert!(!t.0.join("out.o").exists(), "wrote an object");
    // Rust's `FfiError` text (#6909).
    let refusal = format!(
        "TargetMismatch: library 'Bridge' targets {} but the object targets {}",
        TARGETS[0].triple, TARGETS[1].triple
    );
    assert!(err.contains(&refusal), "{err}");
}
