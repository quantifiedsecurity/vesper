pub use vesper_core::{ast, numeric};
#[cfg(not(target_arch = "wasm32"))]
pub use vesper_pulse::frames;
#[cfg(target_os = "linux")]
pub use vesper_pulse::{io_driver, scheduler};
pub use vesper_syntax::{lexer, parser, test_attrs};
#[cfg(not(target_arch = "wasm32"))]
pub mod anvil_hash;
#[cfg(not(target_arch = "wasm32"))]
pub mod anvil_sim;
pub mod arrays;
#[cfg(not(target_arch = "wasm32"))]
pub mod atomic_file;
pub mod atomics;
pub mod bounds_hoist;
pub mod capability_effects;
pub mod check;
#[cfg(not(target_arch = "wasm32"))]
pub mod codegen_swap;
#[cfg(not(target_arch = "wasm32"))]
pub mod database;
#[cfg(not(target_arch = "wasm32"))]
pub mod doctest;
#[cfg(not(target_arch = "wasm32"))]
pub mod doctest_extract;
#[cfg(not(target_arch = "wasm32"))]
pub mod doctest_generate;
#[cfg(not(target_arch = "wasm32"))]
pub mod doctest_guard;
#[cfg(not(target_arch = "wasm32"))]
pub mod doctest_verdict;
pub mod dyn_fn;
pub mod dyn_trait;
#[cfg(not(target_arch = "wasm32"))]
pub mod ebpf_backend;
#[cfg(not(target_arch = "wasm32"))]
pub mod ffi_lowering;
pub mod fip;
pub mod float_math;
pub mod forge_frontend;
pub mod integer_widths;
#[cfg(not(target_arch = "wasm32"))]
pub mod interface;
pub mod ir;
pub mod ir_check;
pub mod ir_inline;
#[cfg(not(target_arch = "wasm32"))]
pub mod ir_opt;
#[cfg(not(target_arch = "wasm32"))]
pub mod ir_opt_policy;
#[cfg(not(target_arch = "wasm32"))]
pub mod ir_swap;
pub mod layout;
pub mod lean;
mod lean_ir;
pub(crate) mod lean_nodes;
pub mod loops;
#[cfg(not(target_arch = "wasm32"))]
pub mod lsp;
#[cfg(not(target_arch = "wasm32"))]
pub mod native;
#[cfg(not(target_arch = "wasm32"))]
pub mod native_clif_opt;
#[cfg(not(target_arch = "wasm32"))]
pub mod native_cold_outline;
#[cfg(not(target_arch = "wasm32"))]
pub mod native_coverage;
#[cfg(any(
    all(
        target_os = "linux",
        any(target_arch = "x86_64", target_arch = "aarch64")
    ),
    all(target_os = "macos", target_arch = "aarch64"),
    all(windows, target_arch = "x86_64")
))]
pub mod native_handlers;
#[cfg(not(target_arch = "wasm32"))]
pub mod native_vectorize;
#[cfg(not(target_arch = "wasm32"))]
pub mod native_verifiers;
#[cfg(not(target_arch = "wasm32"))]
pub mod optimize;
pub mod option_methods;
#[cfg(not(target_arch = "wasm32"))]
pub mod packages;
pub mod pact_frontend;
/// `vesper proof-audit` and the Lean replay shared with `verify` and the
/// `vesper-publish` tool (crates/vesper-tools).
#[cfg(not(target_arch = "wasm32"))]
pub mod proof_commands;
mod proof_input;
pub mod regions;
mod rest_patterns;
pub mod runtime;
pub mod seq;
mod source_analysis;
#[cfg(not(target_arch = "wasm32"))]
pub mod stack_bound;
mod stream_effects;
pub mod strings;
pub mod swap_input;
pub mod tensor_types;
pub mod test_discovery;
#[cfg(not(target_arch = "wasm32"))]
pub mod test_mutants;
#[cfg(not(target_arch = "wasm32"))]
pub mod test_report;
pub mod tiled;
pub mod tool_commands;
pub mod tooling;
pub mod trace_effects;
mod type_aliases;
pub mod vector;
#[cfg(not(target_arch = "wasm32"))]
pub mod verified_codegen;
#[cfg(not(target_arch = "wasm32"))]
pub mod wasm_backend;
