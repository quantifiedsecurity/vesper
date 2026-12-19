# @vesper/check-names-packages

The package assembler of the compiler. Given a package graph, it parses
every module with `@vesper/ast`, builds each module's table of names,
resolves `use` imports and `pub use` re-exports across packages to a fixed
point, gives the root module's re-exports their root names, renames every
item and reference to its internal name (`demo__geometry__shapes__area`),
shifts every span to its file's offset in the virtual concatenation, and
reports E0111 (unknown import), E0112 (private item) and E0113 (ambiguous
name).

| File | Contents |
|---|---|
| `src/state.ves` | `St`: one interner, flat rows, `FlatTable`s keyed by packed `(u32, u32)` pairs |
| `src/load.ves` | The input decoder and `collect` (a module's names, `pub` set, imports, enums) |
| `src/resolve.ves` | `name_of`, `mangle`, `shown`, `root_of`, `use_module`, `lookup`, `reexports`, `overrides`, `qualified` |
| `src/rename.ves` | In-place renaming of the `@vesper/ast` arenas |
| `src/constants.ves` | Folding of scalar constant initializers, for patterns and symbolic array types |
| `src/lib.ves` | `bind`, `assemble_module`, the assembly cursor and the entries |

The driver (`@vesper/driver-front`, `src/load.ves`) does the I/O and
manifest checks: it reads every `Loom.toml` of the dependency closure and
the sources, and encodes the package graph that this package reads
(`src/load.ves` documents the input). The graph can end with the type names
declared in the packages' `.vsys` libraries, including per-target files.
The assembler resolves those names through the owning package's root module
and keeps their global spellings. Graphs without that suffix have no
foreign type entries.

## Assembly API

- `assembly_begin(in Str) -> Assembly` builds the resolver tables from the
  encoded package graph.
- `assemble_next(inout Assembly, in Str) -> Option[AssembledModule]` takes
  the same encoded graph and yields the next owned, renamed AST and its file
  index. It yields `None` when the cursor reaches the end. Spans are relative
  to the virtual concatenation and symbols belong to each AST's interner.
- `assembly_metadata(sink Assembly) -> AssemblyMetadata` releases the
  resolver tables and returns the public names, qualified-name map, file
  display names and offsets, and diagnostics gathered by the cursor. Pull
  every module before taking the metadata for the whole package graph.

The `_bytes` variants take a byte slice instead of a `Str`.

## Text and timing entries

- `assemble_text(in Str) -> ChunkSeq[u64]`: the assembled program as one
  text packed by `pack_text` (`@vesper/check-data`): the diagnostics, the
  qualified-name map, the public items, then every module's renamed items,
  trait bounds and model uses in the canonical dump of
  `packages/vesper-ast/src/dump.ves`.
- `assemble_only(in Str) -> u64`: the same work without the text, for
  timing.
- `parse_modules(in Str) -> u64`: decode and parse every module once, the
  parse share of the timing.

## Design notes

- A module's `Ast` owns sequences and the assembly cursor returns it by
  value. Callers can process modules as they arrive or keep individual
  ones for later passes. Each module is parsed twice, once for the resolver
  tables and once to rename it.
- The lowering shares some nodes that a tree would duplicate: an array
  repetition's element (`[x; 2]`), an or-pattern arm's body, and one
  `TraitRef` between the bounds of every method of a generic `impl`. The
  renamer marks the expressions, patterns, parameters and trait references
  it has renamed; a revisit renames again from the node's file-local span,
  and the span moves once.
