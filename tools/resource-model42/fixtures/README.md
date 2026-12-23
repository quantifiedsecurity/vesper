# Fixed kernel snapshot controls

Fixed, handwritten Lean controls, isolated from the production model. No
ordinary model or acceptance module imports them. The exporter receives the
compiled module inventory, not expected answers or acceptance flags.
[The resource model tests](../../../tests/cli/lean-models/src/resource_controls.ves)
check the replay and refusal cases below.

| Module | Public theorem roots | Boundary exercised |
| --- | --- | --- |
| `ResourceSnapshotTotal` | `ResourceSnapshotTotal.total_correct`, `ResourceSnapshotTotal.tree_correct` | Genuine total Nat/tree recursion, exact retained safe declarations, compiler-helper accounting, final strict replay. |
| `ResourceSnapshotUnsafe` | `ResourceSnapshotUnsafe.anchor` | An unrelated safe root cannot hide an explicit unsafe declaration. |
| `ResourceSnapshotPartial` | `ResourceSnapshotPartial.anchor` | Source partial recursion's opaque public facade cannot become projected proof authority. |
| `ResourceSnapshotFakeHelper` | `ResourceSnapshotFakeHelper.safe_suffix_correct` | A safe user declaration named with `_unsafe_rec` must be retained exactly. |
| `ResourceSnapshotFakeUnsafe` | `ResourceSnapshotFakeUnsafe.anchor` | An unsafe declaration named as an existing safe parent's helper, without compiler association, must be refused. |
| `ResourceSnapshotAxiom` | `ResourceSnapshotAxiom.exposed` | Honest retention is not proof approval: the final strict axiom policy must reject the project axiom. |

The unsafe and divergent declarations are metadata and refusal controls; they
are never executed. None of the fixtures contains a generated source template,
projector expected-result input, native-decision shortcut, or fake model
answer.

## Declaration metadata

The compiled controls have these `ConstantInfo` records:

| Declaration | Form and safety metadata |
| --- | --- |
| `ResourceSnapshotTotal.total`, `.leaves` | Safe definitions, `unsafe=false`, `partial=false`; each has a compiler-generated helper with `partial=true`. |
| `ResourceSnapshotPartial.sourcePartial` | Opaque facade, `unsafe=false`, `partial=false`; its generated helper has `partial=true`. |
| `ResourceSnapshotUnsafe.explicitUnsafe` | Definition, `unsafe=true`, `partial=false`. |
| `ResourceSnapshotFakeHelper.user._unsafe_rec` | Safe definition, `unsafe=false`, `partial=false`, with the safe `user : Nat` parent. |
| `ResourceSnapshotFakeUnsafe.ordinary._unsafe_rec` | Definition, `unsafe=true`, `partial=false`, with a safe `ordinary : Nat` parent. |
| `ResourceSnapshotAxiom.projectFalse` | Axiom, `unsafe=false`, `partial=false`. |

`#print axioms` is empty for both Total roots and the FakeHelper root, and
exactly `[ResourceSnapshotAxiom.projectFalse]` for
`ResourceSnapshotAxiom.exposed`.

## Colliding theorem proof variants

Six further modules form two A/B pairs. Each module of a pair declares exactly
the same `shared` theorem name, universe parameters `[u]`, and type
`∀ (α : Sort u) (a : α), a = a`, with structurally distinct proof bodies. A
uses `Eq.refl`; B calls its own `alternate` theorem.

| Aggregator | Imports in source order | Imported canonical `shared` record | Other source proof |
| --- | --- | --- | --- |
| `ResourceSnapshotAliasClean` | `ResourceSnapshotAliasCleanA`, `ResourceSnapshotAliasCleanB` | B, referring to `ResourceSnapshotAliasClean.alternate` | A, direct `Eq.refl`; both proofs are axiom-clean. |
| `ResourceSnapshotAliasAxiom` | `ResourceSnapshotAliasAxiomB`, `ResourceSnapshotAliasAxiomA` | A, direct `Eq.refl`, axiom-clean | B, referring to `ResourceSnapshotAliasAxiom.alternate`, whose proof depends on `ResourceSnapshotAliasAxiom.forbidden : False`. |

The import orders are chosen from Lean's observed behaviour, which selects
the later import's record in both aggregators; do not assume a fixed
first-wins or last-wins rule when changing them. `#print axioms` is empty for
both canonical `shared` theorems and for the clean `alternate`; the negative
`alternate`'s axiom closure is exactly `[ResourceSnapshotAliasAxiom.forbidden]`.

The canonical control roots are `ResourceSnapshotAliasClean.shared` and
`ResourceSnapshotAliasAxiom.shared`, and the helper theorems are
`ResourceSnapshotAliasClean.alternate` and
`ResourceSnapshotAliasAxiom.alternate`. Each pair has one noncanonical,
distinct source proof, so the snapshot must represent it under a fresh
reported alias while preserving the selected canonical record exactly.

An audit must check the canonical root and every reported alias through the
strict CLI with the same standard-axiom policy. In the negative case,
requesting the bad helper theorem on its own does not show that the alternate
`shared` proof was preserved or audited. The decisive check is that the clean
canonical root passes while the reported alias carrying the other `shared`
proof is denied.
