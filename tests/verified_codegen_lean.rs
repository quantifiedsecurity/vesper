//! `lean/VerifiedCodegen.lean`: source hygiene always; with `VESPER_LEAN` set
//! (as in CI) compile it with the pinned Lean, check the kernel axiom report of
//! every theorem, and check that the instruction-selection table it prints is
//! the Rust table (`verified_codegen::table_listing`) line for line.
//!
//! The theorems are about the Lean models of the slot IR, the abstract
//! machine and the selection table, not about the Rust emitter.
//!
//! `lean/CodegenRv64Encoding.lean` (which imports that model) proves the
//! RV64 encoder model against the ISA's instruction formats; it prints the
//! encoded words of sample instructions, which must be the words
//! `verified_codegen::rv64_encoding_listing` gets from the Rust emitter.
//! `lean/CodegenA64Encoding.lean` does the same for AArch64 against the A64
//! encoding diagrams (`verified_codegen::a64_encoding_listing`), and
//! `lean/CodegenX64Encoding.lean` for x86-64 against the Intel SDM formats:
//! there the encodings are byte lists, the specification is a prefix decoder,
//! and the listing prints bytes (`verified_codegen::x64_encoding_listing`).
use std::collections::BTreeSet;
use std::path::PathBuf;

const NAMESPACE: &str = "Vesper.VerifiedCodegen";
const STANDARD_AXIOMS: [&str; 3] = ["propext", "Classical.choice", "Quot.sound"];
const KEY_THEOREMS: [&str; 14] = [
    // Milestone 8: region heap words.
    "sim_loadPtr",
    "sim_storePtr",
    "sim_farith",
    "sim_fneg",
    "sim_fcompare",
    "select_simulates",
    "select_branch",
    "select_control",
    "sim_arith",
    "sim_wrapping",
    "sim_neg",
    "sim_compare",
    "tdiv_fits_i64",
    "toS_mod_eq",
];

const RV64_NAMESPACE: &str = "Vesper.VerifiedCodegen.Rv64";
const RV64_KEY_THEOREMS: [&str; 5] = [
    "decode_encode",
    "emit_ok",
    "emit_decodes",
    "bytes_encode",
    "heap_ok",
];

fn model() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("lean/VerifiedCodegen.lean")
}

const A64_NAMESPACE: &str = "Vesper.VerifiedCodegen.A64";
const A64_KEY_THEOREMS: [&str; 4] = ["decode_encode", "emit_ok", "emit_decodes", "bytes_encode"];

const X64_NAMESPACE: &str = "Vesper.VerifiedCodegen.X64";
const X64_KEY_THEOREMS: [&str; 5] = [
    "decode_encode",
    "decodeAll_encodeAll",
    "compactImm_value",
    "emit_ok",
    "emit_decodes",
];

fn x64_model() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("lean/CodegenX64Encoding.lean")
}

fn rv64_model() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("lean/CodegenRv64Encoding.lean")
}

fn a64_model() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("lean/CodegenA64Encoding.lean")
}

/// A fresh private directory (Bazel runfiles are symlinks, so the models
/// are compiled from regular-file copies).
fn scratch(tag: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!(
        "vesper-verified-codegen-{tag}-{}-{nanos}",
        std::process::id()
    ));
    std::fs::create_dir(&dir).unwrap();
    dir
}

/// Every axiom report in Lean's output is standard; returns the audited names.
fn audit_axioms(stdout: &str) -> BTreeSet<String> {
    let mut audited = BTreeSet::new();
    for line in stdout.lines() {
        let Some(rest) = line.strip_prefix('\'') else {
            continue;
        };
        let Some((name, report)) = rest.split_once('\'') else {
            continue;
        };
        if let Some(list) = report
            .trim()
            .strip_prefix("depends on axioms: [")
            .and_then(|r| r.strip_suffix(']'))
        {
            for axiom in list.split(',').map(str::trim) {
                assert!(
                    STANDARD_AXIOMS.contains(&axiom),
                    "{name} depends on {axiom}"
                );
            }
        } else {
            assert!(report.contains("does not depend on any axioms"), "{line}");
        }
        audited.insert(name.to_owned());
    }
    audited
}

/// The source has no escape hatches (other than the allowed imports), has
/// unique theorem names, and audits every theorem.
fn check_hygiene(file: &str, source: &str, namespace: &str, imports: &[&str], keys: &[&str]) {
    let mut code = strip_comments(source);
    for import in imports {
        code = code.replacen(&format!("import {import}\n"), "", 1);
    }
    for banned in [
        "sorry",
        "admit",
        "axiom ",
        "unsafe",
        "partial ",
        "native_decide",
        "bv_decide",
        "@[implemented_by",
        "@[extern",
        "opaque ",
        "import ",
    ] {
        assert!(!code.contains(banned), "{file} contains {banned:?}");
    }
    let names = theorems(&code);
    let unique: BTreeSet<&String> = names.iter().collect();
    assert_eq!(
        unique.len(),
        names.len(),
        "duplicate theorem names in {file}"
    );
    for t in &names {
        assert!(
            code.contains(&format!("#print axioms {namespace}.{t}\n")),
            "{t} not audited in {file}"
        );
    }
    for key in keys {
        assert!(names.iter().any(|n| n == key), "{key} missing from {file}");
    }
}

fn strip_comments(source: &str) -> String {
    let mut out = String::new();
    let mut depth = 0usize;
    let mut chars = source.chars().peekable();
    while let Some(c) = chars.next() {
        match (c, chars.peek()) {
            ('/', Some('-')) => {
                chars.next();
                depth += 1;
            }
            ('-', Some('/')) if depth > 0 => {
                chars.next();
                depth -= 1;
            }
            ('-', Some('-')) if depth == 0 => {
                for c in chars.by_ref() {
                    if c == '\n' {
                        out.push('\n');
                        break;
                    }
                }
            }
            _ if depth == 0 => out.push(c),
            _ => {}
        }
    }
    out
}

fn theorems(code: &str) -> Vec<String> {
    code.lines()
        .filter_map(|l| l.strip_prefix("theorem "))
        .map(|rest| {
            rest.chars()
                .take_while(|c| c.is_alphanumeric() || matches!(c, '_' | '.' | '\''))
                .collect()
        })
        .collect()
}

#[test]
fn model_has_no_escape_hatches_and_audits_every_theorem() {
    let source = std::fs::read_to_string(model()).expect("read lean/VerifiedCodegen.lean");
    check_hygiene(
        "VerifiedCodegen.lean",
        &source,
        NAMESPACE,
        &[],
        &KEY_THEOREMS,
    );
    let source = std::fs::read_to_string(rv64_model()).expect("read the RV64 model");
    check_hygiene(
        "CodegenRv64Encoding.lean",
        &source,
        RV64_NAMESPACE,
        &["VerifiedCodegen"],
        &RV64_KEY_THEOREMS,
    );
    let source = std::fs::read_to_string(a64_model()).expect("read the AArch64 model");
    check_hygiene(
        "CodegenA64Encoding.lean",
        &source,
        A64_NAMESPACE,
        &["VerifiedCodegen"],
        &A64_KEY_THEOREMS,
    );
    let source = std::fs::read_to_string(x64_model()).expect("read the x86-64 model");
    check_hygiene(
        "CodegenX64Encoding.lean",
        &source,
        X64_NAMESPACE,
        &["VerifiedCodegen"],
        &X64_KEY_THEOREMS,
    );
}

/// The encoding models lay out labels below `firstFree` as the abort exits;
/// it must be the Rust `FIRST_FREE_LABEL` (one past `TrapKind::ALL`).
#[test]
fn encoding_models_reserve_exactly_the_rust_abort_labels() {
    let expected = format!(
        "def firstFree : Nat := {}\n",
        vesper::verified_codegen::FIRST_FREE_LABEL
    );
    assert_eq!(
        vesper::verified_codegen::FIRST_FREE_LABEL as usize,
        vesper::verified_codegen::TrapKind::ALL.len()
    );
    for path in [rv64_model(), a64_model(), x64_model()] {
        let source = std::fs::read_to_string(&path).expect("read an encoding model");
        assert!(
            strip_comments(&source).contains(&expected),
            "{} does not define {expected:?}",
            path.display()
        );
    }
}

#[test]
fn rust_x64_listing_covers_every_instruction_kind() {
    let listing = vesper::verified_codegen::x64_encoding_listing();
    assert_eq!(listing.lines().count(), 82);
    // and/or/xor rax, rcx
    assert!(listing.contains("bit and: 48 21 c8\n"));
    assert!(listing.contains("bit or: 48 09 c8\n"));
    assert!(listing.contains("bit xor: 48 31 c8\n"));
    // Zero and the last signed-byte frame word use disp8. The next word
    // needs disp32 because the byte 0x80 would sign-extend to a negative offset.
    for encoded in [
        "ld r0 s0: 48 8b 44 24 00\n",
        "st o15 r1: 48 89 4c 24 78\n",
        "ld r2 s16: 48 8b 94 24 80 00 00 00\n",
        "ld r2 i13: 48 8b 55 78\n",
        "st i14 r0: 48 89 85 80 00 00 00\n",
    ] {
        assert!(listing.contains(encoded), "missing {encoded}");
    }
    for encoded in [
        "li r0 0: b8 00 00 00 00\n",
        "li r1 4294967295: b9 ff ff ff ff\n",
        "li r2 4294967296: 48 ba 00 00 00 00 01 00 00 00\n",
        "li r0 18446744071562067967: 48 b8 ff ff ff 7f ff ff ff ff\n",
        "li r1 18446744071562067968: 48 c7 c1 00 00 00 80\n",
        "li r2 18446744073709551615: 48 c7 c2 ff ff ff ff\n",
    ] {
        assert!(listing.contains(encoded), "missing {encoded}");
    }
    // add rax, rcx; jb ovf (the abort exits sit at offset 0)
    assert!(listing.contains("addchk u: 48 01 c8 0f 82 f7 ff ff ff\n"));
    // The first function label is not an abort exit.
    assert!(listing.contains("jmp L4: e9 00 00 00 00\n"));
    // Milestone 8: mov r11d, HEAP_BASE; mov rax, [r11 + rcx*8 + 24].
    assert!(listing.contains("ldh 3: 41 bb 00 00 00 10 49 8b 84 cb 18 00 00 00\n"));
    // push rbp; mov rbp, rsp; test [rsp - 4096], esp; sub rsp, 8000
    assert!(
        listing.contains(
            "enter 1000 (windows): 55 48 89 e5 85 a4 24 00 f0 ff ff 48 81 ec 40 1f 00 00\n"
        )
    );
    assert!(listing.contains("leave (windows, frame 8000): 48 81 c4 40 1f 00 00 5d c3\n"));
}

#[test]
fn rust_rv64_listing_covers_every_instruction_kind() {
    let listing = vesper::verified_codegen::rv64_encoding_listing();
    assert_eq!(listing.lines().count(), 72);
    // and/or/xor a0, a0, a1
    assert!(listing.contains("bit and: 00b57533\n"));
    assert!(listing.contains("bit or: 00b56533\n"));
    assert!(listing.contains("bit xor: 00b54533\n"));
    assert!(listing.contains("li r0 18446744073709549568: 80000513\n"));
    assert!(listing.contains("li r1 2047: 7ff00593\n"));
    // Milestone 8: t0 := 1 << 28; t1 := a1 << 3; t0 += t1; ld a0, 24(t0).
    assert!(listing.contains("ldh 3: 00100293 01c29293 00359313 006282b3 0182b503\n"));
    // add a0,a0,a1; bgeu a0,a1,+8; j ovf (the abort exits sit at offset 0)
    assert!(listing.contains("addchk u: 00b50533 00b57463 ff9ff06f\n"));
    assert!(listing.contains("leave: 00040113 00013403 00813083 01010113 00008067\n"));
}

#[test]
fn rust_a64_listing_covers_every_instruction_kind() {
    let listing = vesper::verified_codegen::a64_encoding_listing();
    assert_eq!(listing.lines().count(), 73);
    // and/orr/eor x0, x0, x1
    assert!(listing.contains("bit and: 8a010000\n"));
    assert!(listing.contains("bit or: aa010000\n"));
    assert!(listing.contains("bit xor: ca010000\n"));
    assert!(listing.contains("li r0 0: d2800000\n"));
    assert!(listing.contains("li r1 65535: d29fffe1\n"));
    assert!(listing.contains("li r2 1311673391471656961: d2800022 f2e24682\n"));
    // Milestone 8: movz x16, #0x1000, lsl #16; add x16, x16, x1, lsl #3;
    // ldr x0, [x16, #24].
    assert!(listing.contains("ldh 3: d2a20010 8b010e10 f9400e00\n"));
    // adds x0, x0, x1; b.hs ovf (the abort exits sit at offset 0)
    assert!(listing.contains("addchk u: ab010000 54ffffe2\n"));
    // sub sp, sp, #1, lsl #12; sub sp, sp, #0xf40
    assert!(listing.contains("enter 1000: a9bf7bfd 910003fd d14007ff d13d03ff\n"));
    assert!(listing.contains("leave: 910003bf a8c17bfd d65f03c0\n"));
}

#[test]
fn rust_table_covers_every_row_kind() {
    let listing = vesper::verified_codegen::table_listing();
    assert_eq!(listing.lines().count(), 109);
    assert!(listing.contains("bitwise xor i64: ld r0 s1; ld r1 s2; bit xor; st s0 r0\n"));
    assert!(listing.contains("loadptr: ld r1 s1; ldh 3; st s0 r0\n"));
    assert!(listing.contains("storeptr: ld r1 s1; ld r0 s2; sth 3\n"));
    assert!(listing.contains("trap region: trap region\n"));
    // Milestone 7: a trap scope is one machine pseudo-instruction.
    assert!(listing.contains("scope: scope L9 L10\n"));
    assert!(listing.contains("farith div: ld r0 s1; ld r1 s2; fop div; st s0 r0\n"));
    assert!(listing.contains("fcompare ne: ld r0 s1; ld r1 s2; fcmp ne; st s0 r0\n"));
    assert!(listing.contains("fneg: ld r0 s1; fneg; st s0 r0\n"));
    assert!(
        listing
            .contains("arith div i64: ld r0 s1; ld r1 s2; trapzero; trapdivovf; div s; st s0 r0\n")
    );
    assert!(
        listing.contains(
            "wrapping mul u8: ld r0 s1; ld r1 s2; wrap mul; li r2 255; andr2; st s0 r0\n"
        )
    );
}

#[test]
fn lean_model_compiles_and_prints_the_rust_table() {
    let Ok(lean) = std::env::var("VESPER_LEAN") else {
        eprintln!("VESPER_LEAN unset; Lean compilation of VerifiedCodegen.lean skipped");
        return;
    };
    let source = std::fs::read_to_string(model()).expect("read the model");
    let names = theorems(&strip_comments(&source));
    let dir = scratch("lean");
    let file = dir.join("VerifiedCodegen.lean");
    std::fs::write(&file, &source).unwrap();
    let out = std::process::Command::new(&lean)
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .arg(&file)
        .output()
        .expect("spawn Lean");
    let _ = std::fs::remove_dir_all(&dir);
    let stdout = String::from_utf8(out.stdout).expect("UTF-8 output");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "Lean failed:\n{stdout}\n{stderr}");
    assert!(
        !stdout.contains("warning:") && !stdout.contains("error:"),
        "Lean diagnostics:\n{stdout}"
    );
    assert!(!stdout.contains("sorryAx"), "sorry in the axiom report");

    let table = stdout
        .split_once("BEGIN TABLE\n")
        .and_then(|(_, rest)| rest.split_once("END TABLE\n"))
        .map(|(t, _)| t)
        .expect("the Lean file prints the table");
    assert_eq!(
        table,
        vesper::verified_codegen::table_listing(),
        "the Lean selection table differs from the Rust one"
    );

    let audited = audit_axioms(&stdout);
    for t in &names {
        assert!(
            audited.contains(&format!("{NAMESPACE}.{t}")),
            "{t} has no axiom report"
        );
    }
}

/// Compile an encoding model (which imports `VerifiedCodegen`) and check
/// its printed listing against the Rust emitter's and its axiom report.
fn check_encoding_model(
    lean: &str,
    model_path: PathBuf,
    file_name: &str,
    namespace: &str,
    tag: &str,
    rust_listing: String,
) {
    let source = std::fs::read_to_string(model_path).expect("read the encoding model");
    let names = theorems(&strip_comments(&source));
    let dir = scratch(&tag.to_lowercase());
    let base = dir.join("VerifiedCodegen.lean");
    std::fs::write(&base, std::fs::read_to_string(model()).unwrap()).unwrap();
    let file = dir.join(file_name);
    std::fs::write(&file, &source).unwrap();
    let olean = std::process::Command::new(lean)
        .current_dir(&dir)
        .arg("-o")
        .arg(dir.join("VerifiedCodegen.olean"))
        .arg(&base)
        .output()
        .expect("spawn Lean");
    assert!(
        olean.status.success(),
        "Lean failed on VerifiedCodegen.lean ({}):\n{}\n{}",
        olean.status,
        String::from_utf8_lossy(&olean.stdout),
        String::from_utf8_lossy(&olean.stderr)
    );
    let out = std::process::Command::new(lean)
        .current_dir(&dir)
        .env("LEAN_PATH", &dir)
        .arg(&file)
        .output()
        .expect("spawn Lean");
    let _ = std::fs::remove_dir_all(&dir);
    let stdout = String::from_utf8(out.stdout).expect("UTF-8 output");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "Lean failed:\n{stdout}\n{stderr}");
    assert!(
        !stdout.contains("warning:") && !stdout.contains("error:"),
        "Lean diagnostics:\n{stdout}"
    );
    assert!(!stdout.contains("sorryAx"), "sorry in the axiom report");
    let words = stdout
        .split_once(&format!("BEGIN {tag}\n"))
        .and_then(|(_, rest)| rest.split_once(&format!("END {tag}\n")))
        .map(|(t, _)| t)
        .expect("the Lean file prints the listing");
    assert_eq!(
        words, rust_listing,
        "the Lean {tag} encoder differs from the Rust one"
    );
    let audited = audit_axioms(&stdout);
    for t in &names {
        assert!(
            audited.contains(&format!("{namespace}.{t}")),
            "{t} has no axiom report"
        );
    }
}

#[test]
fn lean_rv64_encoding_model_compiles_and_prints_the_rust_words() {
    let Ok(lean) = std::env::var("VESPER_LEAN") else {
        eprintln!("VESPER_LEAN unset; Lean compilation of CodegenRv64Encoding.lean skipped");
        return;
    };
    check_encoding_model(
        &lean,
        rv64_model(),
        "CodegenRv64Encoding.lean",
        RV64_NAMESPACE,
        "RV64",
        vesper::verified_codegen::rv64_encoding_listing(),
    );
}

#[test]
fn lean_a64_encoding_model_compiles_and_prints_the_rust_words() {
    let Ok(lean) = std::env::var("VESPER_LEAN") else {
        eprintln!("VESPER_LEAN unset; Lean compilation of CodegenA64Encoding.lean skipped");
        return;
    };
    check_encoding_model(
        &lean,
        a64_model(),
        "CodegenA64Encoding.lean",
        A64_NAMESPACE,
        "A64",
        vesper::verified_codegen::a64_encoding_listing(),
    );
}

#[test]
fn lean_x64_encoding_model_compiles_and_prints_the_rust_bytes() {
    let Ok(lean) = std::env::var("VESPER_LEAN") else {
        eprintln!("VESPER_LEAN unset; Lean compilation of CodegenX64Encoding.lean skipped");
        return;
    };
    check_encoding_model(
        &lean,
        x64_model(),
        "CodegenX64Encoding.lean",
        X64_NAMESPACE,
        "X64",
        vesper::verified_codegen::x64_encoding_listing(),
    );
}

/// Check actual linked function bodies for a nested call and caught overflow.
/// The Lean probe also modifies each nonempty row and checks its rejection.
#[test]
fn lean_checks_scoped_compiler_images() {
    use vesper::{check, parser, verified_codegen as vc};

    let Ok(lean) = std::env::var("VESPER_LEAN") else {
        eprintln!("VESPER_LEAN unset; scoped image replay skipped");
        return;
    };
    const SOURCE: &str = "fn add(a: u8, b: u8) -> u8 eff [Fail[ArithOverflow]] { a + b }
fn main() -> u8 { handle Fail[ArithOverflow] in { add(255, 1) } with { return value => value, raise(_, _) => 42, } }";
    let parsed = parser::parse(SOURCE);
    assert!(parsed.diagnostics.is_empty());
    let checked = check::check(&parsed.module);
    assert!(checked.diagnostics.is_empty());
    let dir = scratch("scoped-images");
    struct Cleanup(PathBuf);
    impl Drop for Cleanup {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let _cleanup = Cleanup(dir.clone());
    let mut images = Vec::new();
    for (name, target) in [
        ("arm", vc::Target::AARCH64_LINUX),
        ("x86", vc::Target::X86_64_LINUX),
        ("riscv", vc::Target::RISCV64_LINUX),
    ] {
        let mut options = vc::Options::new(target);
        options.optimize = false;
        let artifact = vc::compile(&checked.world, "main", &options).expect("compile scoped call");
        assert!(
            artifact.certificate.is_ok(),
            "missing certificate for {name}"
        );
        let image = dir.join(name);
        std::fs::write(&image, artifact.bytes).unwrap();
        images.push(image);
    }
    let models = model().parent().unwrap().to_owned();
    for module in [
        "VerifiedCodegen",
        "CodegenRv64Encoding",
        "CodegenRv64Semantics",
        "CodegenA64Encoding",
        "CodegenX64Encoding",
        "CodegenComposition",
        "CodegenControlFlow",
        "CodegenValidation",
        "CodegenFlowValidation",
        "CodegenFailScope",
        "CodegenCallEncoding",
        "CodegenFrameImage",
    ] {
        let file = format!("{module}.lean");
        std::fs::copy(models.join(&file), dir.join(&file)).unwrap();
        let out = std::process::Command::new(&lean)
            .current_dir(&dir)
            .env("LEAN_PATH", &dir)
            .args(["-j1", "-o", &format!("{module}.olean"), &file])
            .output()
            .expect("spawn Lean");
        assert!(
            out.status.success(),
            "{module} failed:\n{}\n{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
    }
    const PROBE: &str = include_str!("fixtures/verified_codegen/frame_image_probe.lean");
    std::fs::write(dir.join("Probe.lean"), PROBE).unwrap();
    let replay = std::process::Command::new(lean)
        .current_dir(&dir)
        .env("LEAN_PATH", &dir)
        .args(["-j1", "--run", "Probe.lean"])
        .args(images)
        .output()
        .expect("run the compiler image probe");
    assert!(
        replay.status.success(),
        "image check failed:\n{}\n{}",
        String::from_utf8_lossy(&replay.stdout),
        String::from_utf8_lossy(&replay.stderr)
    );
    eprint!("{}", String::from_utf8_lossy(&replay.stdout));
}
