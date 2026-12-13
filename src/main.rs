mod build_diagnostic;
mod build_viz;
mod doc_commands;
mod doctest_commands;
mod ebpf_commands;
mod fmt_commands;
mod forge_commands;
mod lib_commands;
mod lint_commands;
mod migrate_commands;
mod package_graph;
mod script_commands;
#[cfg(unix)]
mod script_signals;
#[cfg(windows)]
mod script_windows;
mod sim_host;
use vesper::tool_commands;
mod tool_facts;
mod tool_facts_bench;
mod tool_facts_fuzz;
mod tool_facts_lint;
mod verify_commands;
mod vsys_commands;

const DEFAULT_C_DRIVER: &str = "cc";
use build_viz::{BuildUi, Phase};
use std::{
    env, fs, io,
    path::PathBuf,
    process::{self, Command},
};
use vesper::check::fission::admission::{Admission, POOL_OPTION};
use vesper::{
    ast::Diagnostic, check, lean, lsp, native, optimize, parser, proof_commands, runtime::Runtime,
};

const HELP: &str = "Vesper — modal ownership and lexical effects\n\nUsage: vesper <command> [FILE|DIR] [options]   (most commands take one .ves file; check/run/jit/build/emit also take a package directory with a Loom.toml; see vesper <command> --help)\n\nCommands:\n  forge   Check and expand explicit source Expr macros (forge --help)\n  grammar Validate canonical protocol bytes and Arrow IPC\n  verify  Kernel-check formatter document models (--format), or refute a contract (--refute)\n  fuzz    Crucible fuzzing of a source function (fuzz --help)\n  migrate Lift C/Rust signatures or migrate Vesper modes (--call-modes, --usage-modes)\n  replay  Verify and replay a Chrono .vchrono bundle (replay --help)\n  ebpf    Pre-flight verify an eBPF program (ebpf check --help)\n  fmt     Format supported source without changing tokens/comments\n  highlight  Chroma semantic highlighting: --html, --ansi, --json, --css (highlight --help)\n  shot    Render an SVG or 1x-4x PNG code card (shot --help)\n  lint    Analyze checked source and validate supported fixes\n  doc     Generate checked API docs, heatmaps and a search bundle (doc --help)\n  test    Run unit tests, or run doctests with --doc\n  bench   Measure finite scalar source kernels (bench --help)\n  check   Check types, effects, ownership, and places\n  run     Execute with the one-shot effect stack machine\n  jit     Execute native code in process\n  build   Compile and link a native executable (-o <path>), or a C-ABI library (--lib)\n  emit    Emit cst, hir, ir, clif, object, lean, or interface (--emit <kind>)\n  resolve Resolve or validate a locked local Loom catalog\n  graph   Inspect a solution snapshot (see graph --help)\n  sbom    Emit a CycloneDX snapshot inventory (see sbom --help)\n  audit   Audit declared dependencies against local policies (see audit --help)\n  top     Inspect Pulse fiber telemetry and linear obligations (top --help)\n  publish Run offline release gates and publish to a local CAS (publish --help)\n  json    Validate bounded JSON documents (see json --help)\n  traceparent  Validate W3C TraceContext v00 (see traceparent --help)\n  simd    Run the native byte scanner (see simd --help)\n  proof-audit  Kernel-replay local Lean artifacts (see proof-audit --help)\n  attest  Verify and import configured-key signed artifacts (see attest --help)\n  cas     Ingest, verify and materialize local content (see cas --help)\n  semver  Compare baseline and candidate interface JSON files\n  lsp     Serve incremental diagnostics over stdio\n\nOptions:\n  -o <path>       Output file (stdout for textual output by default)\n  --emit <kind>   Output format (default: ir)\n  --package <id>  Interface namespace (@org/name or std/name)\n  --entry <name>  Entry function (default: main)\n  --include-tests  check/run/jit: enable test-only declarations\n  --fuel <steps>  Evaluation step limit (default: 10000000)\n  --target <triple>  Object/executable target (default: host)\n  --target-features <list>  With --target: CPU features to use, as Rust's names (ssse3,avx2,...; cargo's CARGO_CFG_TARGET_FEATURE)\n  --linker <path>    Linker for build (default: cc)\n  --link-search <dir>  build: a directory the linker searches for .vsys libraries (repeatable)\n  --codegen verified  build: direct verified code generator (scalar subset, no Cranelift)\n  --no-opt       Disable equality saturation (both optimizers)\n  --no-ast-opt   run/jit/emit: disable only the AST optimizer\n  --no-ir-opt    run/jit/emit: disable only the IR optimizer\n  --verify=<list>    Run Stage-5 verifiers on emitted Cranelift (const-time,stack,realtime,detfloat,all)\n  --verify-<name>    One verifier (--verify-const-time, --verify-stack, ...)\n  --verify-policy <file>  Verifier policy JSON (vesper.native-verifiers/1)\n  --lib          build: a C-ABI library object (--lib-name, --interface, --rust-binding, --rust-types, --instance f[T])\n  --tee          build: write the TDX RTMR / CCA REM measurement of the executable\n  --ui <mode>    build: auto, live, ansi, or simple (default: auto)\n  --simple       build: suppress progress output\n  --json         Machine-readable diagnostics\n  -h, --help     Show help\n  -V, --version  Show version\n";
const SCRIPT_HELP: &str = "\nScripts:\n  vesper [--aot | --jit | --sandbox] SCRIPT.ves [ARGS...]\n  vesper run [--aot | --jit | --sandbox] [--locked]\n             [--capability-ceiling LIST] SCRIPT.ves [-- ARGS...]\n  Sandbox options: --allow-read DIR, --allow-write DIR, --allow-env NAME, --fuel STEPS\n";
/// Stack for the CLI thread. The checker, parser and lowering recurse over
/// expression depth (bounded by their own budgets), and debug builds use large
/// frames. Windows gives the main thread only 1 MiB, which a 25-deep generic
/// call chain already exceeds, so run every command on a thread with an
/// explicit, platform-independent stack.
const CLI_STACK_BYTES: usize = 64 * 1024 * 1024;
/// The evaluation step limit when `--fuel` is not given.
const DEFAULT_FUEL: u64 = 10_000_000;
/// When diagnostics can't be rendered with source, the most printed raw.
const MAX_RAW_DIAGNOSTICS: usize = 128;
/// The longest diagnostic code printed raw, in chars.
const MAX_RAW_CODE_CHARS: usize = 128;
/// The longest diagnostic message printed raw, in chars.
const MAX_RAW_MESSAGE_CHARS: usize = 4096;

/// Commands the compiler binary runs itself; `tool_commands::TOOLS` and any
/// other `vesper-<name>` executable are dispatched before the CLI starts.
const COMPILER_COMMANDS: &[&str] = &[
    "build",
    "check",
    "doc",
    "ebpf",
    "emit",
    "fmt",
    "forge",
    "graph",
    "jit",
    "lint",
    "lsp",
    "proof-audit",
    "run",
    "sim-host",
    "test",
    tool_facts::COMMAND,
    "verify",
];

fn main() {
    if let Some(code) = dispatch_tool() {
        process::exit(code);
    }
    let argv: Vec<_> = env::args_os().skip(1).collect();
    let result = run_cli_thread(script_commands::uses_script_entry(&argv));
    match result {
        Ok(Ok(())) => {}
        Ok(Err(e)) => {
            eprintln!("vesper: {e}");
            process::exit(1);
        }
        Err(panic) => std::panic::resume_unwind(panic),
    }
}

fn run_cli_thread(script: bool) -> std::thread::Result<Result<(), String>> {
    #[cfg(unix)]
    let guard = if script {
        match script_signals::SignalMask::block_exit_signals() {
            Ok(mask) => Some(mask),
            Err(error) => return Ok(Err(format!("cannot set script signal mask: {error}"))),
        }
    } else {
        None
    };
    #[cfg(unix)]
    let previous = guard.as_ref().map(script_signals::SignalMask::previous);
    #[cfg(not(unix))]
    let _ = script;
    // A JIT script must be able to defer SIGINT and SIGTERM while it
    // owns pipeline children. Only the CLI thread can receive them.
    std::thread::Builder::new()
        .name("vesper".to_owned())
        .stack_size(CLI_STACK_BYTES)
        .spawn(move || {
            #[cfg(unix)]
            if let Some(mask) = previous {
                script_signals::SignalMask::restore(&mask)
                    .map_err(|error| format!("cannot restore script signal mask: {error}"))?;
            }
            cli()
        })
        .expect("spawn the vesper CLI thread")
        .join()
}

fn dispatch_tool() -> Option<i32> {
    tool_commands::dispatch(|c| {
        COMPILER_COMMANDS.contains(&c)
            || c == "migrate"
                && env::args_os().nth(2).is_some_and(|arg| {
                    arg == migrate_commands::CALL_MODES || arg == migrate_commands::USAGE_MODES
                })
            || c == "resolve"
                && env::args_os()
                    .nth(2)
                    .is_some_and(|arg| script_commands::is_embed_flag(&arg))
            || !tool_commands::TOOLS.contains(&c)
                && script_commands::path_is_script(std::path::Path::new(c))
    })
}
fn format_version_banner() -> String {
    format!(
        "  \\\\    //   vesper {} (stage3-ddc)\n   \\\\  //    target: {}-{} (cranelift + lean4)\n    \\\\||/    modes: copy <= affine <= linear | 0 sorryAx\n     \\/\n",
        env!("CARGO_PKG_VERSION"),
        env::consts::ARCH,
        env::consts::OS,
    )
}

fn cli() -> Result<(), String> {
    let mut ui = BuildUi::default();
    let result = cli_with_build_ui(&mut ui);
    ui.finish(result.is_ok());
    result
}

fn cli_with_build_ui(ui: &mut BuildUi) -> Result<(), String> {
    let raw_args: Vec<_> = env::args_os().skip(1).collect();
    if script_commands::uses_script_entry(&raw_args)
        && let Some(code) = script_commands::execute(&raw_args)?
    {
        process::exit(code);
    }
    let mut args = env::args().skip(1).peekable();
    let Some(command) = args.next() else {
        print!("{HELP}{SCRIPT_HELP}");
        return Ok(());
    };
    if command == "--help" || command == "-h" {
        print!("{HELP}{SCRIPT_HELP}");
        return Ok(());
    }
    if command == "--version" || command == "-V" {
        print!("{}", format_version_banner());
        return Ok(());
    }
    if command == "fmt" {
        return fmt_commands::run(args.collect());
    }
    if command == "ebpf" {
        return ebpf_commands::run(args.collect());
    }
    if command == "verify" {
        let args: Vec<String> = args.collect();
        if args.iter().any(|a| a == "--refute") {
            // Counterexample search links Crucible: the `vesper-refute` tool.
            let args: Vec<std::ffi::OsString> = args.into_iter().map(Into::into).collect();
            let status = tool_commands::run(tool_commands::REFUTE_TOOL, &args)?;
            process::exit(tool_commands::exit_code(status));
        }
        return verify_commands::run(args);
    }
    if command == "forge" {
        return forge_commands::run(args.collect());
    }
    if command == "migrate" {
        return migrate_commands::run(args.collect());
    }
    if command == "lint" {
        return lint_commands::run(args.collect());
    }
    if command == "test" {
        let args: Vec<_> = args.collect();
        if args.iter().any(|arg| arg == tool_commands::SIM_OPTION) {
            let args: Vec<_> = args.into_iter().map(std::ffi::OsString::from).collect();
            let status = tool_commands::run(tool_commands::SIM_TOOL, &args)?;
            process::exit(tool_commands::exit_code(status));
        }
        return doctest_commands::run(args);
    }
    if command == "doc" || command == "proof-audit" && doc_commands::publishes_evidence(&raw_args) {
        let status = doc_commands::run(&raw_args)?;
        process::exit(tool_commands::exit_code(status));
    }
    if command == "proof-audit" {
        return proof_commands::run(args.collect());
    }
    if command == tool_facts::COMMAND {
        return tool_facts::run(args.collect());
    }
    if command == "graph" {
        return package_graph::run(args.collect());
    }
    if command == "lsp" {
        return lsp::serve(io::BufReader::new(io::stdin()), io::stdout());
    }
    // Hidden: the evaluator behind `vesper-sim` (crates/vesper-sim-session).
    if command == "sim-host" {
        return sim_host::serve_stdio();
    }
    if !matches!(command.as_str(), "check" | "run" | "jit" | "build" | "emit") {
        return Err(format!("unknown command '{command}'; see --help"));
    }
    let mut input = None;
    let mut output = None;
    let mut format = "ir".to_string();
    let mut entry = "main".to_string();
    let mut include_tests = false;
    let mut fuel = DEFAULT_FUEL;
    let mut escrow_pool = None;
    let mut json = false;
    let mut build_ui = None;
    let mut simple_build_ui = false;
    // `opt` is the IR optimizer (evaluator, JIT and backends); `ast_opt` the
    // AST optimizer that runs before them. `--no-opt` turns off both.
    let mut opt = true;
    let mut ast_opt = true;
    let mut split_opt = false;
    let mut target = None;
    let mut target_features = None;
    let mut linker = String::from(DEFAULT_C_DRIVER);
    let mut link_search: Vec<PathBuf> = vec![];
    let mut package = None;
    let mut verifiers = std::collections::BTreeSet::new();
    let mut verifier_policy: Option<PathBuf> = None;
    let mut tee_measure = false;
    let mut codegen = None;
    let mut lib = lib_commands::LibFlags::default();
    while let Some(a) = args.next() {
        if let Some(v) = vesper::native_verifiers::NativeVerifier::from_flag(&a) {
            verifiers.insert(v);
            continue;
        }
        if let Some(list) = a.strip_prefix("--verify=") {
            verifiers.extend(vesper::native_verifiers::parse_verifier_list(list)?);
            continue;
        }
        if let Some(mode) = a.strip_prefix("--ui=") {
            if build_ui.as_deref() != Some("simple") {
                build_ui = Some(mode.to_owned());
            }
            continue;
        }
        match a.as_str() {
            POOL_OPTION if command == "check" => {
                let mut number = || {
                    args.next()
                        .and_then(|n| n.parse::<u64>().ok())
                        .ok_or("--escrow-pool requires <max-concurrent-fibers> <capacity-bytes>")
                };
                escrow_pool = Some((number()?, number()?));
            }
            "-o" => output = Some(PathBuf::from(args.next().ok_or("-o requires a path")?)),
            "--emit" => format = args.next().ok_or("--emit requires a format")?,
            "--entry" => entry = args.next().ok_or("--entry requires a name")?,
            "--include-tests" => include_tests = true,
            "--fuel" => {
                fuel = args
                    .next()
                    .ok_or("--fuel requires a positive integer")?
                    .parse()
                    .map_err(|_| "invalid fuel value")?
            }
            "--json" => json = true,
            "--simple" => simple_build_ui = true,
            "--ui" => {
                let mode = args.next().ok_or(build_viz::INVALID_UI)?;
                if build_ui.as_deref() != Some("simple") {
                    build_ui = Some(mode);
                }
            }
            "--no-opt" => {
                opt = false;
                ast_opt = false;
            }
            "--no-ast-opt" => {
                ast_opt = false;
                split_opt = true;
            }
            "--no-ir-opt" => {
                opt = false;
                split_opt = true;
            }
            "--verify-policy" => {
                verifier_policy = Some(PathBuf::from(
                    args.next().ok_or("--verify-policy requires a path")?,
                ))
            }
            "--tee" => tee_measure = true,
            "--codegen" => codegen = Some(args.next().ok_or("--codegen requires a backend")?),
            "--target" => target = Some(args.next().ok_or("--target requires a target triple")?),
            "--target-features" => {
                target_features = Some(
                    args.next()
                        .ok_or("--target-features requires a comma-separated list")?,
                )
            }
            "--linker" => linker = args.next().ok_or("--linker requires a path")?,
            "--link-search" => link_search.push(PathBuf::from(
                args.next().ok_or("--link-search requires a directory")?,
            )),
            "--package" => {
                package = Some(
                    args.next()
                        .ok_or("--package requires a package namespace")?,
                )
            }
            "--help" | "-h" => {
                print!("{HELP}{SCRIPT_HELP}");
                return Ok(());
            }
            "--" if matches!(command.as_str(), "run" | "jit") && input.is_some() => break,
            _ if lib.flag(&a, &mut args)? => {}
            _ if a.starts_with('-') => return Err(format!("unknown option '{a}'")),
            _ => {
                if input.replace(a).is_some() {
                    return Err("only one input module is supported".into());
                }
            }
        }
    }
    if split_opt && !matches!(command.as_str(), "run" | "jit" | "emit") {
        return Err("--no-ast-opt and --no-ir-opt require run, jit or emit".into());
    }
    if include_tests && !matches!(command.as_str(), "check" | "run" | "jit") {
        return Err("--include-tests requires check, run, or jit".into());
    }
    if target.is_some()
        && !(command == "build"
            || command == "emit" && matches!(format.as_str(), "object" | "clif"))
    {
        return Err("--target requires build or emit --emit object/clif".into());
    }
    if let Some(features) = &target_features {
        if target.is_none() {
            return Err("--target-features requires --target".into());
        }
        vesper::native::set_target_features(features);
    }
    let build_ui = if simple_build_ui {
        Some("simple")
    } else {
        build_ui.as_deref()
    };
    if let Some(mode) = build_ui {
        if command != "build" {
            return Err("--ui and --simple require build".into());
        }
        if !matches!(mode, "auto" | "live" | "ansi" | "simple") {
            return Err(build_viz::INVALID_UI.into());
        }
    }
    let native_output =
        command == "build" || command == "emit" && matches!(format.as_str(), "object" | "clif");
    if (!verifiers.is_empty() || verifier_policy.is_some()) && !native_output {
        return Err("--verify flags require build or emit --emit object/clif".into());
    }
    if verifier_policy.is_some() && verifiers.is_empty() {
        return Err("--verify-policy requires --verify=<list> or a --verify-<name> flag".into());
    }
    if codegen.is_some() && command != "build" {
        return Err("--codegen requires build".into());
    }
    if tee_measure && command != "build" {
        return Err("--tee requires build".into());
    }
    if package.is_some() && !(command == "emit" && format == "interface") {
        return Err("--package requires emit --emit interface".into());
    }
    let input = input.ok_or("missing source file; see --help")?;
    if command == "build" {
        *ui = BuildUi::new(build_ui, json);
        ui.start();
        ui.phase(Phase::Graph);
    }
    // Lane F0: a directory with a Loom.toml is a package; its modules and
    // path dependencies are assembled into one module (`vesper::packages`).
    let input_path = std::path::Path::new(&input);
    let mut native_dependencies = None;
    let mut script_source = None;
    let mut loaded = if vesper::packages::is_package(input_path) {
        if command == "emit" && format == "cst" {
            return Err("--emit cst takes one source file, not a package".into());
        }
        if target.as_deref() == Some("bpf") {
            return Err("--target bpf takes one source file, not a package".into());
        }
        let path = std::path::Path::new(&input);
        let loading =
            vesper::packages::read_for_target(path, target.as_deref(), include_tests, false)?;
        if command == "build"
            && opt
            && target.is_none()
            && codegen.is_none()
            && !lib.enabled
            && !lib.any_option()
            && verifiers.is_empty()
            && verifier_policy.is_none()
            && !tee_measure
            && native::code_cache_root().is_some()
        {
            native_dependencies = Some(loading.native_dependencies());
        }
        let assembled = loading.assemble();
        if !assembled.ok() {
            package_diagnostics(
                &assembled,
                &assembled.diagnostics,
                json,
                ui.diagnostic_dawn(),
            );
            return Err(format!(
                "{} package error(s)",
                assembled.diagnostics.len() + assembled.manifest_errors.len()
            ));
        }
        if ui.enabled() {
            let packages: std::collections::BTreeSet<_> = assembled
                .sources
                .files
                .iter()
                .filter_map(|file| file.id.as_ref().map(|id| id.package.as_str()))
                .collect();
            let files = assembled.sources.files.len();
            ui.metric(
                Phase::Graph,
                packages.len() as u64,
                &format!("packages, {files} source files"),
            );
        }
        if !assembled.vsys.is_empty() {
            ui.metric(
                Phase::Graph,
                assembled.vsys.len() as u64,
                "Bridge declarations",
            );
        }
        Some(assembled)
    } else {
        let source = fs::read_to_string(input_path).map_err(|e| format!("{input}: {e}"))?;
        let assembled = if matches!(command.as_str(), "check" | "build")
            && target.as_deref() != Some("bpf")
            && script_commands::is_script_source(&source)
        {
            let front = vesper::packages::script::Frontmatter::read(&source)
                .map_err(|e| format!("{input}: {e}"))?;
            let script = vesper::packages::script::load(
                input_path,
                &source,
                front,
                vesper::packages::script::LoadOptions {
                    target: target.as_deref(),
                    include_tests,
                    ..Default::default()
                },
            )
            .map_err(|e| format!("{input}: {e}"))?;
            if !script.package.ok() {
                package_diagnostics(
                    &script.package,
                    &script.package.diagnostics,
                    json,
                    ui.diagnostic_dawn(),
                );
                return Err("script package failed to load".into());
            }
            script_commands::check(&script, json, target.as_deref())?;
            Some(script.package)
        } else {
            None
        };
        script_source = Some(source);
        assembled
    };
    let package_module = loaded.as_mut().map(|p| std::mem::take(&mut p.module));
    let original = std::cell::LazyCell::new(|| match &loaded {
        Some(p) => p.sources.combined(),
        None => script_source.expect("source was read for a single file"),
    });
    if command == "build" && target.as_deref() == Some("bpf") {
        ui.phase(Phase::Codegen);
        // Compiler eBPF target (§27): verified BPF ELF object with BTF.
        let summary =
            vesper::ebpf_backend::build_command(&input, &original, &entry, output.as_deref())?;
        print!("{summary}");
        return Ok(());
    }
    if ui.enabled() && package_module.is_none() {
        ui.metric(Phase::Parse, original.len() as u64, "source bytes");
    } else {
        ui.phase(Phase::Parse);
    }
    let (expanded, mut module, source_map) = match package_module {
        Some(module) => (None, module, Vec::new()),
        None if command == "emit" && format == "cst" => {
            let core = parser::parse(&original);
            let syntax = if core.diagnostics.is_empty() {
                core.syntax()
            } else if let Ok(surface) =
                parser::parse_surface_with_limits(&original, Default::default())
                && surface.diagnostics.is_empty()
            {
                surface.syntax()
            } else {
                diagnostics(
                    &input,
                    &original,
                    &core.diagnostics,
                    json,
                    ui.diagnostic_dawn(),
                );
                core.syntax()
            };
            return write(output, format!("{syntax:#?}\n").as_bytes());
        }
        None => {
            let (source, parsed, source_map) =
                vesper::forge_frontend::parse_compiler_ast(&original, include_tests).map_err(
                    |diagnostic| {
                        diagnostics(
                            &input,
                            &original,
                            std::slice::from_ref(&diagnostic),
                            json,
                            ui.diagnostic_dawn(),
                        );
                        format!("{}: {}", diagnostic.code, diagnostic.message)
                    },
                )?;
            if !parsed.diagnostics.is_empty() {
                compiler_diagnostics(
                    &input,
                    &original,
                    &parsed.diagnostics,
                    &source_map,
                    json,
                    ui.diagnostic_dawn(),
                );
                return Err(format!("{} syntax error(s)", parsed.diagnostics.len()));
            }
            (Some(source), parsed.module, source_map)
        }
    };
    let source = || expanded.as_deref().unwrap_or_else(|| original.as_str());
    // `.vsys` libraries the loaded packages carry (`[package] vsys`).
    let package_vsys = loaded.as_ref().map_or(&[][..], |p| &p.vsys[..]);
    ui.metric(Phase::Parse, module.items.len() as u64, "parsed items");
    if !package_vsys.is_empty() && !(lib.enabled || lib.any_option()) {
        // Programs over package-carried imports check and run only through
        // the Bridge lowering (#1150).
        let p = loaded.as_ref().expect("package_vsys comes from a package");
        ui.phase(Phase::Check);
        return vsys_commands::run(vsys_commands::Command {
            command: &command,
            format: &format,
            package: p,
            module: &module,
            entry: &entry,
            output,
            target: target.as_deref(),
            optimize: opt,
            linker: &linker,
            link_search: &link_search,
            json,
            ui,
            exclusive: !verifiers.is_empty()
                || verifier_policy.is_some()
                || tee_measure
                || codegen.is_some(),
        });
    }
    let previous_build = native_dependencies.as_ref().and_then(|deps| {
        if entry != "main" {
            return None;
        }
        script_commands::PackageBuild::open(&module, loaded.as_ref()?, deps)
    });
    if let Some(objects) = previous_build.as_ref().and_then(|build| {
        build.load().or_else(|| {
            build.load_rechecked(&module, loaded.as_ref()?, native_dependencies.as_ref()?)
        })
    }) {
        let path = output.unwrap_or_else(|| PathBuf::from("a.out"));
        ui.metric(
            Phase::Graph,
            objects.paths.len() as u64,
            "objects from package build cache",
        );
        link_native_executable(&objects.paths, &path, &linker, None, ui)?;
        ui.artifact(&path);
        println!("built {}", path.display());
        return Ok(());
    }
    let report_success = || {
        if json {
            println!("[]");
        } else {
            println!("checked {input}");
        }
        Ok(())
    };
    let check_cache = if command == "check"
        && escrow_pool.is_none()
        && loaded.is_some()
        && !lib.enabled
        && !lib.any_option()
    {
        script_commands::PackageCheck::open(&module, target.as_deref(), target_features.as_deref())
    } else {
        None
    };
    if check_cache.as_ref().is_some_and(|cache| cache.hit()) {
        return report_success();
    }
    let retain_ir = command == "emit" && matches!(format.as_str(), "ir" | "object" | "clif")
        || command == "build" && codegen.is_none() && !lib.enabled && !lib.any_option();
    ui.phase(Phase::Check);
    let mut checked = check::CheckedCompilation::new(&module, retain_ir);
    // A library with `.vsys` imports checks only through the Bridge
    // lowering, which the export path below runs.
    let sugar_rejection = checked
        .diagnostics
        .iter()
        .any(|d| matches!(d.code.as_str(), "E0143" | "E0144"));
    if !checked.diagnostics.is_empty()
        && (sugar_rejection || !lib.needs_module(source, !package_vsys.is_empty()))
    {
        match &loaded {
            Some(p) => {
                let localized: Vec<_> = checked
                    .diagnostics
                    .iter()
                    .map(|d| p.sources.localize(d))
                    .collect();
                package_diagnostics(p, &localized, json, ui.diagnostic_dawn());
            }
            None => compiler_diagnostics(
                &input,
                &original,
                &checked.diagnostics,
                &source_map,
                json,
                ui.diagnostic_dawn(),
            ),
        }
        return Err(format!("{} semantic error(s)", checked.diagnostics.len()));
    }
    if lib.enabled || lib.any_option() {
        ui.phase(Phase::Export);
        // Export checks its own module with the native ABI directives.
        drop(checked);
        // Exports are the root module's `pub` functions. Items of package
        // submodules and dependencies are renamed (`SourceMap::qualified`)
        // and stay internal for now. The module is compiled again by the
        // export path, which adds generic-instance wrappers and checks
        // `.vsys` imports through the Bridge lowering (export ABI v2, #898).
        let public = module
            .public_items
            .iter()
            .filter(|n| {
                loaded
                    .as_ref()
                    .is_none_or(|p| !p.sources.qualified.contains_key(*n))
            })
            .cloned()
            .collect();
        // `@export` directives belong to the root package's root module
        // (`src/lib.ves`), which is not file 0 when another source sorts
        // first. Other files are blanked so their directives, written
        // against their own names, do not apply. The length is kept, since
        // the export path places generated code past the end.
        let directives_source = match &loaded {
            Some(p) => export_directives_source(p)?,
            None => source().to_owned(),
        };
        let foreign = loaded.is_some() && lib.needs_module(source, !package_vsys.is_empty());
        let diagnostic_module = foreign.then(|| module.clone());
        let built = lib.build(
            &command,
            module,
            &public,
            &input,
            &directives_source,
            package_vsys,
            output,
            target.as_deref(),
            opt,
            json,
            !verifiers.is_empty() || verifier_policy.is_some() || tee_measure || codegen.is_some(),
        );
        // A package that imports `.vsys` libraries is checked by the export
        // path, whose errors carry offsets into the combined sources. On
        // failure, check it again through the Bridge lowering to report each
        // diagnostic at its own file and line.
        if let Err(export_error) = &built
            && let (Some(p), Some(module)) = (&loaded, diagnostic_module)
            && let Some(ds) =
                foreign_package_diagnostics(p, &module, &directives_source, target.as_deref())
        {
            package_diagnostics(p, &ds, json, ui.diagnostic_dawn());
            // The Bridge re-check runs on the unchecked module, so it can
            // report a type it never computed (`unknown type`) instead of
            // the failure the export path hit (a native body decline, #5717).
            // Keep the export path's own message beside it.
            return Err(format!(
                "{} semantic error(s); the export path reported: {export_error}",
                ds.len()
            ));
        }
        let exported = built?;
        ui.metric(Phase::Export, exported as u64, "exported functions");
        return Ok(());
    }
    ui.metric(
        Phase::Check,
        checked.world.functions.len() as u64,
        "checked functions",
    );
    if command == "check" {
        if let Some((fibers, capacity)) = escrow_pool {
            Admission::for_worker(&checked.world, &entry, fibers, capacity)?;
        }
        if let Some(cache) = check_cache {
            cache.record();
        }
        return report_success();
    }
    if command == "emit" && format == "interface" {
        // A package directory exports under its manifest name by default.
        let package = package
            .or_else(|| loaded.as_ref().map(|p| p.package.clone()))
            .ok_or("interface export requires --package @org/name or std/name")?;
        let interface = vesper::interface::export(&checked.world, &package)?;
        let bytes = serde_json::to_vec_pretty(&interface).map_err(|e| e.to_string())?;
        return if let Some(path) = output {
            vesper::atomic_file::atomic_write(&path, &bytes)
        } else {
            write(None, &bytes)
        };
    }
    if !ast_opt && !opt {
        ui.no_optimization();
    }
    if ast_opt {
        ui.phase(Phase::Optimize);
        let stats = optimize::optimize_with_stats(&mut module, &checked.expression_types);
        ui.metric(Phase::Optimize, stats.rewrites, "accepted rewrites");
        if stats.rewrites != 0 || stats.annotations != 0 {
            checked = check::CheckedCompilation::new(&module, retain_ir);
            if !checked.diagnostics.is_empty() {
                return Err(format!(
                    "optimizer validation failed: {:?}",
                    checked.diagnostics
                ));
            }
        }
    }

    let session = if command == "build" || (command == "emit" && format == "object") {
        native::session::pulse_bindings(&checked.world, &entry)
    } else {
        None
    };
    if session.is_some()
        && (!verifiers.is_empty()
            || verifier_policy.is_some()
            || !vesper::native_verifiers::capability_verifiers(&checked.world).is_empty())
    {
        return Err("native verification is unavailable for Pulse sessions".into());
    }
    match command.as_str() {
        "run" => {
            let f = checked
                .world
                .functions
                .get(&entry)
                .ok_or("missing entry function")?;
            if !f.params.is_empty() {
                return Err("entry function must take no arguments".into());
            }
            if f.effects
                .instances
                .iter()
                .any(|e| !check::fission::is_grade(e))
                || f.effects.tail.is_some()
            {
                return Err("entry must handle all effects".into());
            }
            let mut runtime = Runtime::new(&checked.world);
            runtime.fuel = fuel;
            runtime.optimize = opt;
            println!("{}", runtime.run(&entry, vec![])?);
        }
        "jit" => println!("{}", native::jit_with_options(&checked.world, &entry, opt)?),
        // Wave-eight lane 2: the direct verified code generator (§42).
        "build" if codegen.is_some() => {
            ui.phase(Phase::Codegen);
            if codegen.as_deref() != Some(vesper::verified_codegen::CODEGEN) {
                return Err("--codegen accepts only 'verified'".into());
            }
            if !verifiers.is_empty() || verifier_policy.is_some() || tee_measure {
                return Err("--verify and --tee do not apply to --codegen verified".into());
            }
            vesper::dyn_trait::refuse(&checked.world, "verified code generator")
                .map_err(|d| format!("{}: {}", d.code, d.message))?;
            let path = output.unwrap_or_else(|| PathBuf::from("a.out"));
            ui.park();
            let summary = vesper::verified_codegen::build_command(
                &checked.world,
                &entry,
                target.as_deref(),
                opt,
                &linker,
                &path,
            )?;
            ui.artifact(&path);
            println!("{summary}");
        }
        // Wave-seven lane 25: `--target wasm32-wasip2` builds a component.
        "build" if target.as_deref() == Some(vesper::wasm_backend::TARGET) => {
            ui.phase(Phase::Codegen);
            if !verifiers.is_empty() || verifier_policy.is_some() || tee_measure {
                return Err("--verify and --tee apply to native targets only".into());
            }
            vesper::wasm_backend::check_dynamic_objects(&checked.world)
                .map_err(|d| format!("{}: {}", d.code, d.message))?;
            let options = vesper::wasm_backend::WasmOptions {
                optimize: opt,
                ..Default::default()
            };
            let artifact = vesper::wasm_backend::compile_checked(&mut checked, &entry, &options)
                .map_err(|e| e.to_string())?;
            let path = output.unwrap_or_else(|| PathBuf::from("a.wasm"));
            artifact.write_component(&path, opt)?;
            ui.artifact(&path);
            println!(
                "built {} ({} component)",
                path.display(),
                vesper::wasm_backend::TARGET
            );
        }
        // #592: a bare-metal triple links a freestanding image for QEMU `virt`.
        "build"
            if target
                .as_deref()
                .is_some_and(native::freestanding::command::is_target) =>
        {
            ui.phase(Phase::Codegen);
            if !verifiers.is_empty()
                || verifier_policy.is_some()
                || tee_measure
                || target_features.is_some()
                || linker != DEFAULT_C_DRIVER
                || !link_search.is_empty()
            {
                return Err(native::freestanding::command::UNUSED_FLAGS.into());
            }
            let triple = target.as_deref().unwrap_or_default();
            ui.park();
            let summary = native::freestanding::command::build_command(
                &checked.world,
                &entry,
                triple,
                opt,
                output.as_deref(),
            )?;
            ui.artifact(output.as_deref().unwrap_or_else(|| {
                std::path::Path::new(native::freestanding::command::DEFAULT_OUTPUT)
            }));
            println!("{summary}");
        }
        "build" => {
            ui.phase(Phase::Codegen);
            if entry != "main" {
                return Err("build currently requires entry 'main'".into());
            }
            let f = checked
                .world
                .functions
                .get("main")
                .ok_or("missing main function")?;
            if !f.params.is_empty()
                || !(session.is_some()
                    || vesper::numeric::is_integer_name(f.result.name())
                    || matches!(f.result.name(), "Unit" | ""))
            {
                return Err(
                    "executable main must take no arguments and return an integer or Unit".into(),
                );
            }
            let path = output.unwrap_or_else(|| PathBuf::from("a.out"));
            if let Some(bindings) = session {
                let runtime = native::session::runtime_path().map_err(|e| e.to_string())?;
                let explicit = (linker != DEFAULT_C_DRIVER).then(|| std::path::Path::new(&linker));
                native::session::build_executable(
                    &checked.world,
                    &entry,
                    &bindings,
                    &runtime,
                    &path,
                    native::session::ExecutableOptions {
                        target: target.as_deref(),
                        linker: explicit,
                        optimize: opt,
                    },
                )
                .map_err(|e| e.to_string())?;
                ui.artifact(&path);
                println!("built {}", path.display());
                if tee_measure {
                    measure_tee(&path)?;
                }
                return Ok(());
            }
            let partition = native_dependencies.as_ref().and_then(|deps| {
                deps.aot_partition(
                    &module,
                    &loaded.as_ref()?.sources,
                    &checked.world,
                    &Default::default(),
                )
            });
            if let Some(objects) = partition.as_ref().and_then(|p| {
                script_commands::package_link_objects(p, &checked.world, previous_build.as_ref())
            }) {
                link_native_executable(&objects.paths, &path, &linker, None, ui)?;
            } else {
                let object = path.with_extension("vesper.o");
                let (bytes, _) = native_code(
                    checked.ir_input(),
                    &entry,
                    target.as_deref(),
                    (opt, NativeArtifact::Executable),
                    &verifiers,
                    verifier_policy.as_deref(),
                    (&input, source, ui),
                )?;
                ui.metric(Phase::Codegen, bytes.len() as u64, "object bytes");
                fs::write(&object, bytes).map_err(|e| e.to_string())?;
                link_native_executable(
                    std::slice::from_ref(&object),
                    &path,
                    &linker,
                    target.as_deref(),
                    ui,
                )?;
                fs::remove_file(&object).map_err(|e| e.to_string())?;
            }
            ui.artifact(&path);
            println!("built {}", path.display());
            if tee_measure {
                measure_tee(&path)?;
            }
        }
        "emit" => match format.as_str() {
            "hir" => write(
                output,
                serde_json::to_string_pretty(&module)
                    .map_err(|e| e.to_string())?
                    .as_bytes(),
            )?,
            "ir" => write(
                output,
                serde_json::to_string_pretty(&checked.take_ir(opt)?)
                    .map_err(|e| e.to_string())?
                    .as_bytes(),
            )?,
            "lean" => write(output, lean::extract(&checked.world)?.as_bytes())?,
            "object" => {
                let path = output.ok_or("object output requires -o <path>")?;
                if let Some(bindings) = session {
                    let bytes = native::session::executable_object(
                        &checked.world,
                        &entry,
                        &bindings,
                        target.as_deref(),
                        opt,
                    )
                    .map_err(|e| e.to_string())?;
                    return vesper::atomic_file::atomic_write(&path, &bytes);
                }
                let (bytes, _) = native_code(
                    checked.ir_input(),
                    &entry,
                    target.as_deref(),
                    (opt, NativeArtifact::Object),
                    &verifiers,
                    verifier_policy.as_deref(),
                    (&input, source, ui),
                )?;
                fs::write(path, bytes).map_err(|e| e.to_string())?;
            }
            "clif" => {
                let (_, clif) = native_code(
                    checked.ir_input(),
                    &entry,
                    target.as_deref(),
                    (opt, NativeArtifact::Clif),
                    &verifiers,
                    verifier_policy.as_deref(),
                    (&input, source, ui),
                )?;
                write(output, clif.as_bytes())?;
            }
            _ => return Err(format!("unknown output format '{format}'")),
        },
        _ => unreachable!(),
    }
    Ok(())
}
enum NativeArtifact {
    Executable,
    Object,
    Clif,
}

/// Object bytes and optional CLIF for `entry`, with native verification
/// when requested by the command or by capability effects.
fn native_code<'a>(
    input: check::IrInput<'_>,
    entry: &str,
    target: Option<&str>,
    (opt, artifact): (bool, NativeArtifact),
    verifiers: &std::collections::BTreeSet<vesper::native_verifiers::NativeVerifier>,
    policy: Option<&std::path::Path>,
    (file, source, ui): (&str, impl FnOnce() -> &'a str, &BuildUi),
) -> Result<(Vec<u8>, String), String> {
    // Capability effects (`eff [ConstTime]`, ...) imply their verifiers
    // even without a flag (lane 24).
    let options = native::CodegenOptions {
        emit_clif_text: matches!(artifact, NativeArtifact::Clif),
        function_sections: matches!(artifact, NativeArtifact::Executable),
        ..Default::default()
    };
    let world = input.world();
    if verifiers.is_empty() && vesper::native_verifiers::capability_verifiers(world).is_empty() {
        return ui.watch_workers(|| {
            native::object_from_input(input, entry, target, opt, None, None, options)
        });
    }
    ui.phase(Phase::Verify);
    let policy = match policy {
        Some(path) => vesper::native_verifiers::NativeVerifierPolicy::parse(
            &fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?,
        )?,
        None => vesper::native_verifiers::NativeVerifierPolicy {
            schema: vesper::native_verifiers::POLICY_SCHEMA.into(),
            ..Default::default()
        },
    };
    let (bytes, clif, report) = vesper::native_verifiers::verify_native_with_options(
        world, entry, target, opt, verifiers, &policy, options,
    )?;
    let source = source();
    let dawn = ui.diagnostic_dawn();
    let rendered =
        vesper::native_verifiers::render_with_excerpts(&report, file, source, |offset| {
            dawn.and_then(|light| build_diagnostic::verifier_excerpt(source, offset, light))
        });
    if !rendered.is_empty() {
        ui.park();
        eprint!("{rendered}");
    }
    if ui.enabled() {
        for verifier in &report.verifiers {
            let findings = report
                .findings
                .iter()
                .filter(|finding| finding.verifier == *verifier)
                .count();
            ui.metric(
                Phase::Verify,
                findings as u64,
                &format!("{} findings", verifier.name()),
            );
        }
    }
    if !report.accepted() {
        ui.metric(
            Phase::Verify,
            report.findings.len() as u64,
            "verifier findings",
        );
        return Err(format!(
            "{} native verifier finding(s)",
            report.findings.len()
        ));
    }
    let names: Vec<_> = report.verifiers.iter().map(|v| v.name()).collect();
    ui.metric(Phase::Verify, report.functions as u64, "verified functions");
    ui.park();
    eprintln!(
        "verified {} emitted function(s): {}",
        report.functions,
        names.join(", ")
    );
    Ok((bytes, clif))
}
fn link_native_executable(
    objects: &[PathBuf],
    path: &std::path::Path,
    linker: &str,
    target: Option<&str>,
    ui: &BuildUi,
) -> Result<(), String> {
    if native::windows::is_windows_target(target) {
        let explicit = (linker != DEFAULT_C_DRIVER).then(|| std::path::Path::new(linker));
        ui.phase(Phase::Link);
        ui.park();
        native::windows::link(objects, path, explicit).map_err(|e| e.to_string())?;
        return Ok(());
    }
    let mut command = host_linker(linker);
    let driver = if linker == DEFAULT_C_DRIVER {
        command
            .get_args()
            .find_map(|arg| arg.to_str()?.strip_prefix("-fuse-ld="))
            .unwrap_or(DEFAULT_C_DRIVER)
    } else {
        "configured linker"
    };
    ui.metric(
        Phase::Link,
        objects.len() as u64,
        &format!("objects via {driver}"),
    );
    ui.park();
    command.args(objects);
    #[cfg(any(
        all(
            target_os = "linux",
            any(target_arch = "x86_64", target_arch = "aarch64")
        ),
        all(target_os = "macos", target_arch = "aarch64"),
        all(windows, target_arch = "x86_64")
    ))]
    if let Some(archive) = vesper::native_handlers::runtime_archive() {
        use object::{Object, ObjectSymbol};
        let needs_runtime = objects.iter().any(|file| {
            fs::read(file).is_ok_and(|bytes| {
                object::File::parse(&*bytes).is_ok_and(|object| {
                    object.symbols().any(|symbol| {
                        symbol.is_undefined()
                            && symbol.name() == Ok(vesper::native_handlers::runtime::RUN)
                    })
                })
            })
        });
        if needs_runtime {
            command.arg(archive).args(["-ldl", "-lpthread"]);
        }
    }
    let status = command
        .arg("-o")
        .arg(path)
        .arg("-lm")
        .status()
        .map_err(|e| format!("could not invoke native linker '{linker}': {e}"))?;
    if !status.success() {
        return Err("native linker failed".into());
    }
    Ok(())
}

/// Link hosted native objects with the system compiler driver. Check the
/// driver's actual selection, since an installed linker can still be
/// unsupported by that driver.
fn host_linker(driver: &str) -> Command {
    use std::{process::Stdio, sync::OnceLock};
    const FAST_LINKERS: [&str; 3] = ["mold", "lld", "wild"];
    static DEFAULT_LINKER: OnceLock<Option<String>> = OnceLock::new();

    let mut cmd = Command::new(driver);
    if driver == DEFAULT_C_DRIVER {
        if cfg!(target_os = "macos") {
            cmd.arg("-Wl,-dead_strip");
        } else if cfg!(target_os = "linux") {
            cmd.arg("-Wl,--gc-sections");
            if let Some(flag) = DEFAULT_LINKER.get_or_init(|| {
                FAST_LINKERS.iter().find_map(|name| {
                    let flag = format!("-fuse-ld={name}");
                    Command::new(DEFAULT_C_DRIVER)
                        .args([flag.as_str(), "-Wl,--version"])
                        .stdout(Stdio::null())
                        .stderr(Stdio::null())
                        .status()
                        .is_ok_and(|status| status.success())
                        .then_some(flag)
                })
            }) {
                cmd.arg(flag);
            }
        }
    }
    cmd
}

fn write(path: Option<PathBuf>, bytes: &[u8]) -> Result<(), String> {
    if let Some(path) = path {
        fs::write(path, bytes).map_err(|e| e.to_string())
    } else {
        use io::Write;
        io::stdout()
            .lock()
            .write_all(bytes)
            .map_err(|e| e.to_string())
    }
}
/// Package diagnostics: manifest errors, then each file's diagnostics
/// rendered against that file (JSON adds a `file` member).
fn package_diagnostics(
    package: &vesper::packages::Assembled,
    ds: &[vesper::packages::PackageDiagnostic],
    json: bool,
    dawn: Option<bool>,
) {
    let files = &package.sources.files;
    let file_name = |d: &vesper::packages::PackageDiagnostic| {
        d.file.map_or("Loom.toml", |f| files[f].display.as_str())
    };
    if json {
        let mut out = vec![];
        for (file, d) in &package.manifest_errors {
            let mut v = serde_json::to_value(d).unwrap_or_default();
            v["file"] = serde_json::Value::String(file.clone());
            out.push(v);
        }
        for d in ds {
            let d = package.sources.for_display(d);
            let mut v = serde_json::to_value(&d.diagnostic).unwrap_or_default();
            v["file"] = serde_json::Value::String(file_name(&d).to_owned());
            out.push(v);
        }
        println!("{}", serde_json::Value::Array(out));
        return;
    }
    for (file, d) in &package.manifest_errors {
        eprintln!("error[{}]: {} ({file})", d.code, d.message);
    }
    for d in ds {
        let d = package.sources.for_display(d);
        match d.file {
            Some(f) => diagnostics(
                &files[f].display,
                &files[f].text,
                std::slice::from_ref(&d.diagnostic),
                false,
                dawn,
            ),
            None => eprintln!("error[{}]: {}", d.diagnostic.code, d.diagnostic.message),
        }
    }
}
fn compiler_diagnostics(
    file: &str,
    source: &str,
    errors: &[Diagnostic],
    map: &[vesper::forge_frontend::SourceMapSegment],
    json: bool,
    dawn: Option<bool>,
) {
    if map.is_empty() {
        diagnostics(file, source, errors, json, dawn);
    } else {
        let mapped: Vec<_> = errors
            .iter()
            .cloned()
            .map(|d| vesper::forge_frontend::original_diagnostic(map, d))
            .collect();
        diagnostics(file, source, &mapped, json, dawn);
    }
}

fn diagnostics(file: &str, source: &str, ds: &[Diagnostic], json: bool, dawn: Option<bool>) {
    if json {
        println!("{}", serde_json::to_string(ds).unwrap());
        return;
    }
    let rendered = (|| {
        if source.len() > vesper_span::Limits::HARD.max_source_bytes {
            return Err("source exceeds the 1 MiB diagnostic display profile".into());
        }
        let index =
            vesper_span::LineIndex::new(std::sync::Arc::from(source), vesper_span::Limits::HARD)
                .map_err(|error| error.to_string())?;
        vesper_diagnostics::prepare(&index, ds, vesper_diagnostics::Limits::HARD)
            .and_then(|prepared| prepared.terminal(file))
            .map_err(|error| error.to_string())
    })();
    match rendered {
        Ok(bytes) => {
            use io::Write;
            let styled = dawn
                .and_then(|light| build_diagnostic::color_diagnostic(&bytes, source, ds, light));
            let _ = io::stderr()
                .lock()
                .write_all(styled.as_deref().unwrap_or(&bytes));
        }
        Err(reason) => {
            // Compiler errors remain errors when source presentation is outside
            // its profile. These are raw byte offsets, never clamped squiggles.
            eprintln!("diagnostic source rendering unavailable: {reason}");
            for diagnostic in ds.iter().take(MAX_RAW_DIAGNOSTICS) {
                let code: String = diagnostic.code.chars().take(MAX_RAW_CODE_CHARS).collect();
                let message: String = diagnostic
                    .message
                    .chars()
                    .take(MAX_RAW_MESSAGE_CHARS)
                    .collect();
                eprintln!(
                    "{code}: {message} (UTF-8 bytes {}..{})",
                    diagnostic.span.start, diagnostic.span.end
                );
            }
            if ds.len() > MAX_RAW_DIAGNOSTICS {
                eprintln!(
                    "{} additional compiler errors exceed the display profile",
                    ds.len() - MAX_RAW_DIAGNOSTICS
                );
            }
        }
    }
}

/// The Bridge lowering's diagnostics for a package that imports `.vsys`
/// libraries, mapped to their files; `None` when the failure was not a
/// located source error (the export path's own message stands).
fn foreign_package_diagnostics(
    p: &vesper::packages::Assembled,
    module: &vesper::ast::Module,
    directives_source: &str,
    target: Option<&str>,
) -> Option<Vec<vesper::packages::PackageDiagnostic>> {
    let mut directives =
        vesper::native::export::Directives::parse(directives_source, target).ok()?;
    directives.add_packages(&p.vsys, target).ok()?;
    let mut imports = vesper::ffi_lowering::Imports::new();
    for v in &directives.vsys {
        imports.add(&v.source, v.handler).ok()?;
    }
    let error = vesper::ffi_lowering::check_module(module, &imports).err()?;
    let mut ds: Vec<Diagnostic> = error.diagnostics.clone();
    if let Some(span) = &error.span {
        // Bridge errors have a kind, not a diagnostic code.
        ds.push(Diagnostic::new(
            "bridge",
            format!("{:?}: {}", error.kind, error.message),
            span.clone(),
        ));
    }
    if ds.is_empty() {
        return None;
    }
    Some(ds.iter().map(|d| p.sources.localize(d)).collect())
}

/// The package source the export path reads `@export` directives from:
/// every file in load order, with the root package's root module kept and
/// every other file blanked to spaces (lengths are kept, so offsets past the
/// end still line up).
///
/// `// @export abi N` names no item, so it is also read, with a warning,
/// from the root package's other files: ports placed it in the file that
/// sorted first while directives were read from file 0. `instance` and
/// `vsys` directives name items and are an error outside the root module.
fn export_directives_source(p: &vesper::packages::Assembled) -> Result<String, String> {
    let root = p.root_module.unwrap_or(0);
    let root_shown = p
        .sources
        .files
        .get(root)
        .map(|f| f.display.clone())
        .unwrap_or_default();
    // Only one `abi` directive is forwarded: the root module's, else the
    // first one found in another file (ports that named it in every file
    // would otherwise name it twice).
    let mut abi_seen = p.sources.files.get(root).is_some_and(|f| {
        vesper::native::export::directives::source_directives(&f.text)
            .iter()
            .any(|row| row.text.starts_with("abi"))
    });
    let mut out = String::new();
    for (i, f) in p.sources.files.iter().enumerate() {
        if i == root {
            out.push_str(&f.text);
        } else if p.root_package_files.contains(&i) {
            if !vesper_syntax::export_attrs::extract(&f.text).is_empty() {
                return Err(format!(
                    "{}: @export attributes belong in the root module {root_shown}",
                    f.display,
                ));
            }
            for line in f.text.split_inclusive('\n') {
                let body = line.trim_end_matches(['\n', '\r']);
                let directive = body.trim_start().strip_prefix("// @export");
                match directive.map(str::trim) {
                    Some(rest) if rest.starts_with("abi") => {
                        eprintln!(
                            "warning: {}: `// @export {rest}` belongs in the root module {root_shown}; \
                             it is read from here for now",
                            f.display
                        );
                        if abi_seen {
                            out.push_str(&" ".repeat(body.len()));
                            out.push_str(&line[body.len()..]);
                        } else {
                            abi_seen = true;
                            out.push_str(line);
                        }
                    }
                    Some(rest) => {
                        return Err(format!(
                            "{}: `// @export {rest}` is outside the root module; \
                             @export directives are read from {root_shown}",
                            f.display
                        ));
                    }
                    None => {
                        out.push_str(&" ".repeat(body.len()));
                        out.push_str(&line[body.len()..]);
                    }
                }
            }
        } else {
            out.push_str(&" ".repeat(f.text.len()));
        }
        out.push('\n');
    }
    Ok(out)
}

/// `build --tee`: the `vesper-tee` tool measures the executable, so Aegis
/// stays out of the compiler's closure (SH0 lane 2).
fn measure_tee(path: &std::path::Path) -> Result<(), String> {
    let status = tool_commands::run(
        tool_commands::TEE_TOOL,
        &["measure".into(), path.as_os_str().to_owned()],
    )?;
    if status.success() {
        Ok(())
    } else {
        Err(format!(
            "vesper-tee could not measure {} (exit {})",
            path.display(),
            tool_commands::exit_code(status)
        ))
    }
}
