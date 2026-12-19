# @vesper/check-loops-atomics

The loop, try/Option, atomics and stack-bound checks of the compiler, on the
checker data of [`@vesper/check-data`](../vesper-check-data/README.md).

| File | Contents |
|---|---|
| `src/control.ves` | Where `break`, `continue` and `return` may jump, the frame of a `for` over a range, and `?` on `Option`: `Control` (the frame stack), `visit`, `check_bodies` (E0213, E0200) |
| `src/atomics.ves` | The atomic and worker preludes a module needs, the operation, order and worker rules, and the private cell on Place IR (E0820 to E0824) |
| `src/stack.ves` | The stack-bound report over a call graph (Tarjan, longest path), with the eBPF kernel rules: `read_graph`, `validate`, `report`, `ebpf_rules`, `write_report` |
| `src/ast.ves` | `Exprs`: flat expression, pattern and function rows |
| `src/out.ves` | Diagnostics as text lines |

## Design

A function body is one row per expression with its children as a range of
one shared pool (`Exprs::kid`), so a walk is a loop over indices. A method
name, an order literal or `Atomic` is one symbol compare, and `Atomic[T]` one
node compare. Read the tables through the accessors (`Exprs::row`, `kid`,
`pat`, `function`), not the raw fields.

The control rules depend only on where an expression sits, so `control.ves`
walks a body with a stack of control frames (function or closure, loop,
`for`, handled body, region block, handler clause). The loop rules that need
the checker's environment are in
[`@vesper/check-core-typing`](../vesper-check-core-typing/README.md): moves
on a back edge (E0312), linear bindings a jump drops (E0302), the merge of
`break` environments (E0309), and jumps across an `inout` loan or linear
handler state (E0402).

## Entries and inputs

Each entry takes the check-data world followed by its task words and returns
text packed by `pack_text`.

- `check_loops_control`: the world's functions (`read_fns`), with `Handle`s
  marked as region blocks.
- `check_atomics`: the world's `atomic_prelude` and `workers_prelude`, its
  functions, the module's items (`read_items`) and the Place IR's `Read`,
  `Write` and `Project` instructions with each function's locals,
  parameters and value types (`read_ir`).
- `check_stack_bound`: one `StackGraph` and its `StackBoundPolicy`
  (`read_graph`).
