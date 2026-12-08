//! Prints the wasmtime CLI arguments that name this machine to a Wasm-hosted
//! Cranelift (#6560): its triple and the CPU's ISA settings, as
//! `cranelift_native` detects them. A Stage 2 component composed with the
//! Cranelift component (`//:vesper-cli.wasm`) then builds the same
//! host-default (no `--target`) objects as the native compiler:
//!
//! ```text
//! wasmtime run $(vesper-cranelift-host) --dir . vesper-cli.wasm emit --emit object main.ves
//! ```

use std::process::ExitCode;

/// The wasmtime CLI flag that sets a guest environment variable.
const ENV_FLAG: &str = "--env";

#[cfg(not(target_family = "wasm"))]
fn main() -> ExitCode {
    match vesper_cranelift_sys::host_isa::detected_host() {
        Ok(host) => {
            for (name, value) in host.env() {
                println!("{ENV_FLAG} {name}={value}");
            }
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("vesper-cranelift-host: {e}");
            ExitCode::FAILURE
        }
    }
}

/// A Wasm guest has no host CPU to detect.
#[cfg(target_family = "wasm")]
fn main() -> ExitCode {
    eprintln!(
        "vesper-cranelift-host: no host CPU to detect under Wasm ({ENV_FLAG} is the embedder's)"
    );
    ExitCode::FAILURE
}
