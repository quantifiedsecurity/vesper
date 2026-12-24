# Vesper

Vesper is a systems programming language with modal ownership, lexical effects,
and disjoint place projections. This repository holds the self-hosted Vesper
compiler and CLI, the standard library and tools written in Vesper, the Rust
crates that remain beside them, and the Lean 4 models.

The [specification in `docs/manuscript`](docs/manuscript/README.md) is the sole
source of truth for the language and platform design. Read the
[published specification](https://vesper-lang.org/vesper-specification.pdf), or
edit the native Typst sources it is generated from. The implementation covers a
subset of the specification; command help, source, and tests describe the
behavior available in this checkout.

## Build and run

Install [Bazelisk](https://github.com/bazelbuild/bazelisk) as `bazel`, then run:

```sh
bazel build //:vesper_shipped
bazel-bin/shipped/vesper --help
bazel-bin/shipped/vesper check examples/transaction.ves
bazel-bin/shipped/vesper run examples/fibonacci.ves
```

This `vesper` is `@vesper/cli` ([packages/vesper-cli](packages/vesper-cli)),
written in Vesper and built without a Rust compiler. The build is the
self-hosted bootstrap:

1. The committed seed, [`bootstrap/stage2-seed/stage2.wasm`](bootstrap/stage2-seed/README.md),
   is the Stage 2 compiler (`@vesper/stage2`) as a WebAssembly component. It
   runs under the pinned Wasmtime CLI and builds `//:stage2_compiler` from the
   current sources.
2. That compiler builds the executable builder (`//:exe_builder`), which writes
   the native object for `@vesper/cli`; the host C toolchain links it
   (`//:vesper_shipped_stage2`).
3. `//:vesper_shipped` adds the `vesper-<tool>` programs (also written in
   Vesper, under `packages/vesper-tool-*`) beside the CLI.

The shipped build is large: its object phase needs about 20 GiB of memory,
and Bazel reserves 24 GiB for it. `vesper doc` documents files and packages; see the
[documentation guide](packages/vesper-doc/README.md).

See [building with Bazel](docs/bazel.md) for toolchain setup, Windows support,
and individual test targets. Lean checks use the version in
[lean-toolchain](lean-toolchain); CI setup is described in
[platform validation](docs/ci-platforms.md). The fixed-model external checker
for the Lean models is [Logos](tools/logos42/README.md).

## Validate changes

```sh
bazel test //...
```

The Rust crates under `crates/` form a Cargo workspace, checked with the Rust
toolchain pinned in [MODULE.bazel](MODULE.bazel):

```sh
rustfmt +1.101.0 --edition 2024 --check <files>
cargo +1.101.0 clippy --workspace --locked --all-targets -- -D warnings
cargo +1.101.0 test --workspace --locked
```

Format Vesper sources with `vesper fmt` (`vesper fmt --check` to verify), which
also lays out `.vsys` `sys module` files, and
lint them with `vesper lint <file> --json` or `aspect acceptance test-lint`.
[AGENTS.md](AGENTS.md) lists the full set of checks to run before a push.

See [platform validation](docs/ci-platforms.md) for Lean configuration and
hardware-dependent checks.

### Run repository tasks

Repository automation runs as native Aspect tasks under [`.aspect/`](.aspect).
Install the [Aspect CLI launcher](https://github.com/aspect-build/aspect-cli/releases/tag/v2026.47.12)
as `aspect` on Linux or macOS. It selects the CLI version in
[`.aspect/version.axl`](.aspect/version.axl). Use `aspect --help` to list task
groups, and add `--help` after a group or task to see its commands and source
file. Put task arguments after `--`.

```sh
aspect ci tests aspect-unit
aspect ci platform-tests
aspect ci test-port-abi
aspect maintenance bazel sync-build-files -- --check
aspect bootstrap stage2 -- which
```

Windows CI uses the PowerShell entry points in
[`scripts/windows`](scripts/windows) where Aspect cannot run.

## Vesper unit tests

Put unit tests in a top-level `test { ... }` block beside the code they
exercise. Ordinary builds skip the declarations inside the block. The
`vesper test FILE` command enables them so they can call private functions
in the same module. It discovers functions named `test_*`, marked with
`// @test`, or given `// @case` rows. Put one `// @case name(arguments)` comment
above the function for each set of inputs.

```vesper
test {
    // @case equal(3, 3, true)
    // @case descending(4, 3, false)
    fn test_order(left: i64, right: i64, expected: bool) -> bool {
        (left <= right) == expected
    }
}
```

Each case calls the same non-generic function with ordinary Vesper arguments.
Use a unique case name within the function. A test fails if it returns `false`,
returns an `Err` variant, or raises a runtime error. Reports identify each case
as `function::case` and use the comment's source location. Use `--filter` to
select rows or `--mutate` to run them against mutations of the code under test.
Use `--mutant-offset` and `--max-mutants` to run a window of the zero-based
mutant indices reported for the same source and test selection.
Use `--mutate-dependency FILE` to replay a package suite against mutations
in one dependency source file.
Use `--no-opt` with `--mutate` to run the unit baseline and mutant replay
in the evaluator with optimization disabled.
Anvil's `@test` attributes also work inside a test block, including
`@test_case(...)` pins for property tests.

Run `vesper test PACKAGE_DIR` to run every source module's tests, or pass a
file under the package's `src/` to run just that file's tests. Both forms
resolve imports through `Loom.toml` and can call declarations from sibling
modules and path dependencies. Unit tests can also call manifest-declared
`.vsys` libraries hosted by the CLI. These calls use the same evaluator
bindings as `vesper run`, including the standard-library I/O host.

```sh
vesper test packages/vesper-std/core
vesper test packages/vesper-std/core/src/option.ves --filter test_zip_u64::both_present
```

## Repository guide

| Path | Contents |
| --- | --- |
| [docs/manuscript](docs/manuscript/README.md) | Authoritative specification and publication checks |
| [docs](docs/README.md) | Build, package, and audit workflows |
| [packages](packages) | Compiler, CLI, checkers, backends, standard library, and tools, written in Vesper |
| [crates](crates/README.md) | Rust crates: boundary glue, OS and hardware bindings, and test harnesses |
| [bootstrap](bootstrap) | Committed Stage 2 seed, bootstrap corpus, and locks |
| [lean](lean) | Mechanized models and proofs |
| [tests](tests) | Integration tests and fixtures |
| [examples](examples) | Vesper source examples |
| [tools](tools) | Bazel rules and proof-audit tooling |
| [editors](editors) | Editor grammars |
| [website](website/README.md) | Public site and generated specification PDF |

Update language requirements in the manuscript. Keep other documentation focused
on using and maintaining the implementation, with links to the specification
instead of copied requirements.

## License

Licensed under either of:

* **Apache License, Version 2.0** (`LICENSE-APACHE` or <http://www.apache.org/licenses/LICENSE-2.0>)
* **MIT License** (`LICENSE-MIT` or <http://opensource.org/licenses/MIT>)

at your option. Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in Vesper by you shall be dual-licensed as above, without any additional terms or conditions.
