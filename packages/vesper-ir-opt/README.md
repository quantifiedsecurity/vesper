# @vesper/ir-opt

The compiler's `ir_opt` pass over [@vesper/place-ir](../vesper-place-ir)'s
tables, using [@vesper/egraph](../vesper-egraph/README.md)'s e-graph: memory
forwarding and `@fip` constructor reuse. The driver runs it through
[@vesper/ir-opt-policy](../vesper-ir-opt-policy/README.md).

| File | Contents |
|---|---|
| `src/forward.ves` | Memory forwarding: per block, places, `disjoint` pairs, state terms, twelve rounds, the first earlier scalar of the read's type in its class; operand and terminator rewrite |
| `src/reuse.ves` | `@fip` constructor reuse: topological order, joins, reuse slots, `BoxReuse` and call slots |
| `src/view.ves` | Values, locals, places as text, the place graph's overlap |
| `src/lib.ves` | The entries `ir_opt_entry` and `ir_opt_words` |

The reuse rules union an allocation with every slot of the same `(key, rank)`
tag. Each object has one tag and ranks are unique per key in a block, so the
classes are the tag classes; `reuse.ves` compares the tags instead of running
a relation join, which `@vesper/egraph` does not have.

The world questions of the reuse pass (whether fip is active, box inner
types, pattern box slots, slot keys, caller-slot functions) come in as facts
after the program. Threading tokens and validating the result are left to
the caller.
