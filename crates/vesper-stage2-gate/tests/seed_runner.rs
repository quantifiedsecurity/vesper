//! The bootstrap seed's C wasm runner (`bootstrap/seed/runner/vwasm.c`,
//! frozen, SH6 lane 2, #1397) against Wasmtime on what Stage 2 builds, with
//! no Rust compiler: stage A (today's `@vesper/stage2`, built by the
//! committed seed) builds every program. Moved from the root package's
//! tests/stage2_seed_runner.rs, whose programs the Rust wasm backend built
//! (#2861).
//!
//! - Every single-file program of the corpus (`tests/fixtures`, `examples`)
//!   with a parameterless `main` that stage A builds runs twice, on the
//!   component's core module: in Wasmtime's core-module API and in vwasm,
//!   with the same WASI 0.2 imports. The two must agree on trap versus
//!   return, the flat results (bit patterns), the bytes written to stdout
//!   and a digest of the whole linear memory after the call.
//! - The Stage 1 front end (packages/vesper-compiler), built by stage A and
//!   run by vwasm, computes every result bootstrap/stage1.lock records.
//! - Canonical ABI reentry with an allocator that grows memory on every
//!   call keeps live values.
mod support;
#[path = "support/vwasm.rs"]
mod vwasm;

use std::path::{Path, PathBuf};
use std::process::Command;
use support::packages::{build_compiler_package_probe, write_probe};
use support::{Compiler, fresh, repo, stage_a, with_large_stack};
use vwasm::{Outcome, build_runner, entry_export, vwasm_run};

/// Wasmtime fuel of one corpus program.
const FUEL: u64 = 20_000_000;
/// The corpus directories, relative to the repository.
const CORPUS_DIRS: [&str; 2] = ["tests/fixtures", "examples"];
/// The largest corpus source stage A is asked to build.
const MAX_CORPUS_BYTES: u64 = 1 << 20;
/// The fewest corpus programs that must be compared.
const MIN_COMPARED: usize = 50;

/// A package named `@vesper-test/<stem>` with no dependencies.
fn manifest(stem: &str) -> String {
    format!("[package]\nname = \"@vesper-test/{stem}\"\nversion = \"0.1.0\"\nedition = \"2026\"\n")
}

/// Builds `src` as the whole `src/lib.ves` of a package in `<dir>/wrap`.
fn build(compiler: &Compiler, dir: &Path, stem: &str, src: &str) -> Result<Vec<u8>, String> {
    write_probe(&dir.join("wrap"), &manifest(stem), src);
    build_compiler_package_probe(compiler, dir)
}

/// Every `.ves` file under the corpus directories, sorted, skipping
/// packages (a directory with a Loom.toml) and build output.
fn corpus_files() -> Vec<PathBuf> {
    fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        let mut entries: Vec<_> = entries.flatten().map(|e| e.path()).collect();
        entries.sort();
        for p in entries {
            if p.is_dir() {
                let name = p.file_name().unwrap_or_default().to_string_lossy();
                if !(name == "target" || name.starts_with('.') || p.join("Loom.toml").exists()) {
                    walk(&p, out);
                }
            } else if p.extension().is_some_and(|e| e == "ves") {
                out.push(p);
            }
        }
    }
    let mut out = vec![];
    for d in CORPUS_DIRS {
        walk(&repo().join(d), &mut out);
    }
    out
}

/// Whether `src` declares a parameterless `main` that returns.
fn eligible(src: &str) -> bool {
    src.contains("fn main() ") && !src.contains("fn main() -> Never")
}

#[test]
fn vwasm_matches_wasmtime_on_the_corpus() {
    with_large_stack(|| {
        let dir = fresh("vwasm-corpus");
        let runner = build_runner(&dir);
        let a = stage_a(&dir);
        let engine = vwasm::core_engine();
        let export = entry_export();
        let (mut compared, mut traps, mut fuel_skips, mut refused, mut imports) =
            (0usize, 0usize, 0usize, 0usize, 0usize);
        let mut diffs = vec![];
        for (tag, path) in corpus_files().into_iter().enumerate() {
            if std::fs::metadata(&path).map_or(true, |m| m.len() > MAX_CORPUS_BYTES) {
                continue;
            }
            let Ok(src) = std::fs::read_to_string(&path) else {
                continue;
            };
            if !eligible(&src) {
                continue;
            }
            let name = path
                .strip_prefix(repo())
                .unwrap_or(&path)
                .display()
                .to_string();
            let Ok(component) = build(&a, &dir, &format!("corpus-{tag}"), &src) else {
                refused += 1;
                continue;
            };
            let Some(core) = vwasm::first_core_module(&component) else {
                diffs.push(format!("{name}: the component holds no core module"));
                continue;
            };
            if !vwasm::imports_served(&engine, core) {
                imports += 1;
                continue;
            }
            let Some(expected) = vwasm::wasmtime_run(&engine, core, &export, FUEL) else {
                fuel_skips += 1;
                continue;
            };
            let got = vwasm_run(&runner, &dir, &component, &export, tag);
            if expected == Outcome::Trap {
                traps += 1;
            }
            compared += 1;
            if got != expected {
                diffs.push(format!("{name}: wasmtime {expected:?}, vwasm {got:?}"));
            }
        }
        eprintln!(
            "vwasm differential: {compared} runs compared ({traps} traps), {fuel_skips} over the fuel limit, {imports} with other imports, {refused} not built by stage A, {} differ",
            diffs.len()
        );
        let _ = std::fs::remove_dir_all(&dir);
        assert!(diffs.is_empty(), "{}", diffs.join("\n"));
        assert!(
            compared >= MIN_COMPARED,
            "too few programs compared: {compared}"
        );
    });
}

// ---- the Stage 1 front end, built to wasm, under the C runner ------------

/// The Stage 1 front-end sources, in bootstrap/stage1.rs's order.
const FRONTEND: [&str; 5] = [
    "packages/vesper-compiler/src/lexer.ves",
    "packages/vesper-compiler/src/cursor.ves",
    "packages/vesper-compiler/src/types_items.ves",
    "packages/vesper-compiler/src/expressions.ves",
    "packages/vesper-compiler/src/driver.ves",
];

/// The programs bootstrap/stage1.lock records.
const STAGE1_PROGRAMS: usize = 11;
/// The lock entry of the lexer's byte-class checksum (the others are CST
/// digests of bootstrap/corpus programs).
const BYTE_CLASSES: &str = "lexer-byte-classes";

/// bootstrap/stage1.rs's `source_module`: the input as `source_len()` and
/// `source_byte(i)`, in 64-byte leaves under eight-way nodes.
fn source_module(bytes: &[u8]) -> String {
    const EFFECTS: &str = "eff [Fail[RuntimeError], Fail[ArithOverflow]]";
    const LEAF: usize = 64;
    const FAN_OUT: usize = 8;
    fn tree(group: &[(String, usize)]) -> String {
        if group.len() == 1 {
            return format!("{}(i)", group[0].0);
        }
        let mid = group.len() / 2;
        format!(
            "if i < {} {{ {} }} else {{ {} }}",
            group[mid].1,
            tree(&group[..mid]),
            tree(&group[mid..])
        )
    }
    let mut out = String::from("\n");
    let mut nodes = Vec::new();
    for (k, chunk) in bytes.chunks(LEAF).enumerate() {
        let mut values: Vec<_> = chunk.iter().map(u8::to_string).collect();
        values.resize(LEAF, "0".into());
        let name = format!("source_leaf_{k}");
        out.push_str(&format!(
            "fn {name}(i: i64) -> i64 {EFFECTS} {{ ({})[i - {}] }}\n",
            values.join(","),
            k * LEAF
        ));
        nodes.push((name, k * LEAF));
    }
    let mut level = 0;
    while nodes.len() > 1 {
        let mut next = Vec::new();
        for (i, group) in nodes.chunks(FAN_OUT).enumerate() {
            let name = format!("source_node_{level}_{i}");
            out.push_str(&format!(
                "fn {name}(i: i64) -> i64 {EFFECTS} {{ {} }}\n",
                tree(group)
            ));
            next.push((name, group[0].1));
        }
        nodes = next;
        level += 1;
    }
    let top = nodes
        .first()
        .map_or_else(|| "-1".into(), |n| format!("{}(i)", n.0));
    let n = bytes.len();
    out.push_str(&format!(
        "fn source_len() -> i64 {{ {n} }}\n\
         fn source_byte(i: i64) -> i64 {{ if i < 0 || i >= {n} {{ -1 }} else {{ \
         handle Fail[ArithOverflow] in {{ handle Fail[RuntimeError] in {{ {top} }} with {{ \
         return v => v, raise(e, r) => -1, }} }} with {{ return v => v, raise(e, r) => -1, }} }} }}\n"
    ));
    out
}

/// driver.ves's `parse_main` without its `region parser_arena` block,
/// which stage A refuses (#2867); the parser allocates nothing, so the
/// region only bounds itself and the digest is the same. Call `parse_main`
/// once #2867 lands.
const PARSE_ENTRY: &str = "
fn gate_parse_main() -> i64 {
    handle Fail[ArithOverflow] in {
        handle Fail[Diag] in {
            parse_digest()
        } with {
            return value => value,
            raise(d, resume) => diag_code(d),
        }
    } with {
        return value => value,
        raise(overflow, resume) => -1 - 3 * 4294967296,
    }
}
";

/// `(name, result)` of every program in bootstrap/stage1.lock.
fn stage1_results() -> Vec<(String, i64)> {
    let lock = std::fs::read_to_string(repo().join("bootstrap/stage1.lock")).unwrap();
    let mut out = vec![];
    let mut name = None;
    for line in lock.lines() {
        if let Some(v) = line.strip_prefix("name = ") {
            name = Some(v.trim_matches('"').to_owned());
        } else if let Some(v) = line.strip_prefix("result = ") {
            out.push((name.take().unwrap(), v.parse().unwrap()));
        }
    }
    out
}

/// The Stage 1 front end (packages/vesper-compiler), built by stage A and
/// run by the C runner, computes every result that bootstrap/stage1.lock
/// records for the Cranelift build: the CST digest of each bootstrap corpus
/// program and the lexer's byte-class checksum. Stage 2's entry is `main`,
/// so each program gets one that returns its entry's `i64` as bits.
#[test]
fn stage1_front_end_runs_under_vwasm() {
    with_large_stack(|| {
        let root = repo();
        let dir = fresh("vwasm-stage1");
        let runner = build_runner(&dir);
        let a = stage_a(&dir);
        let frontend: Vec<String> = FRONTEND
            .iter()
            .map(|p| std::fs::read_to_string(root.join(p)).unwrap())
            .collect();
        let frontend = frontend.join("\n");
        let expected = stage1_results();
        assert_eq!(expected.len(), STAGE1_PROGRAMS, "stage1.lock programs");
        let mut failures = vec![];
        for (tag, (name, result)) in expected.iter().enumerate() {
            let (body, entry) = if name == BYTE_CLASSES {
                let probe =
                    std::fs::read_to_string(root.join("bootstrap/byte-class-probe.ves")).unwrap();
                (
                    format!("{frontend}{}{probe}", source_module(&[])),
                    "byte_class_probe",
                )
            } else {
                let source =
                    std::fs::read(root.join(format!("bootstrap/corpus/{name}.ves"))).unwrap();
                (
                    format!("{frontend}{}{PARSE_ENTRY}", source_module(&source)),
                    "gate_parse_main",
                )
            };
            let text = format!("{body}\npub fn main() -> u64 {{ wrapping_u64({entry}()) }}\n");
            let component = match build(&a, &dir, &format!("stage1-{tag}"), &text) {
                Ok(c) => c,
                Err(e) => {
                    failures.push(format!("{name}: stage A refused the front end: {e}"));
                    continue;
                }
            };
            match vwasm_run(&runner, &dir, &component, &entry_export(), tag) {
                Outcome::Ok { results, .. } if results == vec![*result as u64] => {}
                Outcome::Ok { results, .. } => {
                    failures.push(format!("{name}: vwasm {results:?}, stage1.lock {result}"))
                }
                Outcome::Trap => {
                    failures.push(format!("{name}: the front end trapped under vwasm"))
                }
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    });
}

/// Exercise canonical ABI reentry with an allocator that grows memory on
/// every call. A live local and operand must survive each host callback.
#[test]
fn wasi_arguments_survive_guest_memory_growth() {
    use wasm_encoder::{
        CodeSection, EntityType, ExportKind, ExportSection, Function, FunctionSection,
        ImportSection, Instruction as I, MemArg, MemorySection, MemoryType, Module, TypeSection,
        ValType::I32,
    };
    /// What `main` returns: 7 + 13 + b'a' + 2 (the argument list's count).
    const EXPECTED: &str = "119";
    /// vwasm's exit status for a usage or load error.
    const LOAD_ERROR: i32 = 2;

    let dir = fresh("vwasm-arguments");
    let runner = build_runner(&dir);
    let mut types = TypeSection::new();
    types.ty().function([I32], []);
    types.ty().function([I32; 4], [I32]);
    types.ty().function([], [I32]);

    let mut imports = ImportSection::new();
    imports.import(
        "wasi:cli/environment@0.2.0",
        "get-arguments",
        EntityType::Function(0),
    );
    let mut funcs = FunctionSection::new();
    funcs.function(1).function(2);
    let mut memory = MemorySection::new();
    memory.memory(MemoryType {
        minimum: 1,
        maximum: Some(4),
        memory64: false,
        shared: false,
        page_size_log2: None,
    });
    let mut exports = ExportSection::new();
    exports.export("cabi_realloc", ExportKind::Func, 1);
    exports.export("main", ExportKind::Func, 2);
    let mut alloc = Function::new([]);
    for op in [
        I::I32Const(1),
        I::MemoryGrow(0),
        I::I32Const(16),
        I::I32Shl,
        I::End,
    ] {
        alloc.instruction(&op);
    }
    let mut main = Function::new([(1, I32)]);
    let addr = MemArg {
        offset: 0,
        align: 0,
        memory_index: 0,
    };
    for op in [
        I::I32Const(7),
        I::LocalSet(0),
        I::I32Const(13),
        I::I32Const(0),
        I::Call(0),
        // Load the first byte of the first argument and add its list count.
        I::I32Const(0),
        I::I32Load(addr),
        I::I32Load(addr),
        I::I32Load8U(addr),
        I::I32Add,
        I::I32Const(4),
        I::I32Load(addr),
        I::I32Add,
        I::LocalGet(0),
        I::I32Add,
        I::End,
    ] {
        main.instruction(&op);
    }
    let mut code = CodeSection::new();
    code.function(&alloc).function(&main);
    let mut module = Module::new();
    module
        .section(&types)
        .section(&imports)
        .section(&funcs)
        .section(&memory)
        .section(&exports)
        .section(&code);
    let path = dir.join("arguments.wasm");
    std::fs::write(&path, module.finish()).unwrap();
    let result = Command::new(&runner)
        .args(["--arg", "a", "--arg", "", "--print"])
        .arg(&path)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&result.stdout).trim(), EXPECTED);

    // An import with the right name and the wrong type must fail at load.
    let mut invalid = Module::new();
    let mut types = TypeSection::new();
    types.ty().function([], []);
    invalid.section(&types).section(&imports);
    std::fs::write(&path, invalid.finish()).unwrap();
    let result = Command::new(runner)
        .arg("--dump")
        .arg(&path)
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(LOAD_ERROR));
    assert!(String::from_utf8_lossy(&result.stderr).contains("incorrect signature"));
    std::fs::remove_dir_all(dir).unwrap();
}
