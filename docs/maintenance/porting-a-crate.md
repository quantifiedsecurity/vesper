# Porting a Rust crate to Vesper

A crate with a Vesper port keeps its Rust public API and implements it in
Vesper. The Vesper source is compiled to a C-ABI object, a generated Rust
binding calls it, and the crate's public functions forward to the binding, so
existing callers and tests do not change. Each crate's status is in the
[census](rust-census.md); the bar for deleting its Rust is in
[Rust exit](rust-exit-plan.md).

The worked example is `crates/vesper-port-pilot`.

## The pieces

| Piece | Where | What it does |
|---|---|---|
| `vesper build --lib` | `@vesper/codegen-export` (`packages/vesper-codegen-export`) | Compiles a Loom package or one `.ves` file to one object. Every `pub fn` becomes the C symbol `vesper_<library>_<fn>`. |
| Interface file | `--interface out.json` | Describes every symbol and type at the boundary (schema `vesper.native.export-abi/<n>`). |
| Rust binding | `--rust-binding out.rs` | `extern "C"` declarations plus a safe wrapper per function. |
| `vesper-port-abi` | `crates/vesper-port-abi` | The `Abi` trait the bindings use, `ArithOverflow` and `RuntimeError`. It has no dependencies. |
| `vesper-port-harness` | `crates/vesper-port-harness` | The `build.rs` helper. It gets the object, archives and links it, sets `cfg(vesper_port)`, and checks the committed binding. |
| `vesper_package`, `vesper_port_object` | `tools/bazel/vesper_port.bzl` | The same compile step in Bazel, with `//:vesper_shipped_compiler`. |
| `vesper-port-build` | `crates/vesper-port-build` | Fixture: a multi-file package with a path dependency, built both ways. |

## The ABI

Values cross the boundary as eight-byte words:

- A scalar is one word.
- A tuple or struct is its fields in order.
- An enum is a tag word (the variant index) followed by the variant's fields.
- A `ChunkSeq[T]` and a `Box[T]` are one word, a pointer. The sequence header
  it points to is `{len, cap, data}`; `data` holds `len` elements packed at
  their stride (1 byte for `u8` and `bool`, 4 for `u32`, otherwise
  the element's words).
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
- **`.vsys` imports.** `// @export vsys direct rust=<path>` followed by
  `// | ` lines holding a `sys library` declaration imports C functions
  (`eff [Ffi[Lib]]`) that the Rust crate itself provides at `<path>`. Write
  `target = "@TARGET@", abi = "@ABI@"`; the compiler fills them in for the
  object's target. The binding references the shim symbols, so the linker
  keeps them. Rust state the port must keep between calls (an expanded key
  schedule, a TLS session, a buffer pool) is an opaque handle:
  declare `linear extern type Sealer;` in the library, return it from a
  constructor as `ForeignVal[Option[Sealer]]` (the shim returns
  `Box::into_raw`, or null), take it `in s: Sealer` / `inout s: Sealer`, and
  free it in one `sink s: Sealer` import (`Box::from_raw`). The checker then
  makes every Vesper path finalize the handle exactly once. A
  `nocapture inout p: CSlice[u8]` parameter takes the port's
  `inout p: Slice[u8]` in place, as `(*mut u8, usize)`, so the shim works on
  the packet buffer itself. Handles stay inside the Vesper library: an
  exported function cannot take or return one. The worked example is
  `tests/fixtures/ffi_handles/aead.ves`.

### Export ABI v3: state lent in place

The v2 binding converts every `copy` aggregate to words and back around each
call. For a port whose state is a large `copy` struct taken `inout` (BBR's
`Bbrv3` is 70 words), that conversion is most of the call. Writing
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

To use v3, keep the mirror as the port's storage in the Vesper build, and
the Rust value in the Rust build, behind the same API. The pilot's `gauge`
library (`src/gauge.rs`, `vesper/gauge.ves`, `tests/gauge.rs`) is the
pattern: `Meter` holds `repr::Gauge` or `Gauge`, `Samples` holds
`Vec<repr::Sample>` or `Vec<Sample>`, and the tests run against both builds.

### Export ABI v4: trees

`// @export abi 4` (optionally `abi 4 options`) keeps every v3 form and
object and adds what compiler-shaped crates need: trees in both directions,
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
- `.vsys` imports for targets `vesper-ffi` has no ABI for (for example
  `x86_64-apple-darwin`)

## Patterns for Rust APIs

Many Rust APIs do not map onto the forms above one to one. These five
patterns cover the common cases. Each has a pilot example in
`crates/vesper-port-pilot` (`vesper/kit.ves`, `src/kit/patterns.rs`), and
`tests/kit.rs` runs it against both builds.

**(a) Owned handles.** A Rust type with private state and methods becomes a
Vesper struct and `<type>_<method>` functions. The binding turns them into a
Rust type with methods and `Drop`, so callers do not change. Example:
`Counter` (`counter_new`, `counter_record`, `counter_hits`, ...) and the
linear `Ticket`, which must be closed.

**(b) Token slabs.** When the Rust API stores arbitrary `T` (closures, trait
objects, borrowed data), keep the values in a Rust `Vec<Option<T>>` and give
Vesper only the `u64` slot numbers. Vesper owns the logic (order, priority,
expiry), and Rust owns the payloads. Example: `TokenSlab<T>` over `Tokens`.

**(c) Sink closures become returned sequences.** A function that calls
`f(item)` for every result returns a `ChunkSeq` of the results instead, and
a thin Rust wrapper calls the closure. Example: `for_each_word` over
`word_bounds`.

**(d) A trait becomes a passed value or a command plan.** If the Rust code
asks a trait object for a value (`clock.now()`), ask it in the wrapper and
pass the answer in. Example: `is_expired`. If it tells the trait object to
act (`transport.send(..)`), Vesper returns the actions as a sequence of a
`copy` enum, and the wrapper applies them in order. Example: `broadcast` over
`plan_sends`.

**(e) Errors go through `Fail[E]`.** Declare the crate's error enum as a
`copy enum` in Vesper and raise it with `Fail::raise(e)`. With
`--rust-types`, the binding returns the crate's own Rust enum, so `?` and
`Display` keep working. Example: `mean` and `mean_or_zero`.


## Adding a port to a crate

1. **Claim the work.** Check open issues and pull requests for the crate,
   then open or claim an issue and link it from the pull request.

2. **Write the Vesper source** as a Loom package in `<crate>/vesper/`
   (`Loom.toml` named `@vesper/<short-name>`, root module `src/lib.ves`, more
   modules under `src/`, other packages as path dependencies). A single
   `<crate>/vesper/<name>.ves` file also works, as in the pilot. Give every
   public Rust function a `pub fn` with the same name and an equivalent
   signature, and keep helpers private. Each public Rust type that crosses the
   boundary gets a Vesper `copy` type with the same name, field names and
   variant names, because the binding implements `Abi` for the crate's own
   types. Run `vesper fmt` on the sources.

3. **Add the build script.** In `Cargo.toml`:

   ```toml
   [dependencies]
   vesper-port-abi = { path = "../vesper-port-abi" }

   [build-dependencies]
   vesper-port-harness = { path = "../vesper-port-harness" }
   ```

   In `build.rs`:

   ```rust
   fn main() {
       vesper_port_harness::Port::new("<name>", "vesper")
           .binding("port/binding.rs")
           .rust_types("crate")
           .build();
   }
   ```

   The second argument is the package directory (or the `.ves` file). The
   harness emits `cargo:rerun-if-changed` for every package directory of the
   closure and sets `cfg(vesper_port)` on the crate. A crate whose port is
   optional puts the harness behind a `vesper-port` feature and the call under
   `#[cfg(feature = "vesper-port")]`.

   **Where the object comes from.** The harness takes it from the first of:

   1. `VESPER_PORT_OBJECT` and `VESPER_PORT_GENERATED_BINDING`: a prebuilt
      object and binding. Bazel passes these through `build_script_env`. A
      crate with several libraries passes one per library, with the library's
      name in upper case appended (`VESPER_PORT_OBJECT_DECODER`).
   2. `VESPER_PORT_COMPILER`: a `vesper` executable, run as
      `vesper build --lib <package dir> --target $TARGET ... --rust-binding`.
      Build one with `bazel build //:vesper_shipped` and point the variable
      at its `vesper`.
   3. Otherwise the build stops and says to set `VESPER_PORT_COMPILER`.

   Under `cargo clippy`, or with `VESPER_PORT_CHECK_ONLY=1`, no object is built
   and no binding is checked; the crate still gets `cfg(vesper_port)`, so the
   same code is linted.

   **CPU features.** The harness passes the outer build's
   `CARGO_CFG_TARGET_FEATURE` as `--target-features`, so the port's object is
   built for the same CPU as the Rust it is measured against. For benchmarks,
   build both for the host with `RUSTFLAGS="-C target-cpu=native"`.

4. **Generate the binding.** Run `VESPER_PORT_BLESS=1 cargo test -p <crate>`
   once and commit `port/binding.rs`. Keep it outside `src/`: Bazel's rustfmt
   check formats every file under `src/`, and the generated text is not
   rustfmt-formatted. Every later build checks it, so a change to the Vesper
   source that changes a signature fails the build until you bless the
   binding again and review the diff.

5. **Forward the public API to the binding.**

   ```rust
   #[rustfmt::skip]
   #[path = "../port/binding.rs"]
   mod port_binding;
   pub use port_binding::*;
   ```

   Types that cross the boundary stay in the crate root. Use
   `vesper_port_abi::{ArithOverflow, RuntimeError}` for Vesper's builtin
   errors.

6. **Add CI.**
   - Bazel: declare the package with `vesper_package` (its manifest,
     `glob(["vesper/src/**/*.ves"])`, and a `vesper_package` per path
     dependency in `deps`), build it with `vesper_port_object(package = ...)`,
     and hand the object to the crate's build script with
     `build_script_data` plus `VESPER_PORT_OBJECT` and
     `VESPER_PORT_GENERATED_BINDING` in `build_script_env`, both
     `"$(execpath ...)"`. `crates/vesper-beacon/BUILD.bazel` and
     `crates/vesper-port-build/BUILD.bazel` show this. Run
     `aspect maintenance bazel sync-build-files` for a new crate.
   - Cargo: `aspect acceptance test-port-harness` runs the suites in
     `scripts/port-harness-plan.json`. The `Vesper ports` jobs of the
     Platforms workflow run it on Linux with a prebuilt compiler. macOS and
     Windows run only the export ABI tier (`scripts/port-abi-plan.json`).
     A crate with a Bazel `:port_divergence_detected` test does not need a
     plan block. SH7 qualification runs the suites in
     `scripts/port-harness-sh7-plan.json` with the candidate compiler.

## The unit-test rule

In-crate `#[cfg(test)]` unit tests often reach private functions or private
state, which the Vesper build replaces. Before deleting a crate's Rust
implementation, handle every such test in one of three ways:

- **Translate** it into an integration test under `tests/` that uses only the
  public API.
- **Port** it into a Vesper test next to the Vesper source, if it checks a
  private helper that has a Vesper counterpart.
- **Delete** it only if it tests a Rust-only detail that the port removes, and
  say so in the pull request.

## Moving the tests to Vesper

**Tests move, never vanish.** A pull request that deletes Rust may not delete
a Rust test without a replacement in the same pull request. Say which tests
moved where; the reviewer checks the counts.

- Library tests of a port crate become recorded goldens replayed from a
  Vesper package (see [record and replay](record-and-replay.md)).
- Tests that embed Vesper programs and check them through the compiler
  become one `.ves` file per case under `tests/vesper/<family>/`, run with
  `vesper test tests/vesper --engines all`.
- Tests that run the `vesper` binary become command-line replays under
  `tests/cli/`.

`aspect maintenance convert-rust-tests -- classify` sorts every Rust test file
by shape and counts what is left (add `--files` for one row per file).
`aspect maintenance convert-rust-tests -- convert tests/<file>.rs --out
tests/vesper/<file> --vesper <vesper> --write` turns calls of known helper
shapes into `.ves` files, keeps only the files that pass, and records the
covered `#[test]` functions in `converted.json`.

## Proving the harness can fail

A differential harness that cannot fail proves nothing. The pilot builds a
deliberately divergent port from its real source:

- In Cargo, `Port::edit` makes the change under the `vesper-port-divergent`
  feature. On a package it edits a copy of the closure in `OUT_DIR`, and the
  text must occur exactly once across the root package's `.ves` files.
- In Bazel, the `edits` attribute of `vesper_port_object` makes the same
  change. For a package, `edit_src` names the file to edit; the rule copies
  the package closure with its layout and edits the copy.

`crates/vesper-port-build` (feature `divergent`) shows both. CI checks that the
API tests fail on exactly the changed function and pass on the rest:
`//crates/vesper-port-pilot:port_divergence_detected` in Bazel, and
`aspect acceptance test-port-harness` in Cargo. Add one such divergence check
per ported module.

## Seed copies

A Rust crate that must link a crate's Rust implementation rather than its
Vesper port depends on a seed package by rename:

```toml
vesper-pulse = { path = "../vesper-pulse/seed", package = "vesper-pulse-seed" }
```

The seed package (`crates/<crate>/seed/`, package `<crate>-seed`) has the same
library name and builds the crate's Rust sources (`[lib] path =
"../src/lib.rs"`) with no build script, so `cfg(vesper_port)` is off. Its
`BUILD.bazel` is written by hand. `vesper-pulse` and `vesper-highlight` have
seeds. A Cargo feature cannot do this job, because Cargo unifies a package's
features across the whole build.

**The guard.** A port-backed package (one whose build script runs
`vesper-port-harness`) must not enter the normal or build dependency closure
of `vesper-native-link`, `vesper-fiber-abi` or `vesper-codegen-verified`,
which link no Vesper-built code. Two checks enforce it:

- Cargo: `crates/vesper-port-harness/tests/closure_guard.rs` reads
  `cargo metadata`.
- Bazel: `//crates/vesper-port-harness:compiler_closure_has_no_ports` reads
  `genquery` results for `kind('vesper_port_object', deps(...))`, with
  `//crates/vesper-beacon-arrow` as the positive control.
