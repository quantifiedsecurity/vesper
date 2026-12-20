# @vesper/shadow

The differential shadow harness of the design (§29.3, `@differential_shadow`): run a legacy implementation and its replacement over the same inputs and report the first input on which they differ.

* `run` takes the boundary cases, a generator over a seeded `SplitMix64`, and the two sides. Each side is a function `fn(in I) -> O`. An outcome is the returned value or a builtin failure (`RuntimeFault` or `ArithmeticFault`), so a side that faults is an observation, not a harness failure.
* A `ShadowReport` carries the seed, the number of cases run and the first `Divergence` (case index and both outcomes). `case_input` regenerates the input of a case from `(seed, case)`, so every report is reproducible.
* `shrink_bytes` reduces a diverging byte input greedily: it deletes chunks, then lowers bytes, keeping each candidate on which the predicate still holds.
* `SplitMix64` produces the same stream as the Rust harness it replaces: `next_u64`, `below_or_eq` and `bytes`, where one draw in four copies a caller-provided prefix.

`run` executes the legacy side in the calling process, so a report says `Isolation::Unavailable`. Finite differential testing is not an equivalence proof, and `limitation` returns that sentence for reports to print.
