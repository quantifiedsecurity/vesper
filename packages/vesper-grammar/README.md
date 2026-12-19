# @vesper/grammar

Bounded, dependency-free parsers and encoders for an explicit subset of
[manuscript §30](../../docs/manuscript/README.md): canonical unsigned LEB128,
dependent-length frames, validated primitive Arrow signed-i64 buffers, Cap'n
Proto framing and packing, executable deterministic byte grammars with
canonical logical-value codecs, explicit canonical Protobuf and DER profiles,
and Arrow IPC stream reading. The `vesper-grammar check` tool
([`@vesper/tool-grammar`](../vesper-tool-grammar)) validates bytes with these
parsers.

This is not a source macro compiler, a general LL, PEG or ASN.1 compiler, a
SIMD implementation, a constant-time parser for secrets, or a formal proof.

## Modules and entries

Each exported function is named after its module (`fr_` framing, `ar_` Arrow,
`cp_` Cap'n Proto, `pk_` packing, `gr_` grammar, `cd_` codec, `pb_` Protobuf,
`der_` DER, `ipc_` Arrow IPC) and raises one failure type, `GErr`, whose
`kind` is an index into the module's error kinds (listed at the top of each
module). Limits are passed as a word slice in a fixed field order, also
documented per module. Results that are trees are flat word streams, with
the encodings documented beside each export in `src/lib.ves`.

| Module | Contents |
| --- | --- |
| `src/framing.ves` | LEB128 values, LEB128-prefixed frames and `u24` frames |
| `src/arrow.ves` | Arrow field-node and buffer descriptors, `I64Column` validation, `get`, `checked_sum` |
| `src/capnp.ves` | Cap'n Proto segment framing, struct and list pointers, and packing |
| `src/grammar.ves` | Grammar validation and execution |
| `src/codec.ves` | The canonical logical-value codec over a validated grammar |
| `src/protobuf.ves`, `src/der.ves`, `src/ipc.ves` | The protocol profiles below |
| `src/utf8.ves` | UTF-8 validation |
| `src/common.ves` | The failure record and checked helpers |

Each module documents its byte, depth, work, count, metadata and output
budgets. Borrowing a payload does not make metadata allocation-free.

## Protocol profiles

- `protobuf` implements `vesper.protobuf.explicit-presence/1`: borrowed strings
  and bytes, acyclic typed schemas, explicit singular presence and defaults,
  ordered fields and one nonempty packed segment per repeated numeric field,
  including signed and unsigned fixed-width scalars. Unknown fields and
  alternate representations are rejected. Signed `int32` and `int64` use
  two's-complement varints, including ten-byte negative values. Standard
  Protobuf has no universal canonical encoding; maps, oneofs, extensions and
  float types are unsupported.
- `der` validates minimal supported universal primitive encodings,
  UTF8String, IA5String, PrintableString, and sequences. Tag 17 requires an
  explicit SET OF schema; ASN.1 SET is unsupported. Typed encoding sorts
  complete child TLVs, and every encoder error preserves the output. This is
  not X.509, PKCS#8 or semantic validation of secret material.
- `ipc` reads Arrow IPC Schema and RecordBatch FlatBuffer metadata and
  borrowed signed-i64 column bodies. The independent PyArrow fixtures in
  [`tests/fixtures/arrow-ipc`](../../tests/fixtures/arrow-ipc/README.md) cover
  V4 and V5, nullable values and framing. The default relative alignment is
  eight bytes; 64-byte suitability is a separate option. Dictionaries,
  compression, nested fields and custom metadata are unsupported. IPC
  structural validity is not canonical serialization or a byte-uniqueness
  claim.

## Canonical framing

LEB128 decoding reads a prefix of at most ten bytes. It rejects overlong
encodings and every representation larger than `u64`, including tenth-byte
continuations. Exact parsing also rejects any trailing byte. A frame is a
canonical unsigned-LEB128 byte length followed by that many opaque payload
bytes; exact frame parsing requires end of input after the payload. Frame
contents have no implicit nesting: nested dependent formats are expressed
with the grammar's `Frame` rule below. The `u24` frames use a three-byte
big-endian length with the same conventions; they provide framing only, not
TLS parsing.

The accepted LEB128 encoding is unique per `u64`, and the frame encoding is
unique per payload. Prefix parsing alone makes no whole-input uniqueness
claim, and neither implies cryptographic authenticity. Encoders check sizes,
payload, output and work limits and capacity before the first write; every
failure preserves the caller's output bytes, and a successful write preserves
the output suffix. Framing allocates no storage. Each operation has its own
resource budget; repeated independent calls do not form a metered stream.

## Primitive Arrow validation

`ar_from_wire` decodes exact 16-byte little-endian signed-i64 field-node and
buffer descriptor pairs. They are raw descriptors, not validated views.
`ar_validate` checks the borrowed body bytes before creating a column:

- Nonnegative row and null counts, offsets and lengths that fit the host's
  sizes; checked `rows * 8` and half-open ranges. Unknown null counts (`-1`)
  are unsupported.
- An exact values-buffer length of `rows * 8`, complete body bounds, and no
  overlap between nonempty validity and value buffers. Empty ranges do not
  alias.
- A missing bitmap is allowed only with a zero null count. A present bitmap
  needs at least `ceil(rows/8)` bytes, and its LSB-first row bits must agree
  with the declared null count. Padding bytes and bits past the row count are
  ignored.
- An explicit alignment profile: `ByteCopy` imposes none, `Relative8` and
  `Relative64` check both buffer offsets, and `HostAddress64` also checks the
  host addresses of nonempty buffers. Relative alignment never establishes
  host alignment, and host alignment never proves a DMA capability.
- Body, row and work limits before the bitmap is read. No allocation, typed
  pointer cast, input mutation, offset array, nested child, dictionary or
  compression support.

`ar_get` exposes only validated values and nulls. `ar_checked_sum` reads the
bitmap and adds with checked `i64` arithmetic; any intermediate overflow is an
error even if later values would cancel it. Empty and all-null columns yield
no sum. Null payload bytes need not be zero. This is a body-buffer validator,
not a FlatBuffers or IPC envelope validator.

## Executable grammar subset

`gr_validate` checks a rule table and a root and derives FIRST and nullable
information from the rules' structure. The supported rules are:

| Rule | Executed behavior |
| --- | --- |
| `Empty`, `Literal`, `Byte` | Exact byte matching, including empty literals |
| `Uleb128` | Canonical unsigned `u64` with captured numeric value |
| `Blob` | Canonical length plus opaque captured payload |
| `Frame(child)` | Canonical length plus exact child parse confined to the payload |
| `Sequence` | Ordered references to child rules |
| `Choice` | Selects a nonnullable child by disjoint derived byte FIRST sets |
| `Repeat { rule, count }` | Exactly a fixed number of child rules |
| `Counted(child)` | Canonical ULEB128 count followed by that many child values |

Every rule reference and branch identity is validated, including unreachable
rules. Branch ids are unique within their choice; a capture identifies both
the choice rule index and the branch id. Cycles are unsupported. Shared
acyclic rules are supported, and their height is checked even when metadata
is memoized.

Choice alternatives must be nonnullable and have disjoint FIRST sets.
Nullable rules and sequences are supported outside alternatives, and a
sequence's FIRST set skips nullable prefixes. There is no FOLLOW-set
analysis, backtracking, recursive production, left recursion, general PEG
semantics or user-asserted FIRST metadata. ULEB128, blob and frame FIRST sets
conservatively include all 256 byte values.

`gr_parse_prefix` executes the rules and returns the capture events (rule,
chosen branch, input span, ULEB number and frame or blob payload span) and the
end position. Every nested `Frame` checks its own end. A failed parse
publishes no partial events and never modifies the rules or input.

Validation allocates one bounded metadata vector, and execution one bounded
event vector. Edges, definitions, literal bytes, branch-id comparisons, rule
visits, byte work, input and frame bytes, event count and vector payload bytes
each have a limit. Repeated references to a shared rule each consume work and
event budget, so sharing cannot bypass them. The budgets count requested
payload, not allocator overhead or process RSS. Rule height has a hard ceiling
of 64, and the lower of that ceiling and the caller's limit applies. No result
depends on CPU time.

## Canonical logical-value codec

`cd_decode_exact`, `cd_encoded_len` and `cd_encode_into` work on a validated
grammar. A value is a semantic number, borrowed blob bytes, an ordered
sequence, a choice branch id, a frame or a repetition; empty, byte and literal
rules have the unit value. Values cross as a preorder word stream (see
`src/codec.ves`). Equality compares semantic byte contents, not input
offsets.

Fixed repetitions emit no count. Counted repetitions emit exactly one
canonical ULEB128 count derived from the number of children. A zero-count
fixed repetition is nullable with an empty FIRST set; a counted repetition
always consumes a prefix. `max_repetitions` defaults to 1,024 with a hard
maximum of 4,096, and zero permits only zero repetitions.

Exact decoding checks the outer end and each frame's end. Encoding derives
canonical lengths from the values, checks every shape, branch and arity, and
writes through a bounded plan and scratch buffer. Every error preserves the
caller's output; success preserves its unwritten suffix. `cd_encoded_len`
measures without writing.

Codec limits cap semantic values at 4,096, metadata at 512 KiB, output at
1 MiB, depth at 32 and work at 8 Mi by default; the hard limits are 16,384,
4 MiB, 4 MiB, 64 and 64 Mi. The grammar's own limits also apply. A successful
operation does not guarantee that the reverse operation fits the same
budgets. Canonical round trips and byte uniqueness hold for successful
operations with sufficient budgets on one validated grammar. This is not a
general `@wire_grammar` compiler, a constant-time codec, a linearity proof or
an authenticity check.

## Tests

[`tests/goldens/grammar`](../../tests/goldens/grammar) replays recorded calls
into this package with their expected results
(`aspect acceptance test-goldens`).
