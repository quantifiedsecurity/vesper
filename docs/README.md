# Documentation

The [manuscript](manuscript/README.md) is the specification of Vesper's
language and platform. Its Typst sources produce the
[published PDF](https://vesper-lang.org/vesper-specification.pdf). The pages
here describe implementation APIs and workflows and link to the manuscript
rather than repeat it.

## Workflows

- [Build and test with Bazel](bazel.md)
- [CI platform lanes](ci-platforms.md)
- [Interface comparison and offline package resolution](package-workflows.md)
- [Local CAS commands](cas-workflows.md)
- [Offline dependency audits](package-audits.md)
- [Offline builder-attestation checks](builder-attestations.md)
- [Local Lean artifact audits](proof-audits.md)
- [Native SIMD scanner](simd-scanner.md)

## Design notes

- [Anvil: the `@test` harness](rfcs/vesper-anvil.md)
- [JSON construction and assertions](rfcs/json-construction.md)
- [Source contracts and destination passing](rfcs/source-contracts.md)
- [The §4.6 showcase](rfcs/chapter4-showcase.md)
- [Trusted axioms in compiled packages](rfcs/trusted-axioms.md)

## Maintenance

- [Rust exit](maintenance/rust-exit-plan.md) and the generated
  [Rust census](maintenance/rust-census.md)
- [Porting a Rust crate to Vesper](maintenance/porting-a-crate.md)
- [Record and replay](maintenance/record-and-replay.md)
- [Repository lint](maintenance/repository-lint.md)
- [Checking a verification receipt](maintenance/certificate-replay.md)
- [Certificate kernel trust inventory](maintenance/certificate-kernel-inventory.md)
- [Production proof coverage](maintenance/native-verifier-coverage.md),
  the [native verifier corpus](maintenance/native-verifier-corpus.md) and the
  [lexer progress argument](maintenance/native-verifier-lexer-progress.md)
- [Native verification of scanner conditions](maintenance/native-scanner-vcs.md)
- [Measuring the counterexample prepass](maintenance/concolic-prepass.md)
- [RegionSeq Wasm execution matrix](maintenance/region-sequence-wasm.md)

Library APIs and examples are documented with their
[crates](../crates/README.md) and packages. Machine-readable reports, proof
fixtures, licenses and source manifests under `docs/` keep their paths for
tooling and reproducibility.
