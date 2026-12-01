//! The IR and native steps (#1894): optimize, the IR, CLIF and Lean
//! emitters, the native object, the Windows link, `run` and the JIT.
//!
//! One of the per-group halves of `Session::step` (split for #1896 so the
//! lanes that move these steps to Vesper touch only their own file).

use super::*;
use std::sync::atomic::Ordering::Relaxed;
use vesper::ast::FloatLiteralPayload;

/// `EmitIr`'s flag bits (`emit_*` in packages/vesper-driver-passes/src/lib.ves): run the
/// IR optimizer; hand the Vesper driver the lowering input instead of a
/// program when the world encodes (#1894).
const EMIT_OPTIMIZE: u8 = 1;
const EMIT_VESPER_LOWER: u8 = 2;

// The ops of a native code request, `NativeObject`'s and `EmitClif`'s
// argument `[op, has_policy, policy..]` (`native_*` in
// packages/vesper-driver-passes/src/lib.ves).
/// The code, unverified.
const NATIVE_PLAIN: u8 = 0;
/// Whether the code needs the native verifiers: 1 or 0.
const NATIVE_NEEDS_VERIFY: u8 = 1;
/// The verified code: the report record, then the code.
const NATIVE_VERIFIED: u8 = 2;
/// The @vesper/native-lib executable request (`native_exe_code` in
/// packages/vesper-driver-passes/src/native.ves, #1894): `NATIVE_EXE_MADE` with the
/// request as the text, or `NATIVE_EXE_DECLINED`.
const NATIVE_EXE_REQUEST: u8 = 3;
const NATIVE_EXE_DECLINED: i64 = 0;
const NATIVE_EXE_MADE: i64 = 1;
/// The request's second byte opts into sharing the finished object with the host.
const NATIVE_EXE_ACCEPTS_PUBLICATION: u8 = 1;
const NATIVE_EXE_PUBLISH: i64 = 2;
/// Write a published object. The request payload is its little-endian ID and path.
const NATIVE_WRITE_PUBLISHED: u8 = 4;
impl Session {
    pub(super) fn native_step(&mut self, step: Step, arg: &[u8]) -> Result<i64, String> {
        let o = &self.o;
        match step {
            Step::Optimize => {
                let expression_types = &self
                    .checked
                    .as_ref()
                    .ok_or("driver: no check yet")?
                    .expression_types;
                let parsed = self.parsed.as_mut().ok_or("driver: no parse yet")?;
                let changed = crate::vesper_hybrid::driver_optimize_module(
                    &mut parsed.module,
                    expression_types,
                )
                .unwrap_or_else(|| optimize::optimize(&mut parsed.module, expression_types));
                if !changed {
                    return Ok(0);
                }
                let checked = check::check(&parsed.module);
                if !checked.diagnostics.is_empty() {
                    return Err(format!(
                        "optimizer validation failed: {:?}",
                        checked.diagnostics
                    ));
                }
                self.checked = Some(checked);
                Ok(0)
            }
            Step::Run => {
                // The Vesper driver checked the entry's shape over the world
                // it holds (`run` in packages/vesper-driver-passes/src/lib.ves, #2024).
                let world = &self.checked()?.world;
                let entry = o.entry();
                // The Vesper evaluator (#2053); the Rust `Runtime` fallback is
                // gone (#4211).
                println!(
                    "{}",
                    crate::vesper_hybrid::driver_run(world, entry, o.fuel, o.optimize)?
                );
                Ok(0)
            }
            Step::Jit => {
                println!(
                    "{}",
                    native::jit_with_options(&self.checked()?.world, o.entry(), o.optimize)?
                );
                Ok(0)
            }
            Step::NativeObject => self.native_request(arg, false),
            Step::WindowsLink => {
                // `<object>\0<executable>\0<linker>`: the driver chose the
                // executable and the linker (`=<path>`, or empty to find the
                // MSVC linker).
                let mut parts = utf8(arg)?.split('\0');
                let (Some(object), Some(path), Some(linker), None) =
                    (parts.next(), parts.next(), parts.next(), parts.next())
                else {
                    return Err("driver: bad link request".into());
                };
                let explicit = linker.strip_prefix('=').map(Path::new);
                let path =
                    native::windows::link_executable(Path::new(object), Path::new(path), explicit)?;
                self.text = path.display().to_string().into_bytes();
                Ok(0)
            }
            Step::EmitIr => {
                // Return codes for `emit_ir` in `packages/vesper-driver-passes/src/lib.ves`:
                // 2 when `self.text` holds the lowering input of
                // `emit_ir_json` (packages/vesper-driver-front/src/ir.ves), 1 when it holds
                // `ir_words::program_json_input` for
                // `@vesper/place-ir::place_ir_json_bytes`, 0 for the Rust
                // `serde_json` fallback (unencodable >64-bit literal types).
                const EMIT_IR_FALLBACK: i64 = 0;
                const EMIT_IR_ENCODED: i64 = 1;
                const EMIT_IR_LOWER_INPUT: i64 = 2;
                // The flag byte: optimize, as the driver decided, and
                // whether the driver lowers.
                let [flag] = *arg else {
                    return Err("driver: bad emit request".into());
                };
                let checked = self.checked()?;
                if flag & EMIT_VESPER_LOWER != 0
                    && let Some(input) = crate::vesper_hybrid::driver_ir_lower_input(&checked.world)
                {
                    self.text = input;
                    return Ok(EMIT_IR_LOWER_INPUT);
                }
                let mut program = ir::lower(checked);
                if flag & EMIT_OPTIMIZE != 0 {
                    // The native path's optimizer, which the hybrid swaps
                    // for `@vesper/ir-opt` (`modules/ir_opt`).
                    vesper::ir_swap::optimize(&checked.world, &mut program)?;
                }
                if let Some(encoded) = crate::vesper_hybrid::ir_words::program_json_input(
                    &program,
                    |e| serde_json::to_string_pretty(e).ok(),
                    |x| serde_json::to_string(&FloatLiteralPayload(x)).ok(),
                ) {
                    self.text = encoded;
                    return Ok(EMIT_IR_ENCODED);
                }
                let text = serde_json::to_string_pretty(&program).map_err(|e| e.to_string())?;
                self.text = text.into_bytes();
                Ok(EMIT_IR_FALLBACK)
            }
            Step::EmitLean => {
                const EMIT_LEAN_LOWER_INPUT: u8 = 1;
                const EMIT_LEAN_LOWER_RESULT: i64 = 1;
                let checked = self.checked()?;
                if arg.first().copied() == Some(EMIT_LEAN_LOWER_INPUT)
                    && let Some(input) =
                        crate::vesper_hybrid::driver_lean_lower_input(&checked.world)
                {
                    self.text = input;
                    return Ok(EMIT_LEAN_LOWER_RESULT);
                }
                self.text = lean::extract(&checked.world)?.into_bytes();
                Ok(0)
            }
            Step::EmitClif => self.native_request(arg, true),
            _ => Err(format!("driver: step {} is not a native step", step as u32)),
        }
    }

    /// A native code request (see `NATIVE_PLAIN`): the object, or the CLIF
    /// text for `clif`. The Vesper driver decides whether the verifiers
    /// run, reads the policy file, prints the report and decides the
    /// outcome; this computes.
    fn native_request(&mut self, arg: &[u8], clif: bool) -> Result<i64, String> {
        let bad = || "driver: bad native code request".to_owned();
        let [op, has_policy, ref policy @ ..] = *arg else {
            return Err(bad());
        };
        let o = &self.o;
        let world = &self.checked()?.world;
        let linking = o.command == "build";
        let options = native::CodegenOptions {
            emit_clif_text: clif,
            function_sections: linking,
            ..Default::default()
        };
        match op {
            NATIVE_NEEDS_VERIFY => Ok(i64::from(
                !o.verifiers.is_empty()
                    || !vesper::native_verifiers::capability_verifiers(world).is_empty(),
            )),
            NATIVE_EXE_REQUEST => {
                match crate::vesper_hybrid::driver_exe_request(
                    world,
                    o.entry(),
                    o.target(),
                    o.optimize,
                    o.slot(TARGET_FEATURES).is_some_and(|f| !f.is_empty()),
                    clif,
                ) {
                    Some(request) => {
                        self.text = request;
                        crate::vesper_hybrid::DRIVER_NATIVE_REQUESTS.fetch_add(1, Relaxed);
                        self.native_exe_pending = true;
                        Ok(if has_policy == NATIVE_EXE_ACCEPTS_PUBLICATION {
                            NATIVE_EXE_PUBLISH
                        } else {
                            NATIVE_EXE_MADE
                        })
                    }
                    None => Ok(NATIVE_EXE_DECLINED),
                }
            }
            NATIVE_WRITE_PUBLISHED if !clif && self.native_exe_pending => {
                let (id, path) = policy.split_at_checked(size_of::<u64>()).ok_or_else(bad)?;
                let id = u64::from_le_bytes(id.try_into().expect("one publication ID"));
                let object = vesper_cranelift_sys::take_published(id)
                    .ok_or("driver: native object publication is missing")?;
                self.native_exe_pending = false;
                std::fs::write(utf8(path)?, object).map_err(|error| error.to_string())?;
                Ok(0)
            }
            NATIVE_PLAIN => {
                let result = native::object_with_codegen_options(
                    world,
                    o.entry(),
                    o.target(),
                    o.optimize,
                    None,
                    None,
                    options,
                );
                if std::mem::take(&mut self.native_exe_pending) {
                    crate::vesper_hybrid::DRIVER_NATIVE_FALLBACKS.fetch_add(1, Relaxed);
                }
                let (bytes, text) = result?;
                self.text = if clif { text.into_bytes() } else { bytes };
                Ok(0)
            }
            NATIVE_VERIFIED => {
                use vesper::native_verifiers as nv;
                let policy = match has_policy {
                    0 => nv::NativeVerifierPolicy {
                        schema: nv::POLICY_SCHEMA.into(),
                        ..Default::default()
                    },
                    _ => nv::NativeVerifierPolicy::parse(utf8(policy)?)?,
                };
                let (bytes, text, report) = nv::verify_native_with_options(
                    world,
                    o.entry(),
                    o.target(),
                    o.optimize,
                    &o.verifiers,
                    &policy,
                    options,
                )?;
                let rendered = nv::render(&report, o.input(), self.source());
                let names: Vec<_> = report.verifiers.iter().map(|v| v.name()).collect();
                let mut record = vec![];
                let mut put = |b: &[u8]| {
                    record.extend((b.len() as u64).to_le_bytes());
                    record.extend(b);
                };
                put(rendered.as_bytes());
                put(names.join(", ").as_bytes());
                for w in [
                    u64::from(report.accepted()),
                    report.findings.len() as u64,
                    report.functions as u64,
                ] {
                    record.extend(w.to_le_bytes());
                }
                record.extend(if clif { text.into_bytes() } else { bytes });
                self.text = record;
                Ok(0)
            }
            _ => Err(bad()),
        }
    }
}
