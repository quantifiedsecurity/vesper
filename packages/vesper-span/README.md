# @vesper/span

Source coordinates and checked editor data: the line table, UTF-16 coordinate
conversions, edit checks and application, and diagnostic checks. There is no
filesystem access, compiler execution, rendering, serialization, provenance
inference, or performance claim.

The callers are the language server packages (`@vesper/lsp-documents`,
`@vesper/lsp-features`, `@vesper/lsp-format`, `@vesper/lsp-proof-run`). They keep
the source text and pass it, a line table and flat word encodings of the edits
and diagnostics to these functions.

| Function | Result |
| --- | --- |
| `line_table` | One pair of words per line: the byte offset of its first byte and of its content end. |
| `offset`, `position` | A zero-based UTF-16 line and character mapped to a byte offset, and back. |
| `range`, `span` | A byte span mapped to a range of positions, and back. Both endpoints and their order are validated. |
| `edits_check`, `edits_apply` | The checks of a batch of edits against one snapshot, and the resulting text. |
| `diagnostics_check` | The checks of a batch of diagnostics with their labels and fixes. |
| `validate` | The limits against the hard caps. |

Every conversion raises `Fail[Error]` and never clamps. Coordinates are
transport data; they become validated only when these functions consume them.

CRLF, lone CR, and lone LF each terminate one line. The CR/LF byte at the end of
line content maps to that content's final UTF-16 position. The byte boundary
between a CR and its following LF is rejected (`LineEndingInterior`), since it
has no distinct LSP position. A trailing terminator creates an empty final line.
EOF is addressable. A byte inside a UTF-8 code point or a UTF-16 position between
an astral character's surrogate pair is rejected. Unicode line separator and
paragraph separator remain ordinary characters.

An edit is a byte span, the bytes expected there and a replacement. An edit
batch is validated against one original snapshot before any copy. Expected bytes
must match each replaced span; an insertion has no old bytes to compare. Unordered
edits are sorted by byte offsets. Adjacent nonempty spans are allowed.
Overlapping spans, duplicate insertions, and insertions at either endpoint of
another edit are rejected, so results do not depend on caller ordering. Editing
half of a CRLF is rejected. Sequential LSP changes need a new line table for each
intermediate source.

A diagnostic batch requires a nonempty code and message and at least one primary
label for each diagnostic; fixes require nonempty IDs, titles and edit lists. All
spans refer to the same source, and each fix is an independent alternative.
Counts, metadata, text and work are aggregated across the batch. This does not
alter compiler diagnostics, establish causal or semantic evidence, or guarantee a
fix compiles or preserves SemVer.

Limits are logical payload and operation budgets, not process RSS, allocator
capacity, elapsed-time, or OOM guarantees. `validate` rejects values above the
hard caps before traversal. Zero is allowed, though an empty source still needs
one line. Metadata counts stored element sizes and string bytes (diagnostic fix
text is counted conservatively twice); allocator headers and fixed stack objects
are excluded. Work charges byte traversal and copy upper bounds and edit
comparison and sort allowances. Repeated calls each receive the same per-call
budget, not a shared lifetime quota.

| Limit | Default | Hard cap |
| --- | ---: | ---: |
| source bytes | 128 KiB | 1 MiB |
| lines | 32,769 | 262,145 |
| metadata bytes | 1 MiB | 16 MiB |
| work | 2 MiB | 64 MiB |
| edits per batch (aggregate across diagnostic fixes) | 256 | 4,096 |
| output bytes per alternative | 256 KiB | 2 MiB |
| diagnostics | 256 | 4,096 |
| labels | 1,024 | 16,384 |
| fixes | 256 | 4,096 |
| text bytes | 128 KiB | 2 MiB |

## Tests

`tests/goldens/span` replays recorded calls of every exported function, including
the Unicode edit example (`hello 🦀`, an offset inside the surrogate pair, a
replacement of the crab), and `mutants.json` lists the edits to this package that
the replay must catch. Run it with `aspect acceptance test-goldens`.
