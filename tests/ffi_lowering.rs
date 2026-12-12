//! Bridge in the compiler (§13, wave-eight lane 20): `.vsys` imports,
//! `Ffi[Lib]` capabilities, native foreign calls and `isolated(mpk)`
//! trampolines. The runtime tests build real C libraries with `cc`, link
//! them with the emitted Vesper object and a C host, and run the result.
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
    sync::atomic::{AtomicU64, Ordering},
};
use vesper::ffi_lowering::{self, FfiErrorKind, Handler, Imports};

static NEXT: AtomicU64 = AtomicU64::new(0);
struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!(
            "vesper-ffi-lowering-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/ffi_lowering")
}
fn fixture(name: &str) -> String {
    fs::read_to_string(fixtures().join(name)).unwrap()
}
fn run(command: &mut Command) -> Output {
    let output = command.output().expect("run native tool");
    assert!(
        output.status.success(),
        "command {command:?}\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    output
}
/// Whether this host can build and run the Linux x86-64 fixtures.
fn native_host() -> bool {
    if !(cfg!(target_os = "linux") && cfg!(target_arch = "x86_64")) {
        eprintln!("Bridge runtime fixtures need a Linux x86-64 host; runtime evidence unavailable");
        return false;
    }
    for tool in ["cc", "ar"] {
        if Command::new(tool).arg("--version").output().is_err() {
            eprintln!("Bridge runtime fixtures unavailable: missing {tool}");
            return false;
        }
    }
    true
}
const NO_HARDWARE: i32 = 77;
const REQUIRE_HARDWARE: &str = "VESPER_REQUIRE_BRIDGE_HARDWARE";

fn check_hardware(available: bool) -> bool {
    assert!(
        available || std::env::var_os(REQUIRE_HARDWARE).is_none(),
        "{REQUIRE_HARDWARE} requires a Linux target with usable protection keys, cc and ar"
    );
    available
}

fn isolation_host() -> bool {
    check_hardware(
        cfg!(all(
            target_os = "linux",
            any(target_arch = "x86_64", target_arch = "aarch64")
        )) && ["cc", "ar"]
            .iter()
            .all(|tool| Command::new(tool).arg("--version").output().is_ok()),
    )
}
fn host_descriptor(name: &str, archive: &Path) -> String {
    let source = vsys(name, archive);
    if cfg!(target_arch = "aarch64") {
        source
            .replace("x86_64-unknown-linux-gnu", "aarch64-unknown-linux-gnu")
            .replace("sysv64", "aapcs64")
    } else {
        source
    }
}
/// Compile `source` into the static archive `lib<name>.a`; returns its path.
fn archive(temp: &Temp, source: &str, name: &str) -> PathBuf {
    let object = temp.0.join(format!("{name}.o"));
    run(Command::new("cc")
        .args([
            "-std=c11", "-Wall", "-Wextra", "-Werror", "-O2", "-fPIC", "-c",
        ])
        .arg(fixtures().join(source))
        .arg("-o")
        .arg(&object));
    let archive = temp.0.join(format!("lib{name}.a"));
    run(Command::new("ar").arg("crs").arg(&archive).arg(&object));
    archive
}
fn vsys(name: &str, archive: &Path) -> String {
    let digest = blake3::hash(&fs::read(archive).unwrap()).to_hex();
    fixture(name).replace("@DIGEST@", digest.as_str())
}
/// A placeholder digest for frontend-only tests.
fn vsys_unlinked(name: &str) -> String {
    fixture(name).replace("@DIGEST@", &"0".repeat(64))
}
fn bridge_imports(handler: Handler) -> Imports {
    let mut imports = Imports::new();
    imports.add(&vsys_unlinked("bridge.vsys"), handler).unwrap();
    imports
}
fn error_kind(source: &str, imports: &Imports) -> ffi_lowering::FfiError {
    match ffi_lowering::check_source(source, imports) {
        Ok(_) => panic!("accepted:\n{source}"),
        Err(e) => e,
    }
}

#[test]
fn foreign_calls_require_the_library_capability() {
    let imports = bridge_imports(Handler::Direct);
    let e = error_kind("fn f() -> u32 { Bridge::bridge_sum(1, 2) }", &imports);
    assert_eq!(e.kind, FfiErrorKind::Check, "{e}");
    assert!(
        e.diagnostics
            .iter()
            .any(|d| d.message.contains("Ffi[Bridge]")),
        "{e}"
    );
    // A pure caller of a foreign-capability function is rejected too.
    let e = error_kind(
        "fn f() -> u32 eff [Ffi[Bridge]] { Bridge::bridge_sum(1, 2) } fn g() -> u32 { f() }",
        &imports,
    );
    assert_eq!(e.kind, FfiErrorKind::Check, "{e}");
    assert!(
        e.diagnostics
            .iter()
            .any(|d| d.message.contains("Ffi[Bridge]")),
        "{e}"
    );
    let ok = ffi_lowering::check_source(
        "fn f() -> u32 eff [Ffi[Bridge]] { Bridge::bridge_sum(1, 2) }",
        &imports,
    )
    .unwrap();
    assert_eq!(ok.calls().len(), 1);
    assert_eq!(ok.calls()[0].symbol, "bridge_sum");
    assert_eq!(ok.calls()[0].handler, Handler::Direct);
}

#[test]
fn imports_are_resolved_with_typed_errors() {
    let imports = bridge_imports(Handler::Direct);
    let cases: &[(&str, FfiErrorKind)] = &[
        (
            "fn f() -> u32 eff [Ffi[Zlib]] { 1 }",
            FfiErrorKind::UnknownLibrary,
        ),
        (
            "fn f() -> u32 eff [Ffi[Bridge]] { Bridge::nope(1) }",
            FfiErrorKind::UnknownForeignFunction,
        ),
        (
            "fn f() -> u64 eff [Ffi[Bridge]] { let g = Bridge::bridge_tick; 1 }",
            FfiErrorKind::ForeignValue,
        ),
        (
            "fn f() -> u64 eff [Realtime, Ffi[Bridge]] { Bridge::bridge_tick() }",
            FfiErrorKind::Realtime,
        ),
        (
            "fn f() -> u64 eff [Ffi[Bridge, Bridge]] { 1 }",
            FfiErrorKind::MalformedCapability,
        ),
        (
            "fn f() -> u64 { handle Ffi[Bridge] in { 1 } with { return x => x } }",
            FfiErrorKind::ForeignHandler,
        ),
        (
            "copy struct Pair { a: u64 } fn f() -> u64 { 1 }",
            FfiErrorKind::NameCollision,
        ),
        (
            "fn f() -> u64 eff [Ffi[Bridge]] { let x: u64 = 3; Bridge::bridge_opt_len(in x) }",
            FfiErrorKind::SliceArgument,
        ),
        (
            "fn f() -> u64 eff [Ffi[Bridge]] { let x: (u8, u8) = (1, 2); let y: u64 = 4; Bridge::bridge_copy(in x, inout y) }",
            FfiErrorKind::SliceArgument,
        ),
    ];
    for (source, kind) in cases {
        let e = error_kind(source, &imports);
        assert_eq!(e.kind, *kind, "{source}\n{e}");
    }
    // A slice argument must have the slice's element type.
    let e = error_kind(
        "fn f() -> u64 eff [Ffi[Bridge]] { let x: (u32, u32) = (1, 2); let y: (u8, u8) = (0, 0); Bridge::bridge_copy(in x, inout y) }",
        &imports,
    );
    assert_eq!(e.kind, FfiErrorKind::Check, "{e}");
    // Pointer results require validation before using the address.
    let mut narrow = Imports::new();
    narrow
        .add(
            r#"sys library Narrow (target = "x86_64-unknown-linux-gnu", abi = "sysv64", link = "static", name = "n", artifact = "blake3:0000000000000000000000000000000000000000000000000000000000000000") {
                fn takes_i32(x: i32) -> ForeignVal[i32];
                fn gives_ptr() -> ForeignVal[Ptr[u32]];
                fn fine() -> ForeignVal[u64];
            }"#,
            Handler::Direct,
        )
        .unwrap();
    let e = error_kind(
        "fn f() -> u64 eff [Ffi[Narrow]] { Narrow::gives_ptr() }",
        &narrow,
    );
    assert_eq!(e.kind, FfiErrorKind::Check, "{e}");
    ffi_lowering::check_source(
        "fn f() -> Result[u64, ForeignInvalid] eff [Ffi[Narrow]] { Narrow::gives_ptr() }",
        &narrow,
    )
    .unwrap();
    ffi_lowering::check_source(
        "fn f() -> u64 eff [Ffi[Narrow]] { Narrow::fine() }",
        &narrow,
    )
    .unwrap();
    // Narrow integers map to the source kind of the same name.
    ffi_lowering::check_source(
        "fn f() -> i32 eff [Ffi[Narrow]] { Narrow::takes_i32(1) }",
        &narrow,
    )
    .unwrap();
    // A library is imported once.
    assert_eq!(
        narrow
            .add(&vsys_unlinked("bridge.vsys"), Handler::Direct)
            .map(|_| ())
            .and_then(|_| narrow
                .add(&vsys_unlinked("bridge.vsys"), Handler::Direct)
                .map(|_| ()))
            .unwrap_err()
            .kind,
        FfiErrorKind::DuplicateLibrary
    );
    assert_eq!(
        Imports::new()
            .add("sys library", Handler::Direct)
            .unwrap_err()
            .kind,
        FfiErrorKind::Vsys
    );
}

#[test]
fn slice_arity_is_fixed_per_call_site() {
    let imports = bridge_imports(Handler::Direct);
    let checked = ffi_lowering::check_source(&fixture("bridge.ves"), &imports).unwrap();
    let lengths = |symbol: &str| -> Vec<Vec<usize>> {
        checked
            .calls()
            .iter()
            .filter(|c| c.symbol == symbol)
            .map(|c| c.slice_lengths.clone())
            .collect()
    };
    assert_eq!(lengths("bridge_copy"), vec![vec![4, 3]]);
    assert_eq!(lengths("bridge_crc_update"), vec![vec![4], vec![2]]);
    assert_eq!(lengths("bridge_rec_total"), vec![vec![3], vec![2]]);
    assert_eq!(lengths("bridge_opt_len"), vec![vec![3], vec![3]]);
    assert!(lengths("bridge_sum").iter().all(Vec::is_empty));
    // One operation per distinct arity; no open types reach the World.
    let effect = &checked.world().effects["Ffi$Bridge"];
    let names: Vec<&str> = effect.ops.iter().map(|o| o.name.as_str()).collect();
    assert!(names.contains(&"bridge_crc_update$4"), "{names:?}");
    assert!(names.contains(&"bridge_crc_update$2"), "{names:?}");
    assert!(names.contains(&"bridge_copy$4_3"), "{names:?}");
}

#[test]
fn objects_check_targets_and_handler_tiers() {
    let source = "fn entry() -> u64 eff [Ffi[Bridge]] { Bridge::bridge_tick() }";
    let direct = ffi_lowering::check_source(source, &bridge_imports(Handler::Direct)).unwrap();
    let e = direct
        .object("entry", Some("aarch64-unknown-linux-gnu"))
        .unwrap_err();
    assert_eq!(e.kind, FfiErrorKind::TargetMismatch, "{e}");
    let object = direct
        .object("entry", Some("x86_64-unknown-linux-gnu"))
        .unwrap();
    assert_eq!(&object.bytes[..4], b"\x7fELF");
    assert!(
        object.bytes.windows(11).any(|w| w == b"bridge_tick"),
        "the object imports the C symbol"
    );
    assert!(object.isolation_symbols.is_empty());
    assert_eq!(object.link.len(), 1);
    assert!(object.manifest().starts_with(ffi_lowering::SCHEMA));
    assert_eq!(
        object
            .verify_artifact("Bridge", b"not it")
            .unwrap_err()
            .kind,
        FfiErrorKind::ArtifactMismatch
    );
    let isolated =
        ffi_lowering::check_source(source, &bridge_imports(Handler::IsolatedMpk)).unwrap();
    let object = isolated
        .object("entry", Some("x86_64-unknown-linux-gnu"))
        .unwrap();
    let mut dynamic = Imports::new();
    dynamic
        .add(
            &vsys_unlinked("bridge.vsys").replace("link = \"static\"", "link = \"dynamic\""),
            Handler::IsolatedMpk,
        )
        .unwrap();
    let refused = ffi_lowering::check_source(source, &dynamic)
        .unwrap()
        .object("entry", Some("x86_64-unknown-linux-gnu"))
        .unwrap_err();
    assert_eq!(refused.kind, FfiErrorKind::IsolationUnavailable);
    assert_eq!(
        object.isolation_symbols,
        vec![ffi_lowering::isolation_symbol("Bridge")]
    );
    assert!(
        object
            .isolation_source
            .contains("vesper_gate_6_Bridge_bridge_tick")
    );
    // A foreign import never binds to a Vesper function of the same name.
    let clash = ffi_lowering::check_source(
        "fn bridge_tick() -> u64 eff [Ffi[Bridge]] { Bridge::bridge_tick() }",
        &bridge_imports(Handler::Direct),
    )
    .unwrap();
    let e = clash
        .object("bridge_tick", Some("x86_64-unknown-linux-gnu"))
        .unwrap_err();
    assert_eq!(e.kind, FfiErrorKind::Codegen, "{e}");
    assert!(e.message.contains("collides"), "{e}");
    // Only libraries the entry reaches are linked and target-checked.
    let mut imports = bridge_imports(Handler::Direct);
    imports
        .add(
            r#"sys library Arm (target = "aarch64-unknown-linux-gnu", abi = "aapcs64", link = "static", name = "arm", artifact = "blake3:0000000000000000000000000000000000000000000000000000000000000000") {
                fn arm_only() -> ForeignVal[u64];
            }"#,
            Handler::IsolatedMpk,
        )
        .unwrap();
    let mixed = ffi_lowering::check_source(
        "fn entry() -> u64 eff [Ffi[Bridge]] { Bridge::bridge_tick() } fn unused() -> u64 eff [Ffi[Arm]] { Arm::arm_only() } fn other() -> u64 eff [Ffi[Arm]] { unused() }",
        &imports,
    )
    .unwrap();
    let object = mixed
        .object("entry", Some("x86_64-unknown-linux-gnu"))
        .unwrap();
    assert_eq!(object.link.len(), 1);
    assert_eq!(object.link[0].library, "Bridge");
    assert!(object.isolation_symbols.is_empty());
    let e = mixed
        .object("other", Some("x86_64-unknown-linux-gnu"))
        .unwrap_err();
    assert_eq!(e.kind, FfiErrorKind::TargetMismatch, "{e}");
    let arm = mixed
        .object("other", Some("aarch64-unknown-linux-gnu"))
        .unwrap();
    assert!(arm.isolation_source.contains("msr S3_3_C10_C2_4"));
    assert!(arm.isolation_source.contains("vesper_gate_3_Arm_arm_only"));
    // The native backend refuses foreign effects outside this frontend.
    assert!(vesper::native::object(direct.world(), "entry").is_err());
    assert_eq!(ffi_lowering::pkru_revoke_mask(1).unwrap(), 0b1100);
    assert!(ffi_lowering::pkru_revoke_mask(0).is_err());
    assert!(ffi_lowering::pkru_revoke_mask(16).is_err());
}

#[test]
fn c_host_calls_vesper_which_calls_c_libraries() {
    if !native_host() {
        return;
    }
    let temp = Temp::new();
    let lib = archive(&temp, "bridge.c", "vesper_bridge");
    let mut imports = Imports::new();
    imports
        .add(&vsys("bridge.vsys", &lib), Handler::Direct)
        .unwrap();
    let checked = ffi_lowering::check_source(&fixture("bridge.ves"), &imports).unwrap();
    let object = checked.object("bridge_main", None).unwrap();
    object
        .verify_artifact("Bridge", &fs::read(&lib).unwrap())
        .unwrap();
    let object_path = temp.0.join("bridge_main.o");
    fs::write(&object_path, &object.bytes).unwrap();
    let exe = temp.0.join("bridge_host");
    run(Command::new("cc")
        .arg(fixtures().join("host.c"))
        .arg(&object_path)
        .arg(&lib)
        .arg("-o")
        .arg(&exe));
    let output = run(&mut Command::new(&exe));
    let stdout = String::from_utf8(output.stdout).unwrap();
    let expected = "\
1=42
2=-17
3=65535
4=-5
scenario 1 -> 12
10=10
11=202
12=2
13=30
14=200
15=9000
scenario 2 -> 9444
20=91
21=88
22=89
23=6496457
24=1948128169
scenario 3 -> 3
30=5
31=18
32=1
33=16910071
34=16909061
35=6
36=254
37=3
38=2000
scenario 4 -> 16911326
40=13
41=30
42=-12
43=3
44=42
scenario 5 -> 0
50=3
51=999
52=41
53=4294967295
54=42
55=2
scenario 6 -> 0
60=3
60=2
60=1
scenario 7 -> 0
scenario 8 -> 3
";
    assert_eq!(stdout, expected);
}

/// Builds the isolated(mpk) host and runs it in `mode`.
fn mpk_run(temp: &Temp, mode: &str) -> Output {
    let exe = temp.0.join("mpk_host");
    if !exe.exists() {
        let lib = archive(temp, "sandbox.c", "vesper_sandbox");
        let mut imports = Imports::new();
        imports
            .add(&host_descriptor("sandbox.vsys", &lib), Handler::IsolatedMpk)
            .unwrap();
        let checked = ffi_lowering::check_source(&fixture("sandbox.ves"), &imports).unwrap();
        let object = checked.object("sandbox_main", None).unwrap();
        assert_eq!(
            object.isolation_symbols,
            vec!["vesper_bridge_pkru_revoke_Sandbox".to_owned()]
        );
        let object_path = temp.0.join("sandbox.vesper.o");
        object
            .verify_artifact("Sandbox", &fs::read(&lib).unwrap())
            .unwrap();
        let gate = temp.0.join("gate.c");
        let layout = temp.0.join("bridge.ld");
        let archive = temp.0.join("sandbox.bridge.0.a");
        fs::write(&layout, ffi_lowering::isolation::LAYOUT).unwrap();
        fs::copy(&lib, &archive).unwrap();
        fs::write(&gate, &object.isolation_source).unwrap();
        fs::write(&object_path, &object.bytes).unwrap();
        run(Command::new("cc")
            .arg(fixtures().join("mpk_host.c"))
            .args(["-Wall", "-Wextra", "-Werror", "-O2"])
            .args([ffi_lowering::isolation::WRAP, "-pthread", "-T"])
            .arg(&layout)
            .arg(&gate)
            .arg(&object_path)
            .arg(&archive)
            .arg("-o")
            .arg(&exe));
    }
    Command::new(&exe).arg(mode).output().unwrap()
}

#[test]
fn isolated_domains_separate_heaps_globals_and_concurrent_borrows() {
    use ffi_lowering::isolation::{LAYOUT, RUNTIME, WRAP};
    use object::{Object, ObjectSection};

    if !isolation_host() {
        return;
    }
    let temp = Temp::new();
    let host = temp.0.join("test.vesper.o");
    let guest = temp.0.join("guest.o");
    let library = temp.0.join("test.bridge.0.a");
    let runtime = temp.0.join("runtime.h");
    let layout = temp.0.join("bridge.ld");
    let exe = temp.0.join("domains");
    let source = fixtures().join("domains.c");
    let flags = ["-O2", "-Wall", "-Wextra", "-Werror", "-pthread"];
    for (define, path) in [("-DBRIDGE_HOST", &host), ("-DBRIDGE_LIBRARY", &guest)] {
        run(Command::new("cc")
            .args(flags)
            .args([define, "-c"])
            .arg(&source)
            .arg("-o")
            .arg(path));
    }
    run(Command::new("ar").arg("crs").arg(&library).arg(guest));
    fs::write(&runtime, RUNTIME).unwrap();
    fs::write(&layout, LAYOUT).unwrap();
    run(Command::new("cc")
        .args(flags)
        .arg("-include")
        .arg(runtime)
        .arg(source)
        .arg(host)
        .arg(library)
        .args([WRAP, "-T"])
        .arg(layout)
        .arg("-o")
        .arg(&exe));
    let bytes = fs::read(&exe).unwrap();
    let file = object::File::parse(bytes.as_slice()).unwrap();
    for section in [".vesper_host", ".vesper_foreign"] {
        assert!(
            file.section_by_name(section).unwrap().size() > 0,
            "{section}"
        );
    }
    let output = Command::new(exe).output().unwrap();
    if !check_hardware(output.status.code() != Some(NO_HARDWARE)) {
        eprintln!("layout verified, hardware unavailable for the three-domain probe");
        return;
    }
    assert!(output.status.success(), "{output:?}");
    let report = String::from_utf8(output.stdout).unwrap();
    assert!(report.contains("three domains and concurrent loans passed"));
    eprint!("{report}");
}

#[test]
fn isolated_callee_writing_protected_memory_faults() {
    if !isolation_host() {
        return;
    }
    let temp = Temp::new();
    let ok = mpk_run(&temp, "ok");
    let text = String::from_utf8_lossy(&ok.stdout).into_owned();
    if !check_hardware(ok.status.code() != Some(NO_HARDWARE)) {
        eprintln!("isolated(mpk) runtime evidence unavailable: pkey_alloc failed ({text})");
        return;
    }
    eprintln!("isolated(mpk) exercised on this host");
    assert!(ok.status.success(), "{text}");
    assert_eq!(text, "result 48\npage 8\npermissions restored\n");
    for mode in ["fault", "stack", "readonly"] {
        let fault = mpk_run(&temp, mode);
        let text = String::from_utf8_lossy(&fault.stdout).into_owned();
        assert_eq!(fault.status.code(), Some(42), "{mode}: {text}");
        assert_eq!(text, "before\nprotection fault\n");
    }
    // A mask revoking key zero would make the foreign stack unusable.
    let invalid = mpk_run(&temp, "invalid");
    assert_eq!(invalid.status.code(), None, "terminated by a signal");
    assert!(String::from_utf8_lossy(&invalid.stderr).contains("cannot establish hardware domains"));
}

#[test]
fn pointer_results_preserve_the_raw_word_in_the_evaluator_and_jit() {
    if !cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        return;
    }
    extern "C" fn address(raw: u64) -> *const u32 {
        std::ptr::without_provenance(raw as usize)
    }
    let mut imports = Imports::new();
    let lib = r#"sys library PtrTest (
        target = "x86_64-unknown-linux-gnu", abi = "sysv64",
        link = "static", name = "example",
        artifact = "blake3:0000000000000000000000000000000000000000000000000000000000000000"
    ) {
        fn address(raw: u64) -> ForeignVal[Ptr[u32]] errno;
        @link_name("address")
        fn nullable(raw: u64) -> ForeignVal[NullablePtr[u32]];
    }"#;
    imports.add(lib, Handler::Direct).unwrap();
    let source = r#"
        fn checked(raw: u64) -> u64 eff [Ffi[PtrTest]] {
            let (result, _) = PtrTest::address(raw);
            match result {
                Result::Ok(p) => p,
                Result::Err(e) => wrapping_add(e.raw, 1),
            }
        }
        pub fn main() -> u64 eff [Ffi[PtrTest]] {
            let null_ok = match PtrTest::nullable(0) {
                Result::Ok(p) => p == 0,
                Result::Err(_) => false,
            };
            if null_ok && checked(0) == 1 && checked(3) == 4 {
                checked(4294967300)
            } else {
                0
            }
        }
    "#;
    let checked = ffi_lowering::check_source(source, &imports).unwrap();
    let symbols = [("address", address as *const u8)];
    let host = ffi_lowering::EvalHost::new(&imports, &symbols).unwrap();
    let value = checked.evaluate("main", |call| host.call(call)).unwrap();
    assert_eq!(value.to_string(), "4294967300");
    for optimize in [false, true] {
        let native = checked
            .jit_with_options("main", &symbols, optimize)
            .unwrap();
        assert_eq!(native.to_string(), value.to_string());
    }
}

#[test]
fn isolated_inspection_checks_the_target_and_executable_bytes() {
    use object::{
        Architecture::{self, Aarch64, X86_64},
        BinaryFormat, Endianness, SectionKind,
    };
    fn elf(arch: Architecture, code: &[u8]) -> Vec<u8> {
        let mut object = object::write::Object::new(BinaryFormat::Elf, arch, Endianness::Little);
        let section = object.add_section(vec![], b".text.unused".to_vec(), SectionKind::Text);
        object.append_section_data(section, code, 1);
        object.write().unwrap()
    }
    let inspect = ffi_lowering::isolation::inspect;
    let x86 = elf(X86_64, &[0xc3]);
    let arm = elf(Aarch64, &[0xc0, 0x03, 0x5f, 0xd6]);
    inspect(&arm, &arm).unwrap();
    inspect(&x86, &x86).unwrap();
    for (arch, caller, code, name) in [
        (X86_64, &x86, [0x90, 0x0f, 0x01, 0xef], "WRPKRU"),
        (X86_64, &x86, [0x48, 0x0f, 0xae, 0x28], "XRSTOR"),
        (X86_64, &x86, [0x90, 0x0f, 0xc7, 0x58], "XRSTORS"),
        (Aarch64, &arm, [0x9f, 0xa2, 0x1b, 0xd5], "MSR POR_EL0"),
    ] {
        let error = inspect(caller, &elf(arch, &code)).unwrap_err();
        assert_eq!(error.kind, FfiErrorKind::IsolationUnavailable);
        assert!(error.to_string().contains(name), "{error}");
    }
    assert!(inspect(&arm, &x86).is_err());
    assert!(inspect(&arm, &elf(Aarch64, &[0])).is_err());
    assert!(inspect(&x86, b"!<arch>\nbad").is_err());
    assert!(inspect(&x86, b"!<thin>\n").is_err());
}

fn edges_package(temp: &Temp, archive: &Path, isolated: bool) -> PathBuf {
    let src = temp.0.join("src");
    fs::create_dir_all(&src).unwrap();
    fs::write(
        temp.0.join("Loom.toml"),
        r#"[package]
name = "@bridge/edges"
version = "0.1.0"
edition = "2026"
capability_ceiling = ["Ffi[Edges]"]
vsys = ["edges.vsys"]
"#,
    )
    .unwrap();
    fs::write(
        temp.0.join("edges.vsys"),
        host_descriptor("edges.vsys", archive),
    )
    .unwrap();
    let directive = if isolated {
        "// @export vsys Edges isolated(mpk)\n"
    } else {
        ""
    };
    fs::write(
        src.join("main.ves"),
        format!("{directive}{}", fixture("edges.ves")),
    )
    .unwrap();
    temp.0.join("program")
}

fn build(temp: &Temp, exe: &Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_vesper"));
    cmd.arg("build")
        .arg(&temp.0)
        .arg("--link-search")
        .arg(&temp.0)
        .arg("-o")
        .arg(exe);
    cmd
}

#[test]
fn build_checks_linear_narrow_pointer_and_stack_arguments() {
    if !isolation_host() {
        return;
    }
    let temp = Temp::new();
    let lib = archive(&temp, "edges.c", "edges");
    let exe = edges_package(&temp, &lib, false);
    run(&mut build(&temp, &exe));
    run(&mut Command::new(&exe));
    edges_package(&temp, &lib, true);
    for mode in ["jit", "run"] {
        let output = Command::new(env!("CARGO_BIN_EXE_vesper"))
            .arg(mode)
            .arg(&temp.0)
            .output()
            .unwrap();
        assert!(!output.status.success());
        assert!(
            String::from_utf8_lossy(&output.stderr).contains("isolated(mpk)"),
            "{output:?}"
        );
    }
    run(&mut build(&temp, &exe));
    let output = Command::new(&exe).output().unwrap();
    if !check_hardware(mpk_run(&temp, "ok").status.code() != Some(NO_HARDWARE)) {
        assert_eq!(output.status.code(), None);
        assert!(
            String::from_utf8_lossy(&output.stderr).contains("cannot establish hardware domains")
        );
    } else {
        assert!(output.status.success(), "{output:?}");
    }
    // A new pin over the same archive plus a stray rights change passes the
    // digest check. Inspection must still refuse the unused member.
    archive(&temp, "forbidden.c", "forbidden");
    run(Command::new("ar")
        .arg("r")
        .arg(&lib)
        .arg(temp.0.join("forbidden.o")));
    let mismatch = build(&temp, &exe).output().unwrap();
    assert!(!mismatch.status.success());
    assert!(String::from_utf8_lossy(&mismatch.stderr).contains("ArtifactMismatch"));
    edges_package(&temp, &lib, true);
    let refused = build(&temp, &exe).output().unwrap();
    let text = String::from_utf8_lossy(&refused.stderr);
    let forbidden = if cfg!(target_arch = "aarch64") {
        "MSR POR_EL0"
    } else {
        "WRPKRU"
    };
    assert!(
        !refused.status.success() && text.contains(forbidden),
        "{text}"
    );
}

/// A `parallel_for` body may call a direct library (§15.4): the object
/// (whose loop is the sequential schedule) imports the C symbol. An
/// isolated library needs the calling thread's protection-key gate, so its
/// body is refused (`E0823`).
#[test]
fn parallel_for_bodies_call_direct_libraries() {
    let source = "\
fn tick(in seed: u64, i: u64) eff [Ffi[Bridge]] { let _ = Bridge::bridge_tick(); }
fn entry() -> u64 eff [Ffi[Bridge]] {
    let seed: u64 = 1;
    parallel_for(in seed, 4, tick);
    seed
}
";
    let direct = ffi_lowering::check_source(source, &bridge_imports(Handler::Direct)).unwrap();
    let object = direct
        .object("entry", Some("x86_64-unknown-linux-gnu"))
        .unwrap();
    assert!(
        object.bytes.windows(11).any(|w| w == b"bridge_tick"),
        "the object imports the C symbol"
    );
    let e = error_kind(source, &bridge_imports(Handler::IsolatedMpk));
    assert_eq!(e.kind, FfiErrorKind::Check, "{e}");
    assert!(
        e.diagnostics
            .iter()
            .any(|d| d.code == "E0823" && d.message.contains("isolated library Ffi[Bridge]")),
        "{:#?}",
        e.diagnostics
    );
}
