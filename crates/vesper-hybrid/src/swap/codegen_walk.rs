// The native walk's `register_locals` plan, entry plans (entry blocks and
// internal conventions) and block plans (gap lane 11, #1509), from
// `modules/codegen_walk`, through the `register_locals`, `entry_plans`,
// `export_plans` and `block_plan` hooks.

use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

#[rustfmt::skip]
#[allow(clippy::all)]
#[path = "../../port/codegen_walk.rs"]
mod codegen_walk_binding;

// The native walk swap's encoder and decoder (#1509), shared with
// tests/self_host_native_walk.rs.
#[path = "../../../../tests/common/native_walk_words.rs"]
mod native_walk_words;

// `@vesper/codegen-calls`' input encoder, for the `entry_plans` swap (#1509
// parts 3b and 4a), shared with tests/self_host_native_walk_frame.rs.
#[path = "../../../../tests/common/codegen_calls_words.rs"]
mod codegen_calls_words;

// The word encoders read the shared ones through `super::`.
use super::{Registry, Swap, check_words, env_off, ir_words, on, pass};

/// `register_locals` plans answered by Vesper (`@vesper/native-walk`), and declined.
static WALK_CALLS: AtomicU64 = AtomicU64::new(0);
static WALK_DECLINED: AtomicU64 = AtomicU64::new(0);
/// Entry compiles whose entry-block plans came from Vesper, and declined.
static FRAME_CALLS: AtomicU64 = AtomicU64::new(0);
static FRAME_DECLINED: AtomicU64 = AtomicU64::new(0);
/// Graphs whose block plan came from Vesper, and declined.
static BLOCK_CALLS: AtomicU64 = AtomicU64::new(0);
static BLOCK_DECLINED: AtomicU64 = AtomicU64::new(0);
/// `vesper build` objects the Vesper driver asked @vesper/native-lib for
/// (`driver_exe_request` made a request), and those that fell back to
/// Rust's code generator because native-lib refused (#1894).
pub(crate) static DRIVER_NATIVE_REQUESTS: AtomicU64 = AtomicU64::new(0);
pub(crate) static DRIVER_NATIVE_FALLBACKS: AtomicU64 = AtomicU64::new(0);

/// The `register_locals` hook of `vesper::codegen_swap` from `modules/codegen_walk`
/// (#1509): `@vesper/native-walk` decides which scalar/parameter locals stay in
/// Cranelift SSA variables. Non-encodable graphs decline to Rust.
fn vesper_register_locals(
    world: &vesper::check::World,
    f: &vesper::ir::FunctionIr,
    generics: &std::collections::BTreeMap<String, vesper::ast::Type>,
    nested: bool,
) -> Option<std::collections::BTreeSet<String>> {
    let Some(bytes) = native_walk_words::function_input(world, f, generics, nested) else {
        WALK_DECLINED.fetch_add(1, Relaxed);
        return None;
    };
    let words = codegen_walk_binding::register_locals_words(&bytes);
    WALK_CALLS.fetch_add(1, Relaxed);
    Some(native_walk_words::decode_register_locals(&words))
}

/// The `entry_plans` hook of `vesper::codegen_swap` from `modules/codegen_walk`
/// (#1509 parts 3b and 4a): `@vesper/native-walk` plans each instance's
/// entry block and internal convention for one entry compile. Worlds the calls input cannot encode, and tasks
/// the package refuses, decline to Rust.
fn vesper_entry_plans(
    world: &vesper::check::World,
    program: &vesper::ir::Program,
    entry: &str,
    optimize: bool,
    trace: bool,
) -> Option<vesper::native::EntryPlans> {
    let flags = optimize as u64 | (trace as u64) << 1;
    let plans =
        codegen_calls_words::calls_input_flags(world, program, &[(entry.to_string(), flags)])
            .and_then(|bytes| {
                native_walk_words::decode_entry_plans(&codegen_walk_binding::frame_plans_words(
                    &bytes,
                ))
            });
    match plans {
        Some(_) => FRAME_CALLS.fetch_add(1, Relaxed),
        None => FRAME_DECLINED.fetch_add(1, Relaxed),
    };
    plans
}

// The request header of @vesper/native-lib's executable mode for the
// Vesper driver (#1894): `object_isa_optimized`'s flags, the object's module
// name, and one export, the entry under the C runtime's `main`
// (packages/vesper-exe-builder `request_of`).
const EXE_FLAGS: &str = "enable_llvm_abi_extensions=true;is_pic=true";
const EXE_SPEED_FLAG: &str = ";opt_level=speed";
const EXE_NAN_FLAG: &str = ";enable_nan_canonicalization=true";
const EXE_MODULE_NAME: &str = "vesper";
const EXE_ENTRY: &str = "main";
// The OS part of a Windows triple: Rust links COFF objects its own way
// (`native::windows::object`).
const WINDOWS_OS: &str = "windows";
// Whether the request asks for the CLIF text of the object's functions
// (`emit --emit clif`) or not (`build`, `emit --emit object`).
const EXE_KEEP_CLIF: u64 = 1;
const EXE_DROP_CLIF: u64 = 0;
// Instructions carry their source locations (`CodegenOptions::default()`).
const EXE_SOURCE_LOCATIONS: u64 = 1;
// The request names one export: the entry.
const EXE_EXPORTS: u64 = 1;
// The calls task flag of an optimized entry (@vesper/codegen-calls `Task`).
const TASK_OPTIMIZE: u64 = 1;
// The opt-out switch of the executable path, `=0` for Rust's object (the
// baseline of scripts/ci/flip-gate/driver-native.json).
const DRIVER_NATIVE_SWITCH: &str = "VESPER_HYBRID_DRIVER_NATIVE";
// `emit --emit clif` answers from @vesper/native-lib only when this is
// `1`, until its differential over the corpus has run green (#4557).
const DRIVER_CLIF_SWITCH: &str = "VESPER_HYBRID_DRIVER_CLIF";

/// The @vesper/native-lib executable request the Vesper driver builds the
/// object of `vesper build` and `vesper emit --format object` from
/// (`native_exe_object` in packages/vesper-driver-passes/src/native.ves, #1894): the
/// target triple (empty for the host), the ISA flags, the module name, no
/// CLIF text kept, source locations on, the entry exported as `main`, then
/// the calls input of the entry's first lowering. `None` leaves the build
/// to Rust: an entry other than an effect-free `main`, a world the walk
/// path does not cover (traces, a Windows target, an `inout` parameter,
/// whose calls @vesper/native-lib does not lower as Rust does yet, or
/// explicit `--target-features`, which native-lib's ISA does not read), a
/// calls input that does not encode, an or-pattern arm (see
/// `has_or_pattern`), or `VESPER_HYBRID_DRIVER_NATIVE=0`
/// (the baseline; the path cleared its flip gate, driver-native.json).
pub(crate) fn driver_exe_request(
    world: &vesper::check::World,
    entry: &str,
    target: Option<&str>,
    optimize: bool,
    target_features: bool,
    keep_clif: bool,
) -> Option<Vec<u8>> {
    if env_off(DRIVER_NATIVE_SWITCH) || target_features || entry != EXE_ENTRY {
        return None;
    }
    if keep_clif && std::env::var(DRIVER_CLIF_SWITCH).as_deref() != Ok("1") {
        return None;
    }
    let f = world.functions.get(entry)?;
    if !f.effects.instances.is_empty()
        || f.effects.tail.is_some()
        || vesper::trace_effects::active(world)
        || target.map_or(cfg!(windows), |t| t.contains(WINDOWS_OS))
        || world
            .functions
            .values()
            .any(|g| g.params.iter().any(|p| p.pass == vesper::ast::Pass::Inout))
    {
        return None;
    }
    if has_or_pattern(world) {
        return None;
    }
    let program = vesper::ir::lower_world(world);
    let task = if optimize { TASK_OPTIMIZE } else { 0 };
    let calls =
        codegen_calls_words::calls_input_flags(world, &program, &[(entry.to_string(), task)])?;
    let mut flags = String::from(EXE_FLAGS);
    if optimize {
        flags.push_str(EXE_SPEED_FLAG);
    }
    if vesper::native::needs_nan_canonicalization(world) {
        flags.push_str(EXE_NAN_FLAG);
    }
    let mut q = vec![];
    let word = |q: &mut Vec<u8>, w: u64| q.extend(w.to_le_bytes());
    let bytes = |q: &mut Vec<u8>, b: &[u8]| {
        q.extend((b.len() as u64).to_le_bytes());
        q.extend(b);
    };
    bytes(&mut q, target.unwrap_or("").as_bytes());
    bytes(&mut q, flags.as_bytes());
    bytes(&mut q, EXE_MODULE_NAME.as_bytes());
    word(
        &mut q,
        if keep_clif {
            EXE_KEEP_CLIF
        } else {
            EXE_DROP_CLIF
        },
    );
    word(&mut q, EXE_SOURCE_LOCATIONS);
    word(&mut q, EXE_EXPORTS);
    bytes(&mut q, entry.as_bytes());
    bytes(&mut q, EXE_ENTRY.as_bytes());
    bytes(&mut q, &calls);
    Some(q)
}

/// Whether any function of `world` matches with an or-pattern arm.
/// @vesper/native-lib's object for its guarded dispatch rows differs from
/// Rust's (no frame slot for the scrutinee), so such a world goes to Rust.
fn has_or_pattern(world: &vesper::check::World) -> bool {
    let mut found = false;
    for body in world.functions.values().filter_map(|f| f.body.as_ref()) {
        vesper::lean::visit_exprs(body, &mut |e| {
            if let vesper::ast::ExprKind::Match { arms, .. } = &e.kind {
                found |= arms.iter().any(|(p, _)| p.has_alternatives());
            }
        });
    }
    found
}

/// The `export_plans` hook (#1509 part 5): one library task whose roots are
/// the exports (flags 4 on the first, 8 on the rest).
fn vesper_export_plans(
    world: &vesper::check::World,
    program: &vesper::ir::Program,
    roots: &[&str],
    optimize: bool,
) -> Option<vesper::native::EntryPlans> {
    let tasks = library_tasks(roots, optimize);
    let plans = codegen_calls_words::calls_input_flags(world, program, &tasks).and_then(|bytes| {
        native_walk_words::decode_entry_plans(&codegen_walk_binding::frame_plans_words(&bytes))
    });
    match plans {
        Some(_) => FRAME_CALLS.fetch_add(1, Relaxed),
        None => FRAME_DECLINED.fetch_add(1, Relaxed),
    };
    plans
}

/// The `block_plan` hook (#2094, part 6a): one graph's block order, cyclic
/// blocks and early seals from its successor lists. A graph the package
/// declines (a successor out of range) goes to Rust.
fn vesper_block_plan(targets: &[Vec<usize>]) -> Option<vesper::native::BlockPlan> {
    let words =
        codegen_walk_binding::block_plan_words(&native_walk_words::block_targets_input(targets));
    let plan = native_walk_words::decode_block_plan(&words, targets.len());
    match plan {
        Some(_) => BLOCK_CALLS.fetch_add(1, Relaxed),
        None => BLOCK_DECLINED.fetch_add(1, Relaxed),
    };
    plan
}

/// The calls tasks of a library build over `roots`.
fn library_tasks(roots: &[&str], optimize: bool) -> Vec<(String, u64)> {
    roots
        .iter()
        .enumerate()
        .map(|(i, r)| (r.to_string(), optimize as u64 | if i == 0 { 4 } else { 8 }))
        .collect()
}

/// The flip-gate rows of this file's swaps (`swaps::on`).
pub(super) const SWAPS: &[Swap] = &[
    pass("register_locals", "native-walk-register-locals", "#5012"),
    pass("entry_plans", "native-walk", "#2056"),
    pass("export_plans", "native-walk", "#2056"),
    pass("block_plan", "block-plan", "#2617"),
];

pub(super) fn register(r: &mut Registry) {
    if on("register_locals") && !env_off("VESPER_HYBRID_WALK") {
        r.codegen.register_locals = Some(vesper_register_locals);
    }
    if on("entry_plans") && !env_off("VESPER_HYBRID_WALK") {
        r.codegen.entry_plans = Some(vesper_entry_plans);
    }
    if on("export_plans") && !env_off("VESPER_HYBRID_WALK") {
        r.codegen.export_plans = Some(vesper_export_plans);
    }
    if on("block_plan") && !env_off("VESPER_HYBRID_WALK") {
        r.codegen.block_plan = Some(vesper_block_plan);
    }
}

pub(super) fn report() {
    eprintln!(
        "vesper-hybrid: native walk planned register locals {} times from Vesper ({} declined)",
        WALK_CALLS.load(Relaxed),
        WALK_DECLINED.load(Relaxed),
    );
    eprintln!(
        "vesper-hybrid: native walk planned entry blocks for {} compiles from Vesper ({} declined)",
        FRAME_CALLS.load(Relaxed),
        FRAME_DECLINED.load(Relaxed),
    );
    eprintln!(
        "vesper-hybrid: native walk planned blocks for {} graphs from Vesper ({} declined)",
        BLOCK_CALLS.load(Relaxed),
        BLOCK_DECLINED.load(Relaxed),
    );
    eprintln!(
        "vesper-hybrid: driver built {} native objects with @vesper/native-lib ({} fell back to Rust)",
        DRIVER_NATIVE_REQUESTS.load(Relaxed) - DRIVER_NATIVE_FALLBACKS.load(Relaxed),
        DRIVER_NATIVE_FALLBACKS.load(Relaxed),
    );
}
