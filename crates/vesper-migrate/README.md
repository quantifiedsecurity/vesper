# Migration readers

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
