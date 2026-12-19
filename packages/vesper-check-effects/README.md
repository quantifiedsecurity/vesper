# @vesper/check-effects

The capability effect rules of the checker: `ConstTime`, `Realtime`,
`DetFloat`, `ConstDenorm`, the realtime bus `RtBus`, and the secret
discipline with its interprocedural facts (secret-parameter inference,
inferred `inout` outputs, secret resumes). It also extracts the policy
inputs of the native verifiers from an accepted world. It is built on
[`@vesper/check-data`](../vesper-check-data/README.md): types are `u32`
ids, names are interned symbols, and every table is flat.

| File | Contents |
|---|---|
| `src/prog.ves` | `Prog`: an index graph of expressions and patterns over one word pool, with function, parameter, effect and call tables, and `read_prog` |
| `src/kinds.ves` | Expression, pattern and statement kinds and the pool's record layouts |
| `src/keys.ves` | `Keys` (sorted `u64` sets) and `Sums`, the interprocedural facts |
| `src/walker.ves` | The walk of one function body: scopes as one `Local` stack with marks, the call graph as a flat edge list, `secret_type` memoized by type id |
| `src/check.ves` | `check_world`: the fixpoint over summaries, both walks, the realtime recursion check, and the diagnostics in source order |
| `src/policies.ves` | The verifier policy inputs (`ConstTimeInput`, `RealtimeInput`, `DetFloatInput`, `ConstDenormInput`) |
| `src/codes.ves` | The E07xx diagnostic codes |
| `src/lib.ves` | The entries `check_effects` and `check_policies` (and their `_bytes` forms) |

## Input and output

The input is the check-data world followed by the task words: the
expression, pattern and pool tables, then every function (key, name, span,
result type, declared row, carried float effects, body and parameters),
every effect declaration with its operations, and the call instantiations.
`prog.ves` documents the node layout.

`check_effects` returns one text line per diagnostic: code, span, message,
help and related labels.
