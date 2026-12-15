# Nexus interpreter and component linker

`wasm_core` takes a binary module, an export name, integer arguments, caller-owned linear memory and a fuel budget. The binary reader bounds sections and LEB128 fields. The validator checks operand types and branch targets before the execution loop charges fuel. The host can inspect the returned status, result bits and consumed fuel. The profile has one defined function with up to two i32 or i64 arguments and zero or one integer result. Ring memory is imported as `nexus.ring`.

`wasm_plugin` links the resource operations of the blob plugin world. It checks the component's types, aliases, canonical lifts and lowers, core imports, instance and export. It needs two persistent, tenant-private arrays of vacant slots and tickets. The host discards an instance after a trap. See `tests/interpreter.rs` for the differential against the Wasmtime plugin fixture. This is an opt-in execution path. General WIT binding generation, other component worlds, GC, stack switching, WasmFX and production scheduling still use the Rust host.

## Reproduce the integer differential

Use `i32.wast` and `i64.wast` from the [pinned WebAssembly spec test directory](https://github.com/WebAssembly/spec/tree/c92c47aa986f7e88a1bf355a17aaeeaa401f23ca/test/core). Set `VESPER_WASM_SPEC_CORE` to their absolute parent directory.

```
bazel test --config=sh7-compiler //crates/vesper-nexus:test/interpreter --test_env=VESPER_WASM_SPEC_CORE --test_arg=--include-ignored --test_output=all
```

The test isolates each exported function in its own module while preserving the body and signature. It checks 738 returns and 20 traps against the scripts and compares fuel with Wasmtime. It adds an entry export to 112 invalid modules and checks rejection before fuel use. A module outside the supported profile can fail at decode time. Four malformed text assertions concern the WAT parser, outside this binary interpreter. The pinned counts prevent partial input from silently passing.

The regular suite also compares both ring filters across complete 64 KiB images, invalid access, fuel exhaustion and the typed plugin resource boundary. Keep both Wasmi and Wasmtime while other programs depend on their broader language support.
