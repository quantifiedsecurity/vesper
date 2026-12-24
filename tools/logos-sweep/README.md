# Logos replay of every Lean model

`tools/logos42` replays three fixed closures with the pinned
[Logos](../logos42/README.md) checker, under a sealed receipt and a tamper
suite. This sweep reuses that same sealed root to replay **every** module under
`lean/` (plus the Lean4Lean helper sources they import) and the §11
extraction fixtures in `tests/fixtures/lean_extract` (extracted module plus its
proof script), so that no audited model rests on Lean's own kernel alone.

```sh
# after aspect ci prepare-logos42 -- ROOT
VESPER_LEAN="$(elan which lean)" aspect ci logos-sweep -- ROOT report.json
# or directly
cargo +1.101.0 build --locked -p vesper-oracles --bin logos42
aspect maintenance logos-sweep sweep -- --root ROOT --driver target/debug/logos42 \
  --vesper bazel-bin/shipped/vesper --lean "$(elan which lean)" --report report.json
```

CI runs it in `.github/workflows/logos-sweep.yml`: nightly on main, and on PRs
that touch Lean models, the extractor, extraction fixtures, the Logos tooling
or the Lean toolchain. It takes about 40 minutes on a GitHub runner, so it is
not part of the required BuildBuddy checks; the fixed three-closure
`logos42_acceptance` suite runs in the Native and acceptance scripts check
([platform validation](../../docs/ci-platforms.md)).

## What it does

1. `logos42 --verify-setup-source ROOT` checks the sealed root's source
   inventory, which binds the `Export.lean` the sweep compiles.
2. Compiles every module from source with the pinned Lean 4.35.0 (no prebuilt
   objects are accepted), in dependency order and in parallel.
3. `Sweep.lean --plan` partitions the modules into the fewest batches it finds
   whose joint import closures declare each name once (several fixtures each
   define `main`, and every extraction fixture has its own `Vesper` prelude).
4. For each batch, `Sweep.lean` imports the closure with `importAll`, exports
   every declaration that is neither `unsafe` nor `partial` with the pinned
   lean4export, refuses if the exporter visits any other set, and writes the
   exact name/kind inventory. The sealed `logos-kernel --check-manifest` bridge
   checks the whole export with Logos (no trusted prefix) and then requires
   Logos' checked environment to contain exactly that inventory.
5. On the smallest batch a coverage control drops one entry from the inventory;
   the bridge must refuse it.
6. Writes a JSON report with per-batch and per-module counts.

## Declines

Logos can *decline* a declaration when it reaches a resource limit. The sweep
allows zero declines and reports the failing declaration. Any Logos
*rejection* also fails the sweep.

## What it does not establish

The skipped `unsafe`/`partial` declarations are the compiler's `_unsafe_rec`
implementations of recursive definitions; the kernel-visible definitions are
replayed. Axiom-policy auditing stays with `vesper proof-audit` and the other
audits. The exporter, this adapter, Logos, the Lean compiler and the host
remain trusted; external replay is not a proof of any of them.
