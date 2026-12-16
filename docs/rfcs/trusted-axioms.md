# Trusted axioms in compiled packages

Status: phase 1 implemented. The owner approved the design and the §4.5 text on 2026-12-16.

## Problem

#7612 adds ghost `Set` and `Map` specifications to `@vesper-std/verify`. It
also states 12 algebraic facts, such as this one:

```vesper
pub fn map_insert_other_get_axiom[K: mod copy + Eq, V: mod copy + Eq](
    ghost in m: Map[K, V],
    k1: K,
    k2: K,
    v: V,
)
    where k1 != k2
    ensures m.inserted(k1, v).get(k2) == m.get(k2)
{}
```

Stage 2 rejects the package with `source verification failed`. The refreshed
seed parses the ghost syntax. Dropping the 12 `_axiom` functions makes the
package build. Nothing in #7612 calls them yet.

Two parts of the verifier reject them:

1. `@vesper/verify-source` must prove every `ensures` in a module that has
   contract syntax. It has no recogniser for generic or `Map`-typed
   signatures. An empty body cannot establish the post anyway.
2. `@vesper/check-diagnostics` reports E1599 for a `where` value predicate on a
   generic function and for any `ensures` that reaches it.

## What already exists

`@trusted fn` is implemented but is not in the manuscript. It lives in
`packages/vesper-verify-source/src/trusted.ves` and `boolean_contract.ves`.

- The body must be empty, and the precondition must be satisfiable.
- The verifier assumes the claim instead of proving it.
- A ghost statement call `lemma(args);` checks the precondition and assumes the
  claim with the arguments substituted.
- A declaration is admitted only when the BLAKE3 digest of its exact source is
  pinned. The digest uses the `vesper-trusted-boolean-lemma-v1` format.
- `vesper verify --allow-trusted DIGEST` supplies pins.
- Reports list every admitted or unpinned axiom with its digest and span
  (`trusted_report.ves`, plus the `trusted_axioms` key in receipts).

There are two gaps:

- Only the boolean domain is supported, because the signature goes through
  `parse_contract`.
- Stage 2 compilation always uses an empty `TrustPolicy`, so a `@trusted`
  declaration in a built package is always denied.

## Proposal

Extend `@trusted` instead of adding a new keyword or attribute.

1. **Shape.** A trusted declaration is a function with:
   - the `@trusted` attribute;
   - an empty block;
   - a unit result;
   - no effect row;
   - at least one `ensures`;
   - optionally, a `where` clause, which is the precondition.

   It is erased like a ghost function. It is never callable outside ghost
   context, it emits no code, and nothing calls it at run time. Generic and
   ghost parameters are allowed.

2. **Pins live in the package manifest.** `Loom.toml` gains:

   ```toml
   [verify]
   trusted = ["<64 hex digits>", ...]
   ```

   The Stage 2 loader reads that list into the `TrustPolicy` it passes to
   `check_file`, instead of `trusted::empty()`. `--allow-trusted` keeps
   working, and its pins are added to the manifest's pins.

   The digest covers the declaration's exact source span, from `@` to the
   closing brace. Any
   edit to the declaration therefore changes the digest and the package stops
   building until someone re-pins it. An unpinned `@trusted` declaration is an
   error that names the digest to add. The error never adds the pin.

3. **The pin format gets a new version.** Typed and generic axioms do not have
   boolean truth tables. Their digest uses a new format string,
   `vesper-trusted-axiom-v2`, over the source span. The
   boolean format stays as it is for existing boolean lemmas, which keep their
   current pins.

4. **Verification.**
   - `verify-source` gets a recogniser that runs before `parse_contract`. It
     accepts the shape above, checks the pin, records a `TrustedDeclaration`,
     and erases the declaration from the text the front end sees. Removing the
     `where` and `ensures` along with it means `check-diagnostics` never sees
     them, so no E1599 is raised.
   - This step does not check that the precondition is satisfiable for generic
     axioms. The reviewer's pin is the check. The audit report says so.

5. **Using an axiom (phase 2).** A ghost statement `name(args);` checks the
   `where` predicate with the arguments substituted, then assumes the
   `ensures`. That needs `ghost_statements.ves` and `source_proof.ves`
   `call_modelled` to accept generic trusted callees whose terms are
   uninterpreted measure applications. #7612 has no callers, so phase 1 lands
   admission and erasure only. Until phase 2, a call to a typed trusted axiom
   is rejected as unsupported, not silently ignored.

6. **Audit.**
   - `vesper verify --json` and the Stage 2 build report include the
     `trusted_axioms` rows: path, span, digest, and admitted or denied.
   - A package that pins an axiom adds that axiom's digest to its receipt key,
     so a cached proof that depended on it is invalidated when the axiom
     changes.

## Proposed manuscript text

The following goes in §4.5, after the paragraph stating "Quantified protocol
theorems belong in checked Lean proofs." It also adds `@trusted` to the list of
attributes the grammar section already allows.

> *Trusted axioms.* A declaration marked `@trusted` states a fact the verifier
> assumes rather than proves. It must have an empty body, a unit result, no
> effect row, at least one `ensures` clause, and optionally a `where` clause as
> its precondition. It is erased like a ghost function and may be called only
> as a ghost statement, where the verifier checks its precondition and assumes
> its postcondition with the arguments substituted. A trusted declaration is
> admitted only when the BLAKE3 digest of its exact source is pinned, either in
> the `[verify] trusted` list of the package manifest or with
> `vesper verify --allow-trusted`. Editing the declaration changes the digest,
> and an unpinned declaration is rejected. Verification reports and proof
> receipts list every admitted and denied axiom with its digest and span. A
> trusted axiom is part of the package's trusted computing base: a false axiom
> makes every proof that uses it unsound. Prefer a checked Lean proof wherever
> one is practical.

## Bootstrapping

`@vesper/verify-source` depends on `@vesper-std/verify`, so the seed compiles
that package every time it builds the compiler. A seed that predates this
change cannot admit an axiom. The order is therefore:

1. Land this change.
2. Refresh the seed in its own PR.
3. Land #7612 with its pinned axioms.

## Converting #7612

- Add `@trusted` to each of the 12 `_axiom` functions in `set.ves` and
  `map.ves`.
- Run `vesper verify` to print the 12 digests, review each statement, and add
  the digests to `packages/vesper-std/verify/Loom.toml`.

## Out of scope

- Checking that generic preconditions are satisfiable.
- Replacing these axioms with Lean proofs. That is the long-term direction
  §4.5 already states.
