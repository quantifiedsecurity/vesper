//! The other backends' steps (#1895): WebAssembly, eBPF and the verified
//! code generator.
//!
//! One of the per-group halves of `Session::step` (split for #1896 so the
//! lanes that move these steps to Vesper touch only their own file).

use std::sync::atomic::Ordering::Relaxed;

use super::front::push_len_bytes;
use super::*;

/// `EbpfInput` left the count and length-prefixed diagnostic fields in text.
const EBPF_SOURCE_DIAGNOSTICS: i64 = 2;

/// `WasmInput` found no function with the requested name.
const WASM_MISSING_ENTRY: i64 = 2;

impl Session {
    pub(super) fn backends_step(&mut self, step: Step, arg: &[u8]) -> Result<i64, String> {
        let o = &self.o;
        match step {
            Step::WasmBuild => {
                if !self.wasm_input {
                    // A decline before encoding still reached the Rust pass.
                    crate::vesper_hybrid::DRIVER_WASM_INPUTS.fetch_add(1, Relaxed);
                }
                crate::vesper_hybrid::DRIVER_WASM_FALLBACKS.fetch_add(1, Relaxed);
                let world = &self.checked()?.world;
                vesper::wasm_backend::check_dynamic_objects(world)
                    .map_err(|d| format!("{}: {}", d.code, d.message))?;
                let options = vesper::wasm_backend::WasmOptions {
                    optimize: o.optimize,
                    ..Default::default()
                };
                let compile = || vesper::wasm_backend::compile(world, o.entry(), &options);
                // `[1]`: the Vesper driver's backend already declined this
                // input, and the `wasm` swap would decline it again; the
                // Rust backend runs without it (the other hooks stay).
                let artifact = if self.wasm_input && arg == [1] {
                    let hooks = vesper::codegen_swap::CodegenHooks {
                        wasm: None,
                        ..vesper::codegen_swap::installed()
                    };
                    vesper::codegen_swap::with_hooks(hooks, compile)
                } else {
                    compile()
                }
                .map_err(|e| e.to_string())?;
                let path = o.output().unwrap_or_else(|| PathBuf::from("a.wasm"));
                artifact.write_component(&path, o.optimize)?;
                println!(
                    "built {} ({} component)",
                    path.display(),
                    vesper::wasm_backend::TARGET
                );
                Ok(0)
            }
            Step::WasmInput => {
                // The Vesper driver builds the component itself from these
                // words: the world, its Place IR and the wasm section, as
                // the `wasm` swap encodes them. 0 leaves the build to
                // `WasmBuild` (the swap is off, or the world does not
                // encode).
                let world = &self.checked()?.world;
                vesper::wasm_backend::check_dynamic_objects(world)
                    .map_err(|d| format!("{}: {}", d.code, d.message))?;
                let options = vesper::wasm_backend::WasmOptions {
                    optimize: o.optimize,
                    ..Default::default()
                };
                match crate::vesper_hybrid::wasm_build_input(world, o.entry(), &options) {
                    crate::vesper_hybrid::WasmBuildInput::Ready(input) => {
                        self.text = input;
                        self.wasm_input = true;
                        crate::vesper_hybrid::DRIVER_WASM_INPUTS.fetch_add(1, Relaxed);
                        Ok(1)
                    }
                    crate::vesper_hybrid::WasmBuildInput::MissingEntry => Ok(WASM_MISSING_ENTRY),
                    crate::vesper_hybrid::WasmBuildInput::Declined => Ok(0),
                }
            }
            Step::VerifiedInput => {
                // `[arch, os]`: the target the Vesper driver parsed
                // (`verified_target` in packages/vesper-driver-passes/src/lib.ves), or
                // nothing when it is not one: the check and the refusal still
                // come first, and 0 leaves the target's error to the driver.
                // 1: the text holds the code generator's input, or the
                // artifact Rust's code generator built.
                let world = &self.checked()?.world;
                vesper::dyn_trait::refuse(world, "verified code generator")
                    .map_err(|d| format!("{}: {}", d.code, d.message))?;
                match *arg {
                    [] => Ok(0),
                    [arch, os] => {
                        self.text = crate::vesper_hybrid::verified_build_input(
                            world,
                            o.entry(),
                            arch,
                            os,
                            o.optimize,
                        )?;
                        Ok(1)
                    }
                    _ => Err("driver: bad verified build request".into()),
                }
            }
            Step::EbpfInput => {
                // The Vesper driver compiles, verifies and writes the
                // object itself from the encoded checked world.
                // A package's source is the session's; a standalone file's is
                // the argument, which the Vesper driver has checked as UTF-8.
                let source = match self.package_source() {
                    Some(source) => source,
                    None => utf8(arg)?,
                };
                match crate::vesper_hybrid::ebpf_build_input(o.input(), source, o.entry()) {
                    Ok(Some(input)) => {
                        self.text = input;
                        crate::vesper_hybrid::DRIVER_EBPF_INPUTS.fetch_add(1, Relaxed);
                        Ok(1)
                    }
                    Ok(None) => Err("driver: cannot encode checked eBPF input".into()),
                    Err(diagnostics) => {
                        let mut text = (diagnostics.len() as u64).to_le_bytes().to_vec();
                        for d in diagnostics {
                            push_len_bytes(&mut text, d.code.as_bytes());
                            push_len_bytes(&mut text, d.message.as_bytes());
                        }
                        self.text = text;
                        Ok(EBPF_SOURCE_DIAGNOSTICS)
                    }
                }
            }
            _ => Err(format!(
                "driver: step {} is not a backends step",
                step as u32
            )),
        }
    }
}
