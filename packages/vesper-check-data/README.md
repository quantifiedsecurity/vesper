# @vesper/check-data

The data every checker pass shares. Types are `u32` ids in a hash-consed
arena, names are interned symbols, and tables are flat with sorted rows.
Equal types have equal ids, so comparing types is one word compare. The
checker passes (`@vesper/check-core-typing`, `@vesper/check-effects`,
`@vesper/check-fip` and others) are built on these tables.

## Tables

| File | Contents |
|---|---|
| `src/names.ves` | `Names`: interned symbols; symbol 0 is `""`. Also the reserved names the checker uses |
| `src/types.ves` | The `Types` arena (`TypeNode`, `RowNode`, `EffNode`), `display`, `debug_type`, `substitute`, `substitute_row`, `default_type` |
| `src/world.ves` | `World`: ADTs, generics, variants, fields, effect rows, expression types, partial and overflowing operations, with the lookups `constructor`, `mode_of`, `field_step`, `vector_words`, `effectful_row`, `expr_type`, `is_partial`, `may_overflow` |
| `src/diag.ves` | `Diags`: diagnostics as rows over one text buffer, with `digest` |
| `src/input.ves` | `read_ctx`: the decoder of a pass's input |
| `src/util.ves` | `fold` (FNV-1a), table accessors, decimals, reusable vector pools |
| `src/row_slots.ves` | `RowSlots`: a table of optional row numbers, one word each |
| `src/id_slots.ves` | `IdSlots`: a table of optional 32-bit ids, four bytes each in native code |
| `src/lib.ves` | `pack_text` and the package's own entries |

Read a table through its accessors (`Types::node`, `World::adt`, ...), not
its raw fields, so a layout can change without touching callers.

## Input format

A pass's input is one `Str` of little-endian `u64` words: the names, the
types in post-order, the world sections, and then the pass's own task words.
[`@vesper/check-world`](../vesper-check-world) builds this stream from the
parse (`@vesper/ast`) and the collected world (`@vesper/check-collect`).
`read_ctx(inout r, in b)` rebuilds the tables and leaves the reader at the
task's words. When a field is added, append its words at the end of the
world section in both the writer and `read_world`, so existing inputs stay
valid.

Entries return text packed into words by `pack_text`, so a JIT entry that
takes one `in Str` can return a whole report.
