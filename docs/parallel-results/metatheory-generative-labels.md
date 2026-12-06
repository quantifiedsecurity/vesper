# Row-lacks, recursive-capture and generative-label foundations for #584

Base: `042c8590`. Branch: `codex/metatheory-row-lacks`.

This milestone extends `lean/Metatheory/Polymorphism.lean` using its existing
`Label`, `Row`, `Row.inst`, `compθ`, `liftθ`, `openθ` and `Ty.inst` definitions.
It adds a constraint context mapping each row variable to the user labels its
instances must exclude. `RowLacks.Respects` checks substitutions between two
such contexts; `RowLacks.Closing` additionally requires concrete row images.

## Proved

The central characterization is:

```lean
RowLacks.excludes Δ ρ l ↔
  ∀ θ, RowLacks.Closing Δ θ → Label.user l ∉ Row.inst θ ρ
```

This is both sound and complete for the stated interpretation. If a variable
does not exclude `l`, `expose_closing` constructs a permitted concrete
substitution that introduces `l`. `empty_closing` supplies a concrete witness
for every constraint context, so the universal interpretation is not vacuous.

The 25 new theorems also establish:

- Preservation of lacks constraints by substitution and substitution composition.
- Preservation under index shifting and lifting beneath a row binder.
- Opening with an open row whose variables carry the required constraints,
  and absence of the excluded label after a subsequent closing substitution.
- Agreement with the existing `Avoids` predicate on closed rows.
- General type-opening/substitution commutation for open rows, instantiating
  the opening row itself. The old closed-row `inst_open` theorem is derived
  from this general identity and remains available to all existing proofs.
- A constrained open row that excludes a label, rejection of an instance
  that captures that label, and a counterexample showing that syntactic
  `Avoids` alone is not stable under substitution into an open row.

## Validation

Both `metatheory_poly` tests pass with Lean 4.35.0. They compile the complete
model, check that all 312 theorem names have exactly one axiom report, and
reject missing reports, forbidden source escapes, diagnostics and any axiom
outside `propext`, `Classical.choice`, and `Quot.sound`. The headline list now
includes the new substitution, composition, lifting, opening, exact semantic
characterization and capture-counterexample results. Existing progress,
preservation, fuel safety and linear-exhaustion results are checked in the
same run.

## Recursive environment ownership

The additional 12 theorems state the restriction of the current recursive
closure calculus precisely. `vt_fixc_environment_copy` shows that a recursive
closure's environment has copy kind; `vt_fixc_resource_free` derives that its
exact resource context is empty, regardless of the function's own mode. The
recursive case of `head_pres` now uses this invariant directly.

`typed_fixc_only_discarded_resources` distinguishes ownership from discarded
ambient resources: a typing derivation can discard unrelated affine resources,
but the recursive value itself cannot own them. Direct captures of handles
and either affine or linear one-shot continuations are rejected. Resource
splitting also cannot assign the same live entry to two components; identical
component contexts must be empty.

The `RecursiveCapture` example uses the existing operational semantics. An
untyped recursive closure consumes its captured handle and calls itself.
Four steps reach another consumption of the same, now dead, id. That endpoint
has no step and is neither a value nor an abort. The current typing rules
reject this capture; this is a counterexample to admitting unrestricted
capture with the existing unfolding rule, not a counterexample to the proved
type safety theorem. Supporting noncopy recursive environments requires a
different ownership or unfolding discipline and a new preservation proof.

```sh
VESPER_LEAN=/tmp/lean-4.35.0-linux/bin/lean cargo +stable test --locked --test metatheory_poly
cargo +stable clippy --locked -p vesper --test metatheory_poly --no-deps -- -D warnings
cargo +stable fmt --all -- --check
python tools/bazel/sync_build_files.py --check
git diff --check
```

## Generative handler labels

Base: `a3d332b8`. Branch: `triage/584-generative-labels`.

`lean/Metatheory/Labels.lean` is a new standalone calculus. It does not import
or change `Closures.lean` or `Polymorphism.lean`. It covers the generative-label
item of #584 for a fragment with functions, capabilities, deep handlers and
effect rows, but without modes, resources or row polymorphism.

- The typing judgment carries a label context Σ (`LCtx`) that maps each
  allocated runtime label to its operation signature.
- `handle body ret cls` binds a capability variable in `body`. [T-Handle]
  checks `body` against every label that is fresh for Σ, with that label in
  the body's row. The result type and the frame's own row are fixed before the
  label is chosen.
- Evaluating `handle` allocates the configuration's counter as a new label,
  extends Σ, substitutes the capability and bumps the counter. Each handler
  instance gets its own label.
- `perform` is caught by the nearest frame with the same runtime label. Frames
  of other instances are transparent, even when they come from the same handler
  code or have the same signature.

### Proved

All 54 theorems compile with Lean 4.35.0 and depend on no axioms other than
`propext` and `Quot.sound`.

- `preservation` and `preservation_steps`: a step keeps the type, the row and
  the closed context. The label context may grow, and it stays fresh above the
  counter.
- `progress`: a closed typed configuration is a value, steps, or performs an
  unhandled label that its row admits. `progress_pure` covers the empty row.
- `type_safety`: no configuration reachable from a pure closed typed program
  is stuck.
- `perform_handled`, `reachable_perform_handled` and `no_unhandled_effect`:
  every reachable `perform` sits inside a frame of its own instance.
- `gen_label_fresh` and `frame_allocated`: the generated label differs from
  every allocated label, and every frame's label lies below the counter.
- `capability_escape_rejected` and `performing_closure_escape_rejected`: a
  handler cannot return its own capability, or a closure that performs it.
- In the worked example, the outer handler passes a closure that performs its
  capability to a function that installs a second handler of the same
  signature and calls the closure inside it. `lexicalProgram_typed` types the
  program with the empty row. `lexicalProgram_runs` evaluates it to the outer
  handler's answer. `global_label_misroutes` collapses the same program point
  to one global label (`collapse_performPoint`), and there the inner handler
  catches the operation. The wave-eight calculus rejects this program because
  its instance row would have to avoid a label handled inside.

`tests/metatheory_labels.rs` audits the source (no `sorry`, `admit`, axioms,
imports or other escapes, and every theorem audited once) and, with
`VESPER_LEAN` set, compiles the model and checks the axiom report. The model is
also in the standalone list of `scripts/lean-model-plan.json`.

### Restrictions lifted, and what this does not cover

Within this calculus, the wave-eight global-label restriction is gone. A
closure that performs a capability can run under another handler of the same
effect and still reach its lexical handler. Labels exist only at runtime, and
the typing derivation holds for every fresh label.

The calculus is separate from `Polymorphism.lean`. It has no `∀ρ`, so it does
not yet show that `rapp` can drop its `Avoids` premise. It also has no modes,
so continuations are multi-shot functions and Theorem 2 is not restated. Joining
the two calculi into one soundness theorem remains open.

```sh
lean lean/Metatheory/Labels.lean   # Lean 4.35.0
VESPER_LEAN=.../lean cargo +1.100.0 test --locked --test metatheory_labels
```

## Remaining scope

`HasType.rapp` still requires `RowClosed`; this milestone does not lift that
restriction or extend progress/preservation to open row instantiation. Doing
so requires tracking constraints in typing and transforming expression-level
row annotations consistently with `inst_open_general`.

Generative labels now have their own calculus (above), but they are not yet
part of the polymorphic, moded calculus. Still open: moving Σ and instance
dispatch into `Polymorphism.lean` (or a successor) so that row-polymorphic code
can handle a label without the `Avoids` premise, together with linear
continuations and Theorem 2; first-class System F type abstraction and
application; a redesigned recursive closure discipline that allows affine and
linear environments; and a combined soundness theorem. The existing
metatheory models remain fragments. These theorems do not establish soundness
of the Rust compiler or the entire manuscript, and do not close #584.
