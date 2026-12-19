# Trusted axioms in compiled packages

A `@trusted` declaration states a fact that the verifier assumes instead of
proving. Packages use it for algebraic facts that the source verifier cannot
prove, such as the ghost `Set` and `Map` laws in `@vesper-std/verify`:

```vesper
@trusted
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

Manuscript §4.5 ("Trusted Axioms") is the specification. This note describes
how the compiler implements it.

## Shape

A trusted declaration is a function with:

- the `@trusted` attribute;
- an empty block;
- no result type and no effect row;
- at least one `ensures` clause;
- optionally a `where` clause, which is its precondition.

Generic and ghost parameters are allowed. The declaration is erased like a
ghost function: it emits no code and nothing calls it at run time.

## Pins

A declaration is admitted only when the BLAKE3 digest of its exact source span,
from `@` to the closing brace, is pinned. Any edit changes the digest, so the
package stops building until someone reviews the declaration and pins it again.
Pins come from two places:

- the package manifest:

  ```toml
  [verify]
  trusted = [
      "c090967834c0be31919f0159c619ace5fb493c72f4326522458bfbe896b4bab7", # map_empty_get_axiom
  ]
  ```

- `vesper verify --allow-trusted DIGEST`, once per digest. These pins are added
  to the manifest's pins.

An unpinned declaration is an error that names the digest to add. The compiler
never adds a pin itself.

There are two digest formats:

| Format | Used for |
| --- | --- |
| `vesper-trusted-boolean-lemma-v1` | Boolean lemmas, whose signatures go through `parse_contract` (`trusted.ves`) |
| `vesper-trusted-axiom-v2` | Typed and generic axioms over the source span (`trusted_axiom.ves`) |

## Verification

`@vesper/verify-source::trusted_axiom` runs before any other verification. It
scans the module for the shape above, checks each declaration's pin, and blanks
out every admitted declaration (newlines kept) so that neither the source
verifier nor `@vesper/check-diagnostics` sees its `where` and `ensures`
clauses. An unpinned typed declaration stays in place, where the boolean
`@trusted` path either admits it under its own pin or rejects it.

The Stage 2 loader (`packages/vesper-stage2/src/loader.ves`) reads the
manifest's `[verify] trusted` list into the trust policy for each package it
builds.

The verifier does not check that a generic axiom's precondition is
satisfiable. The reviewer who pins the digest is that check, and the audit
report says so.

## Using an axiom

A ghost statement `name(args);` checks the axiom's `where` predicate with the
arguments substituted, then assumes its `ensures`. This works only for Boolean
claims. A call to a typed trusted axiom is rejected as unsupported, not
ignored.

## Audit

- `vesper verify --json` and the Stage 2 build report list every admitted or
  denied axiom with its path, span and digest (the `trusted_axioms` rows,
  written by `packages/vesper-cli-commands/src/trusted_report.ves`).
- The trusted axioms are part of a proof receipt's key
  (`packages/vesper-coma/src/receipt_key.ves`), so a cached proof that
  depended on an axiom is invalidated when the axiom changes.

A trusted axiom is part of the package's trusted computing base: a false axiom
makes every proof that uses it unsound. Prefer a checked Lean proof wherever
one is practical.

## Bootstrapping

`@vesper/verify-source` depends on `@vesper-std/verify`, so the bootstrap seed
compiles that package every time it builds the compiler. A seed that cannot
admit an axiom cannot build a `@vesper-std/verify` that contains one. Refresh
the seed before a change to the admission rules lands in a package the seed
builds.

## Not covered

- Checking that generic preconditions are satisfiable.
- Calling typed axioms as ghost statements.
- Replacing these axioms with Lean proofs, which is the direction §4.5 states.
