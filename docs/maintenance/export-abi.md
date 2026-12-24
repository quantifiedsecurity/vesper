# The export ABI

`vesper build --lib` compiles a Loom package, or one `.ves` file, to a static
library with a C ABI. Vesper and Rust programs call it. The language rule is
manuscript §16.6; this page describes the boundary and the tools around it.

```
vesper build --lib --lib-name <name> <package dir or file.ves> [--target <triple>] \
    -o lib<name>.a [--interface <name>.json] [--rust-binding <name>.rs] [--rust-types <path>]
```

A Vesper program declares the symbols in a `.vsys` file and links the library
with `vesper build <package> --link-search <dir>`.

## The pieces

| Piece | Where | What it does |
|---|---|---|
| `vesper build --lib` | `@vesper/codegen-export` (`packages/vesper-codegen-export`) | Every `pub fn` becomes the C symbol `vesper_<library>_<fn>`. |
| Interface file | `--interface out.json` | Describes every symbol and type at the boundary (schema `vesper.native.export-abi/<n>`). |
| Rust binding | `--rust-binding out.rs` | `extern "C"` declarations plus a safe wrapper per function. |
| `vesper-port-abi` | `crates/vesper-port-abi` | The `Abi` trait the bindings use, `ArithOverflow` and `RuntimeError`. It has no dependencies. |
| `vesper_package`, `vesper_port_object` | `tools/bazel/vesper_port.bzl` | The same compile step in Bazel, with `//:vesper_shipped_compiler`. |

## The ABI

Values cross the boundary as eight-byte words:

- A scalar is one word.
- A tuple or struct is its fields in order.
- An enum is a tag word (the variant index) followed by the variant's fields.
- A `ChunkSeq[T]` and a `Box[T]` are one word, a pointer. The sequence header
  it points to is `{len, cap, data}`; `data` holds `len` elements packed at
  their stride (1 byte for `u8`, `i8` and `bool`, 2 for `u16` and
  `i16`, 4 for `u32`, `i32` and `f32`, otherwise the element's words).
- A `Slice[T]` is the three-word view `{header, start, len}`.
- A `String` is the three-word value `{len, cap, data}` of UTF-8 bytes,
  which is also a valid `ChunkSeq[u8]` header. A `Str` view is
  `{len, 0, data + start}`: capacity 0 marks bytes the value borrows.

Calls use the platform C calling convention:

- Scalars are passed as `i64`, and `f64` is passed as `f64`.
- Aggregates are passed as a pointer to their words. The callee may overwrite
  those words, so the caller passes a scratch copy.
- An `inout` parameter is passed as a pointer to its words, which the callee
  updates in place.
- An aggregate result is written through a pointer that comes before every
  other parameter.
- A function with `Fail[E1], .., Fail[En]` in its row takes one more pointer
  after its parameters: the failure record. Word 0 is the status word. The
  caller sets it to 0. On return, 0 means success, and `k` means the function
  raised the `k`-th `Fail` of the row. The error value is in the words that
  follow.

The binding maps the status word to `Result<T, E>`. With several `Fail` types,
it maps to `Result<T, <Fn>Error>`, an enum with one variant per error type,
named after the type.

A library that uses only scalars, copy data and `Fail` keeps schema
`vesper.native.export-abi/1`, byte for byte. Using any form below switches
it to `vesper.native.export-abi/2`, which adds:

- **Runtime entry points.** `vesper_<lib>_seq_new(capacity, stride)`,
  `vesper_<lib>_seq_free(seq)` and `vesper_<lib>_live_allocations()`. The
  binding exposes them as `RUNTIME` and `live_allocations()`; the last one is
  for leak tests.
- **Sequences and slices.** A returned `ChunkSeq[T]` becomes `Vec<T>`.
  `in Slice[T]` becomes `&[T]`, `inout Slice[T]` becomes `&mut [T]`,
  `in ChunkSeq[T]` becomes `&[T]`, and `inout ChunkSeq[T]` becomes
  `&mut Vec<T>`. Slices of the scalars whose Rust layout is the packed one
  (`u8`, `u32`, `u64`, `i64`, `usize`, `isize`, `f64`) are lent without a
  copy; other elements are copied into a packed buffer (and back, for
  `inout`).
- **Strings.** `in Str` and `in String` become `&str`, lent in place
  without a copy. `inout String` becomes `&mut String`: Vesper copies the
  bytes before its first write, and the result is copied back. A returned
  `String` becomes `String` (copied, and the Vesper buffer freed). A
  `String` field of a handle is freed by its drop function and reads as
  `&str` through the view.
- **Handles.** A non-`copy` struct or enum becomes an owned Rust type that
  holds its words. Dropping it calls `vesper_<lib>_<Type>_drop`, which frees
  every sequence and box the value owns. Functions named
  `<type>_<method>` whose first parameter is the handle become methods:
  `in` is `&self`, `inout` is `&mut self`, and `sink` consumes `self`. A
  function returning the type becomes an associated constructor. A `linear`
  type gets `#[must_use]` and no `Drop`: only a consuming call releases it.
  `as_ref()` gives a borrowed view (`<Type>Ref`) that reads fields in place;
  a sequence field reads as `vesper_port_abi::SeqRef`, and a `String`
  field as `&str`.
- **Boxes and recursive enums.** A `Box[T]` field is read through the view,
  so `enum Tree { Leaf(u64), Node(Box[Tree], Box[Tree]) }` becomes `Tree`,
  and `tree.as_ref().view()` gives `TreeView::Node(TreeRef, TreeRef)`.
- **Generic instances.** `// @export instance [name =] f[T, ..]` in the
  source, or `--instance` on the command line, exports one instance as
  `vesper_<lib>_<name>`. The default name is `f__t1__t2`, so the symbol stays
  stable as long as the spelling does.
- **`.vsys` imports.** `// @export vsys direct` followed by `// | ` lines
  holding a `sys library` declaration imports C functions
  (`eff [Ffi[Lib]]`). With `rust=<path>` on the directive, the Rust crate
  that links the library provides them at `<path>`. Write
  `target = "@TARGET@", abi = "@ABI@"`; the compiler fills them in for the
  object's target. The binding references the shim symbols, so the linker
  keeps them. Rust state a library must keep between calls (an expanded key
  schedule, a TLS session, a buffer pool) is an opaque handle:
  declare `linear extern type Sealer;` in the library, return it from a
  constructor as `ForeignVal[Option[Sealer]]` (the shim returns
  `Box::into_raw`, or null), take it `in s: Sealer` / `inout s: Sealer`, and
  free it in one `sink s: Sealer` import (`Box::from_raw`). The checker then
  makes every Vesper path finalize the handle exactly once. A
  `nocapture inout p: CSlice[u8]` parameter takes the library's
  `inout p: Slice[u8]` in place, as `(*mut u8, usize)`, so the shim works on
  the packet buffer itself. Handles stay inside the Vesper library: an
  exported function cannot take or return one. The worked example is
  `tests/fixtures/ffi_handles/aead.ves`.

### Export ABI v3: state lent in place

The v2 binding converts every `copy` aggregate to words and back around each
call. For a library whose state is a large `copy` struct taken `inout`, that
conversion is most of the call. Writing
`// @export abi 3` in the source makes the library
`vesper.native.export-abi/3`. The object is the same as in v2; the
binding changes:

- **Mirrors.** Every `copy` struct gets `repr::<Type>`, a `#[repr(C)]`
  struct in the Vesper word layout. A full-word scalar field (`i64`, `u64`,
  `isize`, `usize`, `f64`) is the plain Rust type. A narrower scalar, a
  `bool`, `Unit` or a field-less enum is a `vesper_port_abi::Word<T>`: the
  canonical word, read with `.get()` and written with `.set(v)`. A nested
  `copy` struct is its own mirror. Any other copy value (an `Option`, a
  `Result`, a tuple, an enum with payloads) is a
  `vesper_port_abi::Words<T, N>`, converted on `.get()`/`.set()`. The
  binding asserts the mirror's size, alignment and every field offset at
  compile time, implements `vesper_port_abi::Mirror` for it, and adds
  `from_value(&T)` and `to_value()` to convert from and to the Rust value
  type.
- **In place.** An `in` or `inout` parameter of a mirrored struct is
  `&repr::T` or `&mut repr::T`, passed as a pointer to the caller's storage
  with no conversion and no scratch copy. `in Slice[T]` and
  `inout Slice[T]` of a mirrored struct are `&[repr::T]` and
  `&mut [repr::T]`, lent without a heap copy. A mirrored struct result is
  returned as `repr::T`. A `sink` parameter takes `repr::T` by value, and
  the binding passes a copy, since Vesper may reuse a consumed value's
  storage. Vesper never writes an `in` aggregate (`E0307`).
- **Converted.** Enums and tuples have no fixed Rust layout (tag and payload
  validity, Rust's tuple layout), so they keep the v2 conversion. The
  interface says so for each type (`"mirror": {"kind": "converted",
  "reason": ..}`), and marks every in-place parameter `"in_place": true`.
- **Aliasing.** An `inout` mirror and a borrowed slice of the same storage
  cannot reach one call: the wrapper takes `&mut T` and `&[T]`, and the
  borrow checker refuses the alias.
- **`Option` and `Result` (`// @export abi 3 options`).** With the
  `options` word on the directive, an `Option[T]` or `Result[T, E]` of copy
  payloads crosses as `vesper_port_abi::OptionMirror<C>` or
  `ResultMirror<C, D>`: the tag word (`None`/`Ok` is 0, `Some`/`Err` is 1)
  and the payload cell, which is the payload's mirror, a full word, a
  `Word` or a `Words` (the same cells as struct fields). `in` and `inout`
  parameters are `&OptionMirror<..>`/`&mut OptionMirror<..>`, lent in place,
  and results are returned as the mirror, with no conversion. Build them
  with `OptionMirror::some(v)`, `::none()` or `From<Option<_>>`, and read
  them with `.as_ref()` or `.get()`. The option changes only the binding
  (the object is the same), and it is opt-in so that committed v3 bindings
  stay byte for byte. Struct fields of `Option`/`Result` type stay `Words`.
- **Sequences held by a handle.** A `SeqRef<u8>` (or of another packed
  scalar: `u32`, `u64`, `i64`, `usize`, `isize`, `f64`) is viewed in place
  with `.as_slice()`, and `.to_vec()` copies it with one `memcpy` instead
  of one read per element.

`tests/fixtures/export_abi/libraries/gauge.ves` is a library that uses v3.

### Export ABI v4: trees

`// @export abi 4` (optionally `abi 4 options`) keeps every v3 form and
object and adds what compiler-shaped libraries need: trees in both directions,
and Rust data lent to Vesper. It is opt-in, so committed v3 bindings stay
byte for byte. The manuscript rule is §16.6.

- **Owned trees.** Each handle type whose fields are copy values, `String`,
  `Box[T]`, `Option[T]`, `ChunkSeq` of copy values or of handle types, or
  other such handle types gets `<Type>Tree`, a plain Rust mirror
  (`Box<_>`, `String`, `Vec<_>`, `Option<_>`, same variant and field names;
  a positional struct field `0` is `field0`). `<Type>::encode(&tree)` builds
  the Vesper value once in the library's allocations, and the handle frees
  it on drop; `<Type>::decode()` (and `<Type>Ref::decode()`) copies one back.
  Declare the tree as Vesper enums, encode it once, and walk it in Vesper
  with borrowed matching (manuscript §4.3), `fn f(in t: Term)` with
  `match t { Term::App(f, a) => match f { Box(g) => f(in g) .. } }`, which
  reads the tree in place any number of times.
- **Lent views of whole trees.** The v2 `<Type>Ref` views read a value in
  place; in v4 a `ChunkSeq` of handle elements is an `<Elem>Seq<'a>` view
  (`len`, `get`, `iter`) of `<Elem>Ref<'a>` views instead of an opaque
  length, so Rust can walk a tree Vesper built without decoding it.
- **Lent Rust handles.** A `.vsys` extern type declared in the library's
  `// @export vsys direct rust=<path>` block (`affine extern type World;`
  with accessor imports such as `fn world_type_count(in w: World) ->
  ForeignVal[u64];`) may be an `in` parameter of an exported function. The
  binding's `World<'a>` is made with `unsafe { World::lend(&value) }`; the
  handle word is the value's address, and the caller vouches that it has the
  type the accessors read (nothing checks it). The linking crate implements the
  accessors at `<path>` over the same Rust type
  (`extern "C" fn world_type_count(w: *const Types) -> u64`). Vesper only
  passes the word on to the imports.

Directives are line comments that start with `// @export`: `abi 3` or
`abi 4` (optionally followed by `options`), `instance` and `vsys`. Anything else after
`@export` is an error, so a typo cannot be ignored silently. Write them in
the package's root module (`src/lib.ves`). `abi` in another file of the
package still applies, with a warning; `instance` and `vsys` anywhere but the
root module are an error.

What is exportable:

- Scalars: every integer kind (`u8 u16 u32 u64 usize i8 i16 i32 i64 isize`), `f64`, `bool` and `Unit`.
- Tuples, and non-generic `copy` structs and enums built from exportable types.
- `Option[T]`, `Result[T, E]`, `ArithOverflow` and `RuntimeError`.
- Effect rows that hold only unlabeled `Fail[E]` and imported `Ffi[Lib]`.
- `inout` scalars and aggregates.
- `ChunkSeq[T]` results and `in`/`inout`/by-value parameters, and
  `Slice[T]` parameters, of `copy` elements. A by-value sequence belongs to
  the callee, which frees it (the binding takes a `Vec<T>`).
- `String` results, `in Str`, `in String`, `inout String` and by-value
  `String` parameters (the binding takes a `String` and copies it into a
  buffer of the library, which the callee owns and may keep in a returned
  handle), and `String` fields of handles.
- Handle types (non-`copy` structs and enums, affine or linear), with
  sequence, box, `Option` and nested handle fields.
- With `abi 4`: `in` parameters of the library's `.vsys` extern types,
  lent by Rust.
- Instances of generic functions.

Everything else is refused, with a message that names the function:

- generic functions without an instance
- a handle that owns a sequence or string, taken by value (`sink`): native
  code does not free the sequences inside a dropped handle, so take it
  `in` or `inout`
- strings as sequence or slice elements, and `String` errors
- a `Box[T]` as a parameter or result of its own (wrap it in a handle type)
- any other effect, including capability effects and unlabeled rows
- closures and region handles
- generic user types
- `.vsys` imports for targets the `.vsys` contract has no ABI for (for example
  `x86_64-apple-darwin`)

## Checks

The libraries under `tests/fixtures/export_abi/libraries` use every form above.
Each has a Vesper caller under `tests/fixtures/export_abi/consumers`, except
`wide.ves`: its 128-bit fields and options are checked only through its Rust
binding, which `aspect ci test-port-abi` compiles.

| Check | What it covers |
|---|---|
| `tests/cli/export-abi` (`aspect acceptance test-goldens -- tests/cli/export-abi`) | Every consumer passes; a changed library fails its consumer; the pilot library builds for each hosted target, byte for byte, with the recorded interface; unexportable libraries are refused. It runs on Linux. |
| `aspect ci test-port-abi` | The `vesper-port-abi` tests (`scripts/port-abi-plan.json`), and every library's Rust binding compiles against the crate. |
| `aspect ci check-port-object-closure` | `vesper-codegen-verified`, which checks the compiler, links no Vesper-built object. |

macOS runs `aspect ci test-port-abi` and Windows runs
`scripts/windows/test-port-abi.ps1`, which runs the plan only.
