# @vesper/check-fip

The fip checks of the checker. They verify `@fip` functions (zero
allocations and deallocations on every path, `Box::new` paired with an
unpacked reuse slot, `Box::new_in_caller` into the caller's slot, no `Alloc`
effect) and reject `Box::new_in_caller` outside them. The package is built on
[`@vesper/check-data`](../vesper-check-data/README.md).

| File | Contents |
|---|---|
| `src/ast.ves` | The function bodies as flat node tables over one list pool, and `read_ast` |
| `src/layout.ves` | `layout_size`, memoized per type id, which slot matching reads |
| `src/state.ves` | The fip state as rows: slots, name-ordered bindings, (name, path) moves |
| `src/check.ves` | `Fip`: the checks |
| `src/lib.ves` | The entries `check_fip` (text), `check_fip_count` and `check_fip_decode` |

The input is the check-data world followed by the fip task section
(`ast.ves`). `check_fip` returns one line per diagnostic: code, span start,
span end, message.
