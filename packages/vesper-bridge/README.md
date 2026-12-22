# @vesper/bridge

The runtime of Vesper Bridge, the foreign function interface (manuscript section 16), in Vesper.

- `types`: the scalar, convention, target and access enums the descriptor is made of.
- `layout`: wire record declarations, compiled into checked layouts with no implicit padding.
- `view`: checked reads and writes of a wire layout over a byte buffer. An owning holder views the
  buffer on each use; `view_bytes` hands back the buffer's own slice.
- `descriptor`: one `.vsys` library. `@vesper/vsys` parses it, and the descriptor keeps its
  canonical bytes and their BLAKE3 identity. `verify_artifact` checks a library file against the
  declared digest.
- `abi`: the carrier types and the ABI signature of each foreign function.
- `value`: validation of the words a foreign function returns, including refined scalar results.
- `assume`: what one call assumes about the library, each assumption held, violated or unchecked,
  with a guard count.
- `call`: a prepared call, which validates the arguments and lays out the ABI words.
- `clayout`: the C program that probes a struct's layout, and the comparison of its output with the
  wire layout.

Every limit and refusal is a value: nothing here traps on input. [SYS-SPECS.md](SYS-SPECS.md)
covers the descriptor contract, the boundary checks and the descriptor identity.

## Wire layouts

A layout rejects unsupported fields, invalid integer widths, duplicate names, missing or
recursive structs, implicit internal or tail padding, size overflow and excessive depth or
expansion. Supported fields are signed and unsigned 8-, 16-, 32- and 64-bit integers, fixed byte
arrays, explicit padding and nested wire structs. Bools, sparse enums and pointers are refused.

- A native-endian integer is naturally aligned, so a `u32` needs four-byte alignment, and any gap
  is an explicit `ZeroPad[N]`.
- An explicit little- or big-endian integer is byte-aligned: its operations assemble the bytes,
  so a packed header such as Kafka's 61-byte record batch header reads at any address.
- A nested struct keeps its own alignment. Arrays and padding have alignment one.

`initialize_wire` zeroes the header, including every `ZeroPad`, and leaves the payload alone.
Views of foreign bytes keep their padding and `semantic_eq` ignores it; `view_validate_padding`
is the separate canonical-encoding check. Integer writes reject truncation and signedness changes
before they modify memory. This is not a general C ABI layout engine.

`tests/executable/bridge` builds the package into an executable that replays the descriptors,
boundary reports, layouts and identifier checks recorded in `data/*.golden`, and runs the view,
artifact and refinement cases. It does not compile C, so a layout probe's output and a library's
ABI are compared with recorded answers, not with a C compiler.
