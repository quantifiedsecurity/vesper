# Migration readers and shadow execution

## Vesper declaration readers

`vesper migrate` and the library's `c::analyze_header`, `rust::analyze_source` and `rust::analyze_crate_dir` use the Vesper readers in [@vesper/migrate](vesper/src/lib.ves). This also holds with Cargo default features disabled. Set `VESPER_PORT_COMPILER` to a working bootstrap compiler before building the port.

```text
cargo +1.100.0 build --locked -p vesper-tools --bin vesper-migrate
target/debug/vesper-migrate --source crates/vesper-migrate/tests/fixtures/legacy_codec.h -o target/migrate-c
target/debug/vesper-migrate --source crates/vesper-migrate/tests/fixtures/legacy_codec -o target/migrate-rust
cargo +1.100.0 tree --locked -p vesper-migrate --edges normal --depth 1
```

Supply `--artifact` with the actual library to pin its digest and emit a `.vsys` file. Production builds have no direct dependencies on `lang-c`, `syn`, `quote` or `proc-macro2`. Unrelated procedural macros can still bring in Rust syntax libraries transitively.

The Vesper package tokenizes and groups declarations, parses C constant expressions and Rust attributes, and identifies projections and lifetimes. The [adapter](src/c/readers.rs) resolves names and aliases and checks the lifted signatures against Bridge rules. Rust module traversal follows public modules under `src` with the standard file or directory layout. File, total byte, nesting, item and parameter budgets apply.

* C supports the documented directive subset, scalar and record declarations, enums, typedefs, multiple declarators, prototypes and annotated pointers. A comma carries over the common type specifiers. Each declarator has its own pointer qualifiers, parameters and array bounds.
* Rust supports fixed arrays, borrowed arrays, slices, tuples and nested `Vec`, `Box`, `Option` and `Result` types. A representable Vesper type can still require a shim. In particular, a borrowed fixed array must never become a scalar pointer in a sys-spec. The field scanner follows nested projections and also visits the expressions inside indexes. Passing an entire value to a helper or using a macro can prevent narrowing.
* These are signature readers. They check body delimiters and scan uses, without compiling or type-checking arbitrary legacy bodies. They do not expand arbitrary preprocessor directives, derive macros or conditional builds. Unsupported shapes either reject the input or yield a typed refusal. Callback returns and aliases cannot become unit returns. Functions with unit arguments are excluded from the ABI even where the previous reader emitted a signature that the spec validator rejected. Always compile the original implementation and review the generated contract. A syntax or budget failure discards the translation unit.

## Verification and timing

```text
aspect ci flip-gate -- vesper-migrate
cargo +1.100.0 test --locked --release -p vesper-migrate --test readers declaration_throughput -- --ignored --nocapture
```

Before removing the Rust readers, the release gate compared 346 declaration cases and 20 preprocessing cases with zero differences. [The corpus](tests/readers.rs) compares complete migration values including ABI refusals, and error categories and one-based lines for malformed inputs. Parser-specific syntax message text is outside that comparison. The [346 reference rows](tests/fixtures/declarations.golden) came from the Rust readers during the live comparison. Keep them independent of the implementation under test. Both the Rust and native Stage 2 CLIs also produced byte-identical `.ves`, `.vsys` and report files for the worked C and Rust examples compared with the pre-retirement binary, using the same artifact digest for each comparison. This checks generated text only.

On Linux x86-64 the pre-retirement gate measured the following Vesper/Rust time ratios over 30 ABBA epochs with `-C target-cpu=native`. Lower is faster.

| Workload | Median | Gate interval |
| --- | ---: | ---: |
| Declaration reading and lifting, including module reads | 0.28× | 0.28–0.29× |
| C comment stripping and directive filtering | 1.35× | 1.33–1.37× |

After retirement both release configurations passed. The gate compared declarations with the frozen reference and measured live preprocessing at 1.34× [1.31–1.36×]. The standalone release benchmark measured 330 µs per worked header and crate together. Five runs ranged from 303 to 476 µs. Each run takes the median of 30 windows of eight pairs. These are local measurements taken during a compiler build. [#7397](https://github.com/robot-head/vesper/issues/7397) tracks performance.

## Strict hardware shadowing

Use the Rust CLI with `vesper-fuzz` built alongside it. The native Stage 2 CLI still delegates `tool-facts fuzz-serve` and cannot host the JIT campaign. This restriction does not apply to the library harness. Pick distinct functions with matching scalar signatures. The replacement must be trusted and must never call the legacy implementation, directly or indirectly.

```text
cargo +1.100.0 build --locked -p vesper --bin vesper -p vesper-tools --bin vesper-fuzz
target/debug/vesper fuzz tests/fixtures/sim_fibers/shadow.ves --target replacement --differential legacy --mpk --execs 2
cargo +1.100.0 test --locked --release -p vesper-migrate --test shadow -- --test-threads=1
cargo +1.100.0 test --locked --release -p vesper-migrate --test shadow hardware_required_live_overhead -- --ignored --nocapture --test-threads=1
```

`--mpk` implies native coverage. The replacement's live JIT buffer holds arguments, return bits and coverage counters in keyed pages. The shadow runs in a fresh child with write access to those pages revoked. The parent compares native outcomes and uses the normal fuzz tape and shrinker. A setup failure stops the campaign. Ordinary differential fuzzing without `--mpk` permits unprotected execution.

For a stateless legacy shim, `shadow::run_live` gives both implementations a copy of the input. The replacement runs first. Its return word and mutated bytes are stored in the keyed region. The parent compares all bytes against the child's bounded reply. The generic `shadow::run_isolated` batches a stream in one child and now requires serializable, owned outcomes. On divergence the child returns both outcomes in a bounded Postcard frame. The parent can regenerate the input, and never re-executes legacy code. Check `isolation_error` for setup and frame errors and `isolation_failure` for child exits. Either makes `agreed()` false. Use `shadow::run` to explicitly opt into an in-process comparison.

Live isolation requires Linux x86-64 PKU with OS support or Linux AArch64 POE, a free protection key and permission to map keyed pages, fork, close inherited descriptors with `close_range` and install signal handlers. The child verifies its rights register before entering the legacy call. A failed readback stops it. Observe the restrictions on child closures in [the containment API](../vesper-ffi/src/isolation.rs). The key protects selected pages against writes on the calling thread. Code that changes its own rights, other memory, inherited resources and external side effects are outside that guarantee. Treat this as a fault detector for cooperative native code, never as a sandbox for hostile code.

The hardware-required test fails on a missing key, requires a genuine protection-key write fault, checks return and byte divergence, aborts and timeouts, and prints paired and protected timings. The development VM reported `CpuLacksFeature` and did not exercise PKU or POE. On that VM, the following tests checked frame rejection, real child crashes and timeout handling. For a fork and a 256-byte reply, the median of five 128-call averages was 211 µs per call (range 118–380 µs). It does not measure protection-key overhead.

```text
cargo +1.100.0 test --locked -p vesper-ffi --lib isolation -- --test-threads=1
cargo +1.100.0 test --locked --release -p vesper-ffi --lib child_transport_overhead -- --ignored --nocapture --test-threads=1
```
