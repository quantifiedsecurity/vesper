# @vesper-std

The Vesper standard library, written in Vesper. Each directory is its own
package. The pure packages declare `capability_ceiling = ["Fail", "Alloc"]`
and are plain Vesper over the builtin `ChunkSeq[T]` and `Slice[T]`; the
packages that reach the operating system import a `.vsys` library
(`StdEnv`, `StdFs`, `StdProcess`, `StdCpu`, `StdSync`, `StdTerminal`) and add it to their
ceiling.

| Package | Directory | Contents |
|---|---|---|
| `@vesper-std/core` | `core/` | `min`, `max`, `clamp`, `swap`, `ordering_sign`, `reverse`, `then_cmp`; modules `option`, `result`, `mem`, `scratch`, `holding`, `pulse`, `txn`, `chorus`, `secret`, `fip`, `silicon`, `focus`, `pact`, `retry`, `iter`, `config`, `transition`, `anvil` |
| `@vesper-std/collections` | `collections/` | module `btree`: `CacheBTree[K, V]` ordered map (`btree_new`, `insert`, `remove`, `get`, `contains_key`, `len`, `is_empty`, `clear`) with `btree_cursor` (`first`, `last`, `nth`, `lower_bound`, `cursor_first`, `entry`, `advance`, `range_into`); module `flat_table`: `FlatTable[K, V]` hash map; module `sets`: `OrderedSet[K]`, `FlatSet[K]`; module `radix_seq`: `RadixSeq[T]` with O(1) `freeze` snapshots; module `sek`: `Sek[T]` double-ended chunked sequence (`push_back`, `push_front`, `pop_back`, `pop_front`, `get`, `set`, `split_off`, `concat`, `fold_range`, `freeze`), its persistent snapshot `SeqSnap[T]` (`get`, `len`, `clone`, `thaw`, `fold_range`, `uncontended`, `par_map`, `par_filter`, `par_reduce`) and `LocalSnap[T]`, a snapshot on one thread (`get`, `len`, `clone`, `pushed`, `contend`, `fold_range`) |
| `@vesper-std/fmt` | `fmt/` | `write_u64`, `write_i64`, `write_hex_u64`, `write_u64_radix`, `write_bool`, `write_bytes`, `parse_u64`, `parse_i64`, `parse_u64_radix` (`ParseIntError`), `fnv1a64`, `fmt` tag sugar; module `text`: `push_u64`, `push_i64`, `push_hex_u64`, `push_u64_radix`, `push_bool` (append to a `String`), `u64_to_string`, `i64_to_string`, `parse_u64_str`, `parse_i64_str`, `parse_u64_radix_str` (from a `Str`) |
| `@vesper-std/bytes` | `bytes/` | `read_u8`, `read_{u16,u32,u64,i64}_{le,be}` (an `Option`), `push_*` (append to a `ChunkSeq[u8]`), `put_*` (overwrite in a `Slice[u8]`, `false` when out of range); module `ascii`: ASCII byte constants by name (`SPACE`, `DIGIT_ZERO`, `OPEN_BRACE`, ...); module `bits`: `bits` bitfield tag sugar; module `lit`: `Ipv4Addr`, `Regex`, and `hex`, `bytes`, `dur`, `ip`, `re` literal tag sugars |
| `@vesper-std/num` | `num/` | numbers every package means the same way: `WORD_BYTES`, `BYTE_BITS`, `BYTE_MASK`, `DECIMAL_BASE`; declares no capabilities |
| `@vesper-std/cpu` | `cpu/` | CPU instructions under `eff [Ffi[StdCpu]]`, assembled for the target: `random_ready`, `random64`, `x86_cpuid`, `x86_has_rdrand`, `x86_rdtsc`, `x86_rdpmc`, `x86_rdrand64`, `x86_pause`, `aarch64_cntvct`, `aarch64_pmccntr`, `aarch64_pmevcntr`, `aarch64_rndr`, `aarch64_yield` |
| `@vesper-std/toml` | `toml/` | `parse` (a `Doc`: the `toml` crate's tree with toml_edit's entry order and spans, or its exact error text) and `dump` (a canonical text form for differential tests) |
| `@vesper-std/sugar` | `sugar/` | control-flow, pipeline, SIMD lane, and telemetry `sugar` (manuscript §§7.5–7.8): `guard`, `when`, `while`, `defer`, `ensure`, `errdefer`, `pipe` (`|>`), `pipe_try` (`|?>`), `Vec4` with `vec_add` (`.+`), `vec_sub` (`.-`), `vec_mul` (`.*`), `vec_eq` (`.==`), `lanes`, `log`, and `trace_span` |
| `@vesper-std/stream` | `stream/` | `Stream`, `EffStream`, `TryStream`, `IntoStream`, `Sink`, and the linear `Emit` effect. Includes pull sources, lazy adapters, terminal folds, and push handlers. |
| `@vesper-std/arena` | `arena/` | `Arena[T]`: typed index arenas over one `ChunkSeq[T]` |
| `@vesper-std/graph` | `graph/` | Compact directed index graphs |
| `@vesper-std/hash` | `hash/` | Content digests and table hashes |
| `@vesper-std/intern` | `intern/` | `Interner`: each distinct string as a dense 32-bit `Symbol` |
| `@vesper-std/sort` | `sort/` | Sorting over lent slices |
| `@vesper-std/unicode` | `unicode/` | Unicode normalization and case mapping over UTF-8 bytes and the alphabetic and numeric properties of code points, from tables generated from the Unicode Character Database |
| `@vesper-std/verify` | `verify/` | Mathematical integers for verification, and the `ghost_calc`, `while_verified`, and `assert_because` sugars |
| `@vesper-std/test` | `test/` | Assertion helpers for Vesper Anvil tests |
| `@vesper-std/env` | `env/` | Process arguments, environment variables and current directory, over `StdEnv` |
| `@vesper-std/fs` | `fs/` | Files and directories, over `StdFs` |
| `@vesper-std/process` | `process/` | Child processes, over `StdProcess` (see [its README](process/README.md)) |
| `@vesper-std/sync` | `sync/` | Concurrency primitives (`Park`, `SpinLock`, `RawMutex`, `Mutex[T]`, `Condvar`, `RawRwLock`, `RwLock[T]`, `Once`, `OnceLock[T]`, `Barrier`, `Semaphore`, `BoundedQueue[T]`), over `StdSync` (see [its README](sync/README.md)) |
| `@vesper-std/terminal` | `terminal/` | Terminal access, over `StdTerminal` |
| `@vesper-std/script` | `script/` | Owned OS strings (uninterpreted bytes on POSIX, WTF-8 on Windows) for scripts |
| `@vesper-std/cli` | `cli/` | Runtime support for a script's derived command line |
| `@vesper-std/wasm` | `wasm/` | The linear memory of a library module of a core `wasm32` build, for the modules that export functions: `wasm_memory_copy`, `wasm_memory_address`, the heap `wasm_memory_mark`, `wasm_memory_reset` and `wasm_memory_retain`, and the state cells `wasm_memory_cell` and `wasm_memory_set_cell` |

`tests/` is the `@vesper-std/tests` package: unit tests for every public
function, and the Strata conformance trace generators.

## Catalog sugar

Import each declaration by name, for example `use @vesper-std/core::chorus::{send, recv, close};`.
The channel operations rebind the same local after each protocol step.

| Module | Declarations | Use |
|---|---|---|
| `@vesper-std/sugar` | `guard`, `when`, `while`, `defer`, `ensure`, `errdefer`, `pipe`, `pipe_try`, `vec_add`, `vec_sub`, `vec_mul`, `vec_eq`, `lanes`, `log`, `trace_span` | Exit-aware `defer`, linear-checked `errdefer`, `ensure` guards, `\|>` / `\|?>` pipelines, `Vec4` `.+` / `.-` / `.*` / `.==` operators and `lanes` strip-mining, and `Telemetrable`-gated `log{ .. }` / `trace_span`. |
| `@vesper-std/core::mem`, `@vesper-std/core::scratch` | `emplace`, `swap`, `scratch` | `emplace out frame.pkt { magic: m, crc: c };` initializes fields in source order; `swap inout a, inout b;` swaps in place; `scratch arena[4096] { .. }` scopes a bounded `ScratchArena`. |
| `@vesper-std/core::holding`, `@vesper-std/sync` | `holding`, `holding_lifo`, `holding_lock` | `holding r = open() { .. }` releases any `Release` value; `holding_lifo g = acquire_lifo_guard(tag) { .. }` enforces `@lifo` guard order; `holding_lock ticket = mutex { work() }` unlocks on every exit path. |
| `@vesper-std/core::pulse`, `@vesper-std/core::retry` | `par`, `within`, `race`, `retry` | `par { a() } and { b() }` joins both children; `within d { work() } on_timeout { recover() }` and `race{ timeout d => fb, primary => work() }` handle `Cancel` locally; `retry n backoff d { .. }` retries `Result` bodies. |
| `@vesper-std/core::chorus`, `@vesper-std/core::txn` | `send`, `recv`, `close`, `transact` | `send req on sink ch; recv reply from sink ch; close sink ch;` steps linear channels; `transact inout s { .. }` snapshots `copy` state and restores on `Fail`. |
| `@vesper-std/core::secret`, `@vesper-std/core::silicon`, `@vesper-std/core::fip` | `ct_if`, `modify_reg`, `morph` | `ct_if mask { a } else { b }` selects branchlessly; `modify_reg inout uart.cr { .txe = 1, .rxe = 1 };` coalesces one read and write; `morph sink node { .. }` rewrites boxes in place under `@fip`. |
| `@vesper-std/core::{focus, pact, iter, config, transition, anvil}` | `focus`, `using`, `any`, `all`, `sum`, `count`, `collect`, `max`, `update`, `transition`, `test`, `prop` | Disjoint field sub-borrows, expression-scoped `using model`, allocation-free fold/collection tags, `copy` struct updates, typestate transitions, and test/property item sugars. |
| `@vesper-std/bytes::{bits, lit}`, `@vesper-std/fmt` | `bits`, `hex`, `bytes`, `dur`, `ip`, `re`, `fmt` | Packed bitfields, byte/capacity/duration/IPv4/regex literal tags, and `fmt{ inout dst; .. }` / `fmt{ new; .. }` formatting. |
| `@vesper-std/verify` | `ghost_calc`, `while_verified`, `assert_because` | `ghost calc { a == b; <= c }` chains `@0` equalities and bounds; `while c invariant p decreases d { .. }` checks invariants and variants; `assert p because lemma;` attaches a proof witness. |

A local destination needs an explicit type and exclusive storage.

```vesper
use @vesper-std/core::mem::emplace;

struct Pair { left: u64, right: u64 }

fn fill(out dst: Pair) {
    emplace out dst { left: 19, right: 23 };
}

pub fn main() -> u64 {
    let mut p: Pair = uninit;
    fill(out p);
    wrapping_add(p.left, p.right)
}
```

Each returning path must initialize every leaf exactly once. The checker
tracks nested fields, forwarded writes and branch joins within the
compiler's field schema budget. The parameter is write-only through
return. Completion makes a local an ordinary owned value, including its
linear consumption obligation. A call only initializes its destination
on the normal return edge. A later abort cannot discard an initialized
linear field or record. An `out` argument needs fresh storage, even for
a copy record. A shared argument may read a previously initialized
sibling of a local field. The checker rejects a read before its write.

Channel operations consume the current endpoint and rebind a local
to its successor. Every returning path must consume the final endpoint.
Register updates require `read_for_update` and `write`. A local or field
path keeps the address stable across the two operations.

The compiler pairs `@fip` box construction with storage released by a
consuming pattern. Stage 2 records the source binding and slot index in
`BoxReuse`. A control-flow join transfers the selected predecessor's
pointer. An eligible tail call forwards the caller's destination as a
hidden argument. The callee writes the returned box there. An unmatched
allocation fails the `@fip` check. The imported catalog test measures
Wasm heap movement around successive rewrites, after allocating the input.

`Pulse::scope` lends two closures until both have joined. Their results
can have different types and appear in source order. A native build runs
the first closure on a thread of its own and the second on the caller,
which joins the first before the scope returns. At most 256 such threads
run at once, and a closure past that runs on the caller, so closures that
wait for each other need fewer in flight. The pair runs in order instead
when a closure can leave the scope other than by returning, such as a
`raise` handled outside it, when the second reads a value the first
computes, or when a handler with state outside the scope serves an
operation inside it. Constant-time, instrumented and verified builds,
the evaluator and single-threaded Wasm also use the serial schedule. Siblings may share reads and write disjoint
fields or slices. For example, with a shared immutable `mid`, two arms
can pass `out s[0..mid]` and `out s[mid..s.len()]` to functions that
initialize the entire slice with `fill`. The descriptor already exists.
Its length is available while its elements are write-only. A conditional
`try_set` cannot prove complete initialization.

For two shared `u64` parameters `x` and `y`, the true branch of
`if x <= y` permits parallel `inout` loans of `s[0..x]` and
`s[y..s.len()]`. The same writes to an `out` slice could leave a gap.
The true branch of `if x == y` proves that the endpoints meet, as
does the other branch of `if x != y`. A child that binds a new `y`
cannot use the outer binding's proof. An `out` call can read a fully
initialized sibling field, but it cannot read its destination through
another argument, even if the ABI passes that argument by value.

`Pulse::timeout` uses milliseconds from the caller's monotonic `Clock` handler.
`within 5.ms() { work() } on_timeout { recover() }` evaluates its
duration once. Cancellation is cooperative.
Call `Cancel::check()` inside long computations. The runtime checks once
more on completion and skips the body for a zero duration. Other effects
retain the caller's handlers. For example, `Fail::raise` exits through
the caller's `Fail` handler without running the timeout recovery block.

Each `within` installs a checkpoint around its own body. An inner
checkpoint consults the enclosing deadlines first, so an expired outer
scope cancels its descendants. If only the inner deadline has expired,
the inner recovery runs and the outer computation continues. The
discarded continuation cannot perform a later operation. The elapsed
time calculation uses wrapping subtraction across a clock rollover.

The source verifier checks `ghost calc` in integer proofs and verifies
word-loop invariants and decreasing measures before masking the checked
annotations. Masking preserves the byte offsets of executable code.
Stage 2 checks proofs during package loading, with the Vesper verifier
`vesper-proof` (`packages/vesper-tool-proof`) next to `vesper` or on `PATH`.
The compiler rejects those modules if the verifier is unavailable or cannot
verify the annotations. The shipped build does not include `vesper-proof`:
`vesper build` declines its dependencies `@vesper/check-data`,
`@vesper/verify-source` and `@vesper/coma`.
`vesper emit file.ves --emit lean` includes the checked chains
as Lean `calc` blocks and the loop obligations as Boolean formulas for
`bv_decide`. The word verifier requires a decreasing measure. A loop
can supply a function's only proof obligations.

## Using it

Add a path dependency and import by module:

```toml
[dependencies]
"@vesper-std/collections" = { version = "^0.1", path = "../packages/vesper-std/collections" }
```

```vesper
use @vesper-std/collections::btree::{CacheBTree, btree_new};

fn main() -> u64 {
    let mut m: CacheBTree[u64, u64] = btree_new[u64, u64]();
    m.insert(3, 30);
    match m.get(3) {
        Option::Some(v) => v,
        Option::None => 0,
    }
}
```

Keys need the builtin `Ord` (`CacheBTree`, `OrderedSet`) or `Eq + Hash`
(`FlatTable`, `FlatSet`). The integers, `bool`, `()` and small tuples have
them; a struct opts in with empty impls such as `impl Ord for Point {}`.

Pull-stream adapters own their sources. Terminal consumers such as `find`,
`nth`, and `collect_seq` take an `inout` stream, so it is still available after
the call. Import `Stream` alongside the source to call `.next()` or use
`for item in inout source`.

## Design notes

- **Determinism.** No public result depends on hash values or capacity.
  `FlatTable` keeps entries densely in insertion order (removal moves the last
  entry into the hole) behind an open-addressing index, so `entry_at(i)` is a
  function of the operations performed. `Hash` is the builtin FNV-style fold.
- **`CacheBTree`.** A B+tree with 16 keys per node. Nodes live in flat arenas
  indexed by `u64`, so the tree holds no pointers. Removal does not merge
  nodes: leaves may become empty and every read skips them. Rebalancing on
  removal, the SIMD rank search and the `B` parameter of the manuscript are
  not implemented.
- **`RadixSeq`.** The 32-way radix sequence of manuscript chapter 13 over
  `ChunkSeq`. `freeze` is O(1) and starts a new epoch; later edits copy only the
  path they touch, so snapshots never change. Nodes are reclaimed only when the
  sequence is dropped.
- **`Sek`, `SeqSnap` and `LocalSnap`.** The transient chunked sequence of the
  manuscript's standard collections, after Sek. The name `ChunkSeq` belongs to
  the builtin growable buffer, so the library sequence is `Sek`. Leaf
  chunks hold 128 elements and higher chunks 16 children, and a snapshot of at
  most 32 elements is one exact array. The chunks between the two ends are
  `Shared` blocks: they never change, so `set` there and every move of a chunk
  into or out of the middle builds new blocks along one path. `freeze` moves a
  long sequence's parts without copying elements, and `thaw` copies at most the
  four end buffers. `fold_range` steps through a range chunk by chunk. Elements
  are `copy`. A `SeqSnap` never writes a block it shares. `uncontended` gives a
  `LocalSnap`, which holds the snapshot and a tail of up to 128 elements in an
  `AppendBuffer`: `pushed` returns a longer sequence and writes into the tail
  in place unless another snapshot has appended there, and a full tail joins
  the snapshot. A `LocalSnap` is `pinned`; `contend` copies its tail into a
  `SeqSnap`, which can cross threads. `par_map`, `par_filter` and `par_reduce`
  on a `SeqSnap` halve it into up to eight parts of at most 1024 elements or an
  eighth of the length, and run the halves with `Pulse::scope`, on threads in a
  native build. The function they take only reads what it captures, and the one
  given to `par_reduce` is associative with `identity` as its unit. When a
  closure literal alone decides `par_map`'s element type, a native build needs
  it written, as in `let doubled: SeqSnap[u64] = snap.par_map(..)`.
- **Inside `inout` methods** code uses `try_get`/`try_set`, because an
  abortable effect may not cross a live `inout` loan (E0402).
- **Strings.** `fmt` writes ASCII into `ChunkSeq[u8]`; module `fmt::text`
  wraps the same formatters and parsers for `String` and `Str`. There is no
  float formatting.
- **Eq, Ord, Hash** are builtin traits of the compiler.

## Tests

Run the unit tests of one package, or the integration suite and conformance
traces in `tests/`:

```sh
vesper test packages/vesper-std/core
vesper test packages/vesper-std/tests
```

The traces must regenerate byte for byte the seven reference traces in
[`packages/vesper-std/tests/fixtures/strata/`](tests/fixtures/strata)
from the Vesper `CacheBTree` and `RadixSeq`; `tests/cli/std-models`
runs them.
