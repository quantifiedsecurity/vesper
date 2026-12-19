# Migration shadow execution

`vesper migrate` (the C header and Rust crate lifters and the `.vsys`
synthesizer) is the Vesper package
[`packages/vesper-tool-migrate`](../../packages/vesper-tool-migrate). It is
built with the shipped compiler as the `vesper-migrate` tool and checked
against the recorded answers in `crates/vesper-tools/goldens/migrate.answers`
(`crates/vesper-tools/tests/vesper_tools.rs`). The kernels it calls are the
`@vesper/migrate` package in [vesper/](vesper/src/lib.ves).

This crate holds the differential shadow harness, [`shadow`](src/shadow.rs):
it runs a legacy implementation and its replacement over generated inputs and
reports the first divergence. Finite differential testing is not an
equivalence proof. `shadow::run_live` needs hardware isolation (Intel PKU or
Arm POE) and compares return bits and buffer mutations without parent-side
retries. Its tests are in `tests/shadow.rs`, over the legacy codec fixture in
`tests/fixtures/legacy_codec`.

Set `VESPER_PORT_COMPILER` to a working compiler before building the crate;
`build.rs` compiles the Vesper kernels with it.
