# @vesper/ir-opt-policy

The native optimizer policy around [@vesper/ir-opt](../vesper-ir-opt/README.md)'s
pass. It gives the same program and statistics as running the pass on every
block, but skips the blocks that memory forwarding cannot change. The driver
(`@vesper/driver-front`), `@vesper/library-ir` and `@vesper/verified-input`
use its screen.

| File | Contents |
|---|---|
| `src/screen.ves` | The block screen (`screen_program`): `block_may_improve` (a sink read of a local with an earlier instruction on its place), then `block_can_improve` (the walk of each scalar sink read's state back across disjoint writes) |
| `src/lib.ves` | `policy_words`: `@vesper/ir-opt`'s `ir_opt_words` with forwarding only on the kept blocks (`forward_program_kept`), and the entries |

`@vesper/ir-opt` works per block, so the policy is a mask over the block rows.
