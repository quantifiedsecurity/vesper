# Rust exit

The compiler, the CLI and most tools are Vesper packages under `packages/`,
built by the self-hosted bootstrap. The Rust that remains lives in `crates/`.
This page describes how a crate's Rust is retired and what is meant to stay.
The per-crate status is in the generated [census](rust-census.md).

## What Rust remains

The census sorts every crate into one class:

| Class | Meaning |
| --- | --- |
| `gone` | The Vesper port is the only build. Rust that remains is boundary glue or a seed copy another Rust crate links. |
| `flip` | Full function and 0 differences: flip to Vesper and delete the Rust. |
| `partial` | A port exists but is unfinished. |
| `compiler` | Rust used by compiler-adjacent crates (for example `vesper-syntax`, `vesper-core`, `vesper-span`). |
| `unported` | No Vesper port yet. |
| `c-api` | A Rust wrapper over a C or OS API. The goal is to call the API from Vesper through `.vsys` with no Rust in between. |
| `rust-lib` | A wrapper over a Rust-only library that Vesper can replace. |
| `shim` | A thin C-ABI shim over a vetted Rust-only library with no C equivalent. |
| `diverse` | Kept in Rust on purpose as an independent implementation. |
| `infra` | Rust-versus-Vesper port infrastructure, deleted when the last Rust build it compares goes. |

Rust that is meant to stay:

| Crate | Why |
| --- | --- |
| `vesper-cranelift-sys` | Cranelift is a Rust library with no C API. |
| `vesper-crypto-sys` | Vetted crypto and TLS libraries are called, never reimplemented. |
| `vesper-codegen-verified` | The diverse double-compiling auditor needs an implementation independent of the compiler it audits. |
| `vesper-oracles` | The `*42` arithmetic, resource, Lean and lexer oracles are diverse test oracles for the same reason. |

## The census

`aspect maintenance rust-census` regenerates [rust-census.md](rust-census.md)
from the STATUS tables in `.aspect/rust-census.axl`. A pull request that
changes a crate's status edits those tables. Never edit `rust-census.md` in
the same pull request as anything else: the merge gate rejects it. Refresh it
in a pull request of its own.

## The flip bar

A crate or module's Rust may be deleted once its Vesper port has full function
and 0 differences, at any speed:

1. The differential shows 0 differences over the crate's tests (for a compiler
   module, the full suite), and every test passes against the Vesper build.
2. The ABBA benchmark is run and its ratio recorded. A ratio above 1.5x Rust's
   time does not block the flip. Record it in the pull request, in the crate's
   STATUS in `.aspect/rust-census.axl`, and in one open speed follow-up issue
   per flipped crate.
3. The crate's Rust tests are replaced (see
   [record and replay](record-and-replay.md)).

## Running the flip gate

`aspect ci flip-gate -- <crate>` checks the first two points and prints the
census row. Paste its two output lines (verdict and row) into the pull
request.

1. **Configure.** Write `crates/<crate>/flip-gate.json`, or
   `scripts/ci/flip-gate/<module>.json` for a module outside `crates/`. List the
   build commands, the tests against the Vesper build, the differential, one
   `abba` entry per workload, and the Rust paths the census counts. Commands
   are argument arrays. Use an object with `argv` and `env` for
   command-specific variables, `cargo_target` and `args` for paths relative to
   Cargo's target directory, or `sequence` for commands that run in order and
   stop at the first failure. `scripts/ci/flip-gate/vesper-span.json` is a
   worked example.
2. **ABBA.** Either point `rust` and `vesper` at two commands that run the same
   workload once, and the gate alternates them Rust, Vesper, Vesper, Rust for
   30 epochs; or let the harness run its own ABBA and print
   `flip-gate pairs <workload> <rust_ns>:<vesper_ns> ...`, one pair per epoch.
   Use release builds on an idle host, and size each run at 0.1 s or more. The
   gate runs build and ABBA commands with `RUSTFLAGS="-C target-cpu=native"`,
   and the port harness builds the port objects for the same CPU features.
   `--portable` turns this off.
3. **Differential.** The differential command must exit 0. A harness that
   counts its cases prints `flip-gate differential differences=<D> cases=<C>`;
   D must be 0.
4. **Run** `VESPER_PORT_COMPILER=<vesper> aspect ci flip-gate -- <crate>`.
   Exit 0 is PASS, 1 is FAIL (a failing test, a difference, or a benchmark that
   could not run), 2 is INCONCLUSIVE (a skipped check, a dry run, or too few
   epochs for an interval), and 3 is a configuration error. The interval is
   the exact binomial median interval of `vesper-bench`, on exact ratios.
5. **Flip.** On PASS, make Vesper the only build and delete the Rust, replace
   the Rust tests, and update the crate's STATUS in
   `.aspect/rust-census.axl`.

How a crate carries its Vesper port and how the Rust tests move is in
[porting a crate](porting-a-crate.md).
