# @vesper/crucible

The decisions of Vesper Crucible ([manuscript §22](../../docs/manuscript/README.md), excluding §22.3 `vesper migrate`): choice-tape property testing, coverage-guided fuzzing with a comparison-operand solver, SimPulse schedule exploration and a termination-checked shrinker. The package has no filesystem access, no clock and no property execution: property bodies belong to the caller, so control is inverted. The package proposes the next candidate, the caller runs the property and reports the outcome back.

| Area | What the package decides |
| --- | --- |
| Choice tape | The `u64` tape every drawn value and every SimPulse run/defer decision lives on, its `(len, sum)` shrink key and its text format `vesper-crucible-tape/1`. |
| Generator | The SplitMix64 generator and the draw of a `Source`: fresh values from the generator, replayed values clamped to the bound. |
| Shrinker | Span deletion, zeroing and value lowering as a step machine. Only candidates that still fail the same way, are generator-valid and are strictly smaller in the `(len, sum)` order are accepted. |
| Fuzzer | The corpus of coverage-novel runs (edges, comparison outcomes, operand closeness) and the bounded input-to-state replacement that solves comparisons. It is not an SMT solver. |
| Schedule search | The exhaustive search and the persistent-set DPOR with sleep sets over declared step footprints, with preemption bounds and state caching. |

`lean/CrucibleShrink.lean` proves the `(len, sum)` order well-founded and the modelled shrink loop terminating. `lean/CrucibleDpor.lean` proves that sleep-set exploration over an abstract transition system whose independent actions commute visits every Mazurkiewicz trace class of maximal executions; it models neither persistent sets, preemption bounding nor caching. Neither proof is about this package's code. `aspect ci check-crucible-lean-models` kernel-checks both models, audits their axioms and compares their executable fixtures with references: `smallerB` against the `(len, sum)` order, and the DPOR model's final states against every interleaving of random read/write programs.

The package's calls are replayed from `tests/goldens/crucible`.
