# @vesper/lean-extract

Lean extraction: it turns a checked, lowered Vesper module into a Lean 4
module and the proof projection that `vesper verify` checks. The CLI uses it
for `vesper emit --emit lean` (`extract_text_bytes_from_lowering`) and
`vesper verify --extract` (`extract_report_bytes_from_lowering`).

## How a module is built

1. **Head.** Everything before the first source function: the prelude and
   simp bundles, the ADT groups with the getters of recursive structures,
   the effect classes and lifts, and the module wrapper (`import Std`, the
   options, `namespace Vesper`).
2. **CFG extractor.** Eligible pure functions without fallible operations
   become one `partial def` per block over the block's live locals. The
   function reads the lowered program through `@vesper/place-ir`. Live sets
   are bitsets in local order, so block parameters come out in a fixed
   order. Constructor folds and guarded `u64` counters take the structured
   path to keep the pattern or guard on the recursive edge. The measure can
   be in any parameter position and must agree on both edges of a
   two-function cycle. A `while` loop with a `decreases` clause becomes one
   `termination_by` definition at its header, with the loop's body written
   inside it, when neither the loop nor a loop it holds has a `match` or
   closure,
   and each name in the measure is an unsigned integer of at most 64 bits
   that is live where the loop starts and that no loop it holds writes.
   Lean must then prove the loop terminates from its branch conditions and
   the comparisons in its `invariant`.

   A function with effects takes this path when it has a loop, or a `return`
   the source form does not write (see below), and names every effect in a
   closed row. Its block definitions are polymorphic in the monad
   `m`, with one capability per effect, and `decreases` means what it does
   without effects. Where the row can abort, the definitions report the
   `inout` parameters to the caller's `$sync` before each statement that may,
   so a handler sees the writes made so far. A `handle`, a closure or a call
   through a function value is refused in such a function. A call that lends an
   `inout` parameter on to a function with effects passes a `$sync` that stores
   the callee's report and reports the caller's parameters in turn. A
   generator's loops are `partial`.

   In a function that calls itself the block definitions are `partial`, so
   a measured loop there becomes a definition of its own, as a held loop
   does below, when its body makes no call back into the function.

   A loop held by another, which has a `decreases` clause or sits in a loop
   that has one, becomes a definition that runs to the loop's end and returns
   the locals it writes that are read afterwards. The code around it calls
   that definition and goes on. It carries `termination_by` under the rule
   above and is `partial` otherwise. Such a loop ends in one place, so one
   that holds a `return` stays in block definitions, as does every other
   loop, all of them `partial`.

   A loop with such comparisons tests them in the extracted definition and
   runs a `partial` copy where they fail, so the model computes the same
   result. Lean proves termination only where the invariant holds; `vesper
   verify` is what proves the invariant.
3. **Structured extractor.** Functions the CFG gate refuses are extracted
   from their bodies: over `Id` when they use no effects, and otherwise
   polymorphic in their monad `m`, with effect operations, handlers
   (`HandlerCPS` layers, lifts, evidence, resumptions), effectful closures
   and calls.
   A function with effects that returns early writes the rest of the function
   in each branch that goes on. The source form does this for a function that
   has a guard (`if c { return v; }` among its body's statements), and for one
   that returns from inside an `if` or a `match` and has a `handle`. A
   `return` anywhere else, such as in an argument, goes to the CFG path.
4. **Module.** Definitions are ordered by their strongly connected
   components. Recursive functions get `$fuel` companions, structural folds
   or checked `termination_by` definitions, and a totality report.
   A function with a `decreases` clause is always a `termination_by`
   definition over the written measure, and Lean must prove it.
   Contracts become `$contract` and `$admissible` propositions. Definitions
   that cannot be executed are listed as omitted.

The extractor writes the prefix-order word stream that the
`@vesper/lean-syntax` printer reads directly, instead of building a tree and
encoding it. Every text is a symbol of the `@vesper/check-data` names table,
so the table's bytes are the printer's text pool. Types are checked in a
fixed order before they are written (`ty_error`), and the first error wins.

| File | Contents |
|---|---|
| `src/prelude.ves` | The fixed declarations at the top of every module |
| `src/head.ves` | ADT groups, recursive structures, getters, effect classes and lifts |
| `src/ty.ves` | A checked type as a Lean type |
| `src/build.ves` | The Lean syntax builder over the word stream |
| `src/tm.ves` | Lean terms as word ranges, for the structured extractor |
| `src/cfg.ves` | The CFG extractor's gate, definitions and uses, arm bindings, liveness |
| `src/emit.ves` | The CFG extractor's emitter: blocks, instructions, patterns, terminators |
| `src/loops.ves` | Which loops extract with a termination proof, and their measures |
| `src/gen.ves` | The structured extractor and the `$fuel` companions |
| `src/module.ves` | Definition order, recursive reach, omitted definitions |
| `src/contract.ves` | Contract propositions |
| `src/arithmetic.ves` | Integer range guards shared by both extractors |
| `src/ast.ves`, `src/ast_lower.ves` | The function bodies, built directly from the Place IR lowering |
| `src/closure_lift.ves` | Lifting closures into top-level `$lambda_{owner}_{dest}` functions |
| `src/fn_input.ves`, `src/input.ves` | The function and effect sections of the input |
| `src/markers.ves` | Forge provenance for an already checked module |
| `src/lib.ves` | The module wrapper and the entries |

## Entries

- `extract_text_bytes_from_lowering` and `extract_report_bytes_from_lowering`
  take the checked lowering, lift the closures, and return the module text or
  the full report. They are the CLI's entries.
- `extract_module` and `extract_module_from_lowering` return the module, then
  `-- proof` and the proof module, then `-- omitted`, `-- totality` and
  `-- contracts` lines, or `error: <message>`.
- `extract_head`, `extract_cfg_functions` and `extract_structured_functions`
  return the head, or per source function `none`, the error or the
  definitions, for inspecting one stage.

The word-stream input is the `@vesper/check-data` world, then the effect
section (`src/input.ves`), the `@vesper/place-ir` program, the function
sections (`src/fn_input.ves`: signatures, call types, lifted closures), the
AST section (`src/ast.ves`) and the contract section (per contract the
function, its `requires_` predicate or none and its `ensures_` predicate,
then per function its generics).

## Range patterns and array elements

Lean has no range pattern, so a match with one (`1..=5`, `0..10`) takes a
tuple: one test per arm that holds a range, then the value. A test matches the
arm's pattern with a fresh name at each range and checks the bounds, and the
arm requires its own test.

A fixed array is a tuple in the model, so a write of one element, by assignment
or through an element lent `inout`, rebuilds the tuple. An index that is not a
literal is held in a local and compared with each position. The terms grow
with the square of the length, so a write to an array longer than 48 elements
is refused.

A function without blocks takes the structured extractor for its element
writes. A function with a loop, or a `return` before its tail expression, has
its blocks written: they read an element by a chain over the positions and
rebuild the tuple for a write, both up to 48 elements. An element index the
checker cannot prove in range is refused there. So is a compound operator that
can abort: `a[i] = a[i] + v` extracts where `a[i] += v` does not, as for a
local.

## Refusals

A function whose types Lean cannot represent (128-bit fields, rows,
effectful function fields, names Lean cannot spell) is refused with an
error; the first error ends the extraction. So is a function with a
`decreases` clause that has a loop or returns before its tail expression,
or that is mutually recursive with a function without one.

A call that lends a `Slice` `inout` is written back into the sequence the
slice views when the argument is a `ChunkSeq` or a fixed array, a range of
one, or a `Slice` parameter. Any other slice argument is refused. A fixed
array is a tuple in the model, so a slice of one is an `Array` holding its
elements and a write-back rebuilds the tuple.
A write through `try_set` on a slice is modeled in a function without effects
and refused in one with them. A fallible write of an array element is refused.
