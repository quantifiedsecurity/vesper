# @vesper/codegen-export

The export ABI of `vesper build --lib`: the interface planner, the interface
file, the Rust binding generator (ABI v1 to v4), and the `@export` directive
reader. `@vesper/export-build` and `@vesper/cli` use it. The glue that
defines the exported wrapper functions is the sub-package
[`glue/`](glue) (`@vesper/codegen-export-glue`), built on
`@vesper/cranelift-native`.

## Pipeline

1. `plan.ves` decides which public functions a library exports, the ABI type
   of every parameter and result, the declarations of the types they reach,
   and the refusals. The checker's answers about each type (class, mode,
   layout and declaration) come with the input.
2. `handoff.ves` turns the plan into the binding generator's input.
3. `json.ves` writes the interface file (`--interface`), and the binding
   generators write the Rust binding text (`--rust-binding`).
4. `native.ves` derives the parts of `@vesper/native-lib`'s request that come
   from the library interface: the roots of the library task and the wrapper
   signatures.

## Entries

- `export_plan(in input: Str)` and `export_plan_bytes`: the planner's answer.
- `export_files_of_plan` and `render_export_files`: the interface file and
  binding text of a plan, or `None` when the planner refused.
- `binding_text(in input: Str) -> ChunkSeq[u64]`: the binding text of one
  library interface and its binding options, as `pack_text` words.
- `interface_text(in input: Str)`: the interface file.
- `directives_dump(in input: Str) -> ChunkSeq[u64]`: the parsed directives of
  a source for one target.

## Layout

- `iface.ves`: the interface tables (`Iface`). Names are `@vesper/check-data`
  symbols and `AbiType`s are hash-consed nodes, so equal types have equal
  ids. The type predicates `owning`, `words` (`abi_words`), `mirrored`,
  `lent`, `handle_of` and `array_elem` live here.
- `text.ves`: byte-sequence helpers and `StrSet`, a sorted string set.
- `binding.ves`: `Gen` (interface plus options), the v1 generator and the
  shared pieces (`rust_type`, `ident`, `camel`, `error_variant`, copy types).
- `binding_v2.ves`: the v2 and v3 generator: handle types, views, wrappers,
  methods, `repr` mirrors.
- `binding_v4.ves`: trees, `<Elem>Seq` views and lent extern handles.
- `directives.ves`: the directive reader and a parser for instance type
  arguments.
- `attributes.ves`: module export attributes and their source ranges.
