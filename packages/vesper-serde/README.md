# @vesper/serde

Bounded JSON, NDJSON and binary codecs from [manuscript §29](../../docs/manuscript/README.md).
For building and comparing JSON values from Vesper code, see
[building and comparing JSON values with `@vesper/serde::json`](../../docs/rfcs/json-construction.md).

The package does not provide source macros, Region typing of parsed data, the
`eff [Isa[P]]` source effect, linear-resource deserialization, arbitrary
object-graph archives or throughput guarantees.

| File | Contents |
| --- | --- |
| `src/index.ves` | The scalar recursive-descent JSON parser and the token tape: UTF-8 validation, work and entry accounting |
| `src/stage1.ves`, `src/stage2.ves` | The two-stage parser: the structural index and the validation walk over it |
| `src/json.ves` | An owned, validated document, and value construction and comparison |
| `src/records.ves` | Integer reads of validated nodes, telemetry tiles and event columns |
| `src/encode.ves` | The transactional JSON encoder |
| `src/lemire.ves`, `src/pow5.ves` | Decimal to binary64: Eisel–Lemire over a 128-bit power-of-five table |
| `src/grisu.ves`, `src/dragon.ves`, `src/json_float.ves` | Binary64 to shortest round-trip decimal text |
| `src/helpers.ves` | `SwarFieldMatcher`, the scalar escape-mask reference and `JsonSizeBound` arithmetic |
| `src/binary.ves` | StreamVByte and the VSPA tree archive |
| `src/ascii.ves` | ASCII bytes and UTF-8 patterns shared by the scanner, number parsers and encoders |
| `src/lib.ves` | The exported entries (`doc_*`, `value_*`, `number_*`, `svb_*`, `vspa_*`, `batch_*`, ...) |

## JSON parsing

Parsing validates all syntax, Unicode, UTF-8, numbers and nested unknown
fields before publishing any node. Numbers follow JSON grammar and can be
arbitrarily large within the input and work bounds; integer reads check
representability separately. Duplicate object keys are rejected by decoded
Unicode scalar equality in every object, so `"id"` and `"\u0069d"` conflict.
Unicode normalization and case folding are not applied. Members of separate
objects may reuse keys.

The token tape stores subtree ends, so a cursor skips a validated subtree in
constant time. Array cursors stop at their own array end. Object fields
support schema-directed lookup and decoded key comparisons. Unescaped strings,
including non-ASCII UTF-8, borrow the input. Escaped strings decode into
caller scratch after a capacity check; a failed scratch read preserves every
scratch byte and the cursor position.

Parsing requests one token-vector allocation, bounded by input length, token
count and `max_index_bytes`. What `max_index_bytes` leaves after the tape pays
for the stage 1 index at 4 bytes per structural or escape position; every
engine, including recursive descent, reports `AllocationLimit` at the first
position that does not fit. Limits count logical vector payload, not allocator
bookkeeping or process RSS. Container recursion has a hard ceiling of 128 in
addition to the caller limit. All input bytes count toward work before UTF-8
validation; consumed bytes and decoded duplicate-key comparisons add work. A
comparison step costs 24 units, to cover the bounded escape decoding of two
Unicode scalars. Wide objects use quadratic duplicate checks, stopped by the
work allowance. Work units are a deterministic budget, not CPU instructions or
elapsed time.

### Two-stage parsing (§29.3, §29.5)

Stage 1 reads 64-byte blocks (the final partial block padded with spaces) and
classifies each into five byte-class masks (backslash, quote, operator,
whitespace, control). From them it derives the escaped bytes, the unescaped
quotes, the string interiors, the structural positions, the escape starts and
the control bytes inside strings, and records the `u32` positions stage 2
walks. Structural and escape positions share one buffer (structurals from the
front, escapes from the back) of at most `min(input, entries allowed by
max_index_bytes)` entries; a document with more fails where the scalar parser
would. The stage 1 path is portable and scalar.

Stage 2 validates the document over the structural index with a bounded
explicit stack and builds the same token tape as the recursive-descent parser.
On every input the scalar parser accepts, it produces an identical tape and
work count; it rejects the same inputs with the same error kind and offset,
even when several limits are exceeded at once. Nothing is decoded during
stage 2: numbers are converted and escaped strings unescaped only when they
are read.

The Lean models in [`lean/SimdJsonEscape.lean`](../../lean/SimdJsonEscape.lean)
and [`lean/SimdJsonQuotes.lean`](../../lean/SimdJsonQuotes.lean) prove, with
`bv_decide`, that the branchless escape kernel satisfies the scalar
reference's recurrence for all 64-bit masks, that the carry-less multiply by
all ones equals the prefix-XOR cascade and the quote parity recurrence, and
that the whitespace, operator and control classifications are exact for all
256 bytes. These are proofs about the Lean models.

## JSON encoding

The encoder supports null, bool, exact `u64`/`i64`, finite `f64`, UTF-8
strings, arrays, objects and validated raw nodes. A preflight checks duplicate
keys, all limits, checked sizes and output capacity before any write; errors
preserve every output byte. Raw embeddings count their nested depth, tokens
and decoded string bytes against the destination limits. Encoding allocates no
dynamic storage, and bytes beyond the encoded length are untouched.

`SwarFieldMatcher` compiles at most seven printable ASCII bytes, rejecting
quote, backslash, control and non-ASCII keys. Its window match checks lexical
bytes including the closing quote without over-reading short windows; it does
not validate JSON. Its key match works on validated keys and includes the
decoded fallback for escaped-equivalent spellings. `JsonSizeBound` offers
checked integer, boolean, finite binary64 and conservative string ceilings.
`Dynamic { static_ceiling }` bounds only the statically bounded contribution;
it is neither an upper nor a lower bound on the total encoded size.

## Finite binary64 JSON

Number nodes convert to the correctly rounded binary64 through Clinger's exact
fast path, then Eisel–Lemire over the 128-bit power-of-five table in
`src/pow5.ves`, then a slow exact path when Eisel–Lemire cannot decide. IEEE rounding, subnormals and
underflow to correctly signed zero are supported. Overflow to infinity is a
`Number` error at the token start. A failed cursor conversion preserves its
position for retry or raw forwarding.

The float limits default to 4,096 number bytes and 32 Mi logical work units,
with hard caps of 65,536 bytes and 128 Mi units. Conversion prepays checked
`bytes² + 512` work. A valid, very large JSON number may stay raw-forwardable
even when conversion to `f64` refuses it.

Encoding rejects every NaN and both infinities during the preflight, before
any output byte changes. Finite numbers format into a 512-byte buffer with the
shortest round-trip digits; `JsonSizeBound::F64` is `Bounded(512)`. Encoding
then decoding preserves the exact binary64 bits, including negative zero.
Decimal inputs may round; this is not arbitrary-precision decimal equality or
a unique canonical decimal encoding.

## NDJSON

A batch validates every record before returning it or any record view.
Records may be any JSON value. LF separates records; one CR immediately before
an LF is stripped with it. Other CR bytes are JSON whitespace or invalid string
controls. Empty input is valid, and a final LF or CRLF is optional. Leading,
interior or extra trailing empty or whitespace lines fail. Multiline records
are rejected. Errors give global record, line and byte coordinates.

Batch limits bound total input, record count, retained tokens, index capacity,
record metadata and logical work, as well as each record's own JSON limits.
The defaults are 1 MiB of input, 1,024 records, 65,536 tokens, 4 MiB of
retained index, 256 KiB of record metadata and 32 Mi work units. Each record's
parse receives the smaller of its own cap and the remaining batch allowance; a
new line does not replenish the budgets.

Event columns use a fixed schema with the required keys `id`, `topic` and
`raw_meta`; unknown fields are allowed. IDs use exact `u64` conversion, so
decimal or exponent spellings and overflow fail. Missing-field checks come
before value conversion, in the order id, topic, raw metadata. A projection
validates the count, every capacity and every row, and prepays its work,
before the first write; an error preserves every output slice and the cursor.

Telemetry tiles decode the §29.5 `TelemetryPoint` schema from NDJSON into
16-wide AoSoA tiles (64-byte-aligned hot columns, separate cold trace ids),
transactionally; schema keys are matched as two 64-bit words.

## Binary codecs (§29.4)

### StreamVByte

The raw, non-delta **1/2/3/4-byte** StreamVByte `u32` layout. The caller
supplies the count out of band. All `ceil(count/4)` control bytes come first,
followed by the concatenated little-endian data. Each control byte holds four
two-bit `(width - 1)` tags, least significant lane first. This is not LEB128,
delta coding, or the 0/1/2/4 StreamVByte variant. For example
`[1,256,65536,16777216]` encodes as:

```text
e4 01 00 01 00 00 01 00 00 00 01
```

The encoder writes minimal widths and zeroes unused tail control bits. The
decoder ignores unused tail tags and accepts non-minimal widths, but requires
the exact input frame length and never reads padding. Every failure preserves
all output; a successful write changes only the returned prefix. Limits bound
values, encoded bytes and logical work.

### VSPA tree archive

The VSPA host format, version 1, tree schema 1. Each node has one `u32`, a
UTF-8 label and ordered children. It is not an external archive format, an
arbitrary object graph, an mmap API or a source ABI. Empty archives, cycles,
shared children and orphans are rejected. Nodes have a canonical topological
order: the root has index zero and every child has a larger index than its
parent. Every non-root node has exactly one parent.

The little-endian 32-byte header is:

| Offset | Field |
| --- | --- |
| 0 | Magic `VSPA` (four bytes) |
| 4 | u16 version = 1 |
| 6 | u16 schema = 1 |
| 8 | u32 exact archive byte length |
| 12 | u32 node count, at least one |
| 16 | signed RelPtr32 root, target byte 32 |
| 20 | RelSlice32 nodes: i32 displacement, u32 count |
| 28 | u32 reserved zero |

Exactly `count` 32-byte records start at byte 32:

| Record offset | Field |
| --- | --- |
| 0 | u32 value |
| 4 | RelSlice32 UTF-8 label bytes |
| 12 | RelSlice32 child RelPtr32 entries |
| 20, 24, 28 | reserved u32 zeros |

After the node table, each node's payload appears in node-index order: label
bytes, zero padding to four bytes, then its child RelPtr32 entries. Empty
slices have zero displacement and count and no payload. Every nonempty slice
must point to exactly the next canonical payload position; overlaps, aliases,
nonzero padding, unreachable trailing bytes and pointers into metadata fail.
Signed offsets originate at their own displacement field, so a child entry
usually has a negative offset. The archive fits within `i32::MAX` bytes, and
every range calculation is checked.

`RelPtr32` and `RelSlice32` are unvalidated wire descriptors; resolving them
checks field and target ranges, signed arithmetic and alignment relative to
the archive. Validation checks the exact version and schema, every node,
payload and reference range, label UTF-8, reserved and padding bytes, and the
rooted-tree and depth invariant before publishing a view, iteratively for deep
trees. Encoding performs the full schema, size, budget and capacity preflight
before writing, and a failure preserves the whole output. Limits cover archive
bytes, nodes, children per node, total edges, depth (root = 1), per-label and
total UTF-8 bytes, temporary metadata and work.

## Tests

[`tests/goldens/serde`](../../tests/goldens/serde) replays recorded calls into
this package with their expected results (`aspect acceptance test-goldens`).
`src/stage1_tests.ves` checks stage 1 against the `data/stage1_*.golden` files,
including the JSONTestSuite files in `data/JSONTestSuite`.
