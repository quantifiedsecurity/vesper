# @vesper/pact

Canonical trait goals and tabled trait resolution for Vesper Pact ([manuscript §§6.2–6.3](../../docs/manuscript/README.md)).

The package is standalone. A caller hands it a versioned, id-only program as a word stream and asks queries about it. Every entry returns an `S` value whose `out` words and `txt` bytes hold the answer.

* `program_check` validates the program shape and reports sorted diagnostics.
* `solver_new` and `s_solve` build a solver over a validated program and answer one query. The answer is one of five outcomes:
  * proven, with a checkable derivation;
  * ambiguous;
  * no solution, with a deterministic failure tree;
  * unsupported;
  * overflow.
* Coinductive proofs are marked in the derivation.
* `coherence` enforces the covered-first orphan rule and the no-overlap rule for canonical impls, and checks associated values. Named models are exempt. `orphan_check` checks one conformance against the orphan rule.
* `derivation` validates certificate terms and re-checks a proof without search. Malformed ids, arities, variable kinds and instantiation arguments return a message in `txt`.
* `canonicalize` puts a query in canonical form: its environment, binders and goal, or the duplicate label or undeclared placeholder that stops it.
* `conformance_env_of` builds the environment of a conformance, and `query_check` validates a query against a validated program.

Run `coherence` and reject its diagnostics before accepting solver evidence for a declaration set. `program_check` validates the shape only; it does not enforce coherence. In an incoherent program, overlapping impls can produce identical substitutions, which the solver treats as one answer even when their evidence differs. A checked derivation establishes that its recorded declaration applies, not that it is globally unique.

## Tests

`tests/goldens/pact` replays recorded calls of the exported entries, with the `out` and `txt` each returned, and `mutants.json` lists the edits to the sources that the replay must catch. Run it with `aspect acceptance test-goldens`.
