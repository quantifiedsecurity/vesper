# @vesper/backend-checks-input

The input of `@vesper/backend-checks` written from SH7's tables instead of a
Cranelift function (#6829, part of #6828, retiring `vesper-cranelift-sys`).

| Module | Writes |
| --- | --- |
| `clif.ves` | one function's CLIF section (name, values, stack slots, blocks, instructions) from `@vesper/cranelift-native`'s `Func`, as `clif` of `tests/common/backend_checks_input.rs` does from a `cranelift_codegen::ir::Function` |
| `opcodes.ves` | the Cranelift opcode name, verifier code, properties and instruction format of each instruction shape |

`crates/vesper-codegen-swap-test/tests/self_host_native_lib.rs` checks it two
ways: every (shape, op) pair the builder can make against Cranelift's own
opcode, and every function the driver builds through the shim, string table
and words, against `backend_checks_input::clif` over the function Cranelift
holds.

Left for later slices (see the umbrella issue #6828): machine code facts for
the stack verifier, `verify_function`'s verdict, and the whole build's
input (emitted functions, world, policy, capabilities).
