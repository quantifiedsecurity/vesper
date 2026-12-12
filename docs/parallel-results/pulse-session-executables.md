# Pulse session executables

The `vesper-pulse-rt` static library supplies the versioned entry
`vesper_pulse_run_v2`, the existing fiber switch and `vesper_fiber_park`.
It links the port-backed Pulse scheduler and drivers. The entry shim in Rust
compiles the same native task adapter as the compiler's seed build, with
the port-backed dependency. There is no compiler or JIT in the executable.
This keeps the compiler build independent of the objects it generates.

Build the compiler and the archive in the same profile.

```
cargo +1.100.0 build --locked -p vesper --bin vesper
cargo +1.100.0 build --locked -p vesper-pulse-rt
target/debug/vesper build tests/fixtures/session_exe/pipe.ves -o session
```

The compiler looks for `libvesper_pulse_rt.a` (MSVC `vesper_pulse_rt.lib`)
beside itself. Set `VESPER_PULSE_RT` to use an archive elsewhere. The Bazel
archive target is `//crates/vesper-pulse-rt:vesper-pulse-rt-static`.

The CLI recognizes the linear `Pulse` effect used in `examples/native-pulse`.
The source can declare either operation or both. The `Source.read`
binding from the typed failures example maps cancellation to
`IoFailed(ECANCELED)`.

| Operation | Value | Error | Cancellation |
| --- | --- | --- | --- |
| `pause()` | `Ticked` | `TickFailed(code)` | `TickCancelled` |
| `read(inout word_buffer)` | `Got(count)` | `IoFailed(code)` | `IoCancelled` |

The entry takes no arguments. A single-word integer becomes the process
exit status, subject to the OS exit-code width. Unit returns zero.
A product or enum returns zero and writes one JSON value to stdout.
An enum includes the variant name and only that variant's fields.
Unhandled declared failures print their type and payload on stderr.
The standalone compiler rejects `String` and `Str` anywhere in the result
or a declared failure, including fields of inactive variants. Their native
headers contain addresses that cannot be exported as ordinary JSON fields.
Reads use standard input. Pipes use stream semantics and regular
files use increasing offsets. Driver selection honors `VESPER_PULSE_DRIVER`.
An unhandled failure or a driver setup error goes to stderr and exits
with status 1.

The compiler validates each operation and emits the C main and the ABI v2
entry from one plan. Main passes a function pointer, the data frame size,
the number of evidence slots and a read flag. Aggregate or fallible
entries call `vesper_pulse_run_typed_v2` with two additional arguments
for the read-only result descriptor and its size. Both use the same
fiber ABI v2 and data frame layout. Embedders can pass other
checked bindings to `native::session::build_executable` or obtain an object
with main from `executable_object`. The embedding API `object` still emits
only the session and its helpers.

The direct-fiber targets are Linux x86-64 and AArch64, macOS arm64 and
Windows x64 MSVC. Use `emit --emit object --target <triple>` to emit a
session object with main for an external linker. On Linux, `build` can
cross-link between the two Linux targets given an explicit `--linker`
and a matching archive. Other link steps require a matching host.
Unsupported targets, missing archives and unresolved runtime names in
linker diagnostics have separate error variants. The CLI rejects Stage 5
verification flags for these entries.

## Checks

`tests/session_exe.rs` checks the symbols on ELF, Mach-O and COFF, and
checks a two-read program with a yield against the Linux JIT and a
standalone executable. It also links the typed arithmetic failure example
with a custom `Source` binding and optimization disabled. The process tests
use a pipe and a regular file and exercise driver selection failure,
arithmetic overflow and missing runtime imports. Native execution on macOS
and Windows needs those hosts.

On Linux x86-64 the five executable tests and ten source suspension tests
passed with Rust 1.100.0. The pipe and JIT each returned 42. The nested
ticket tally agreed field by field. Checked fallible sessions preserve
the completion data for arithmetic overflow and division by zero. The
object emitter rejected a string result, a string in an inactive enum
variant and a declared failure containing a string. The
outer host denied io_uring setup, so the native run used epoll.
Cross-builds produced archives for Linux arm64, macOS arm64 and MSVC x64.
The Linux arm64 object linked with GCC 14 and the arm64 runtime.
QEMU user-mode execution returned 42 with the same two input words.
The arm64 ticket tally returned ticket 207, two reads, 32 bytes and a
sum of 549. The typed executable returned 42 for input 168 and reported
`ArithOverflow` and `RuntimeError` with `DivisionByZero` for the
overflow and empty inputs. These are emulated Linux results.

`crates/vesper-pulse-rt/tests/standalone.c` links the archive with only
the system libraries. It checks the v2 context and evidence, parks and
resumes, and returns the same result through both exported entry points.
It passed on Linux x86-64 and under Linux arm64 emulation. Clang produced
Mach-O and COFF objects for this fixture. The automatic macOS and
Windows jobs link and run it using those hosts' toolchains.
The compiler-level executable tests require the Rust compiler crate,
which those Stage 2 jobs exclude.
The platform linker lists use the native libraries reported by
`cargo rustc -p vesper-pulse-rt --lib -- --print=native-static-libs`.
