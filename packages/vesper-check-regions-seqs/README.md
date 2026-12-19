# @vesper/check-regions-seqs

The checker's region, sequence, string, array, tiled and vector rules that
are functions of types and of the `World` tables, on
[`@vesper/check-data`](../vesper-check-data/README.md). Types are `u32` ids
in the hash-consed arena, names are interned symbols, and diagnostics are
rows of one text buffer.

| File | Contents |
|---|---|
| `src/regions.ves` | Region types: region rows, `RegionBox` and `Watermark` types, handle types, `normalize`, `validate_type`, `region_display`, source labels, `mismatch` |
| `src/seqs.ves` | Sequence, slice and string types, `holds_sequence`, `resolve` with the operation properties, the sequence world rule (E1520), and array element types. An operation is a `u32` code (`SeqOp` 1-41, `Wide` 64 + index, `StrOp` 100 + order); method names are one interned table (`SeqNames`) |
| `src/strings.ves` | The static-text rule for `-> Str` functions (E1530), over the results `@vesper/check-core-typing` (`str_results`) finds and hands over by function name (`StrBodies`) |
| `src/tiled.ves` | `TiledSeq` types and the ADT rules (E1501, E1502, E1503) |
| `src/vector.ves` | Vector element kinds and shapes, `type_error`, `layout_words`, profiles, `isa_row_entry` (E1404). `Shape` is a copy struct; `elem` 0 means none |
| `src/isa.ves` | The `Isa` discipline over the `@vesper/ast` tree (E1401, E1402, E1403) |
| `src/lib.ves` | The entries and the signature input section (`read_sigs`) |

The region flow rule (E0796) is checked by `@vesper/stage2`
(`region_flow.ves`) and `@vesper/check-lower-input` (`rewind.ves`), and the
constant array rules by `@vesper/check-lower-input` (`consts.ves`).

## Input

The input is the check-data world followed by a section of its own:
function signatures in name order (name, span, result, and each parameter's
name, pass, type and span), each ADT's span, and each field's temperature
(0 none, 1 hot, 2 cold) in `World::fields` order. `read_sigs` in
`src/lib.ves` decodes it into `Sigs`.
