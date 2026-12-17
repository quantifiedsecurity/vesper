# Source contracts and destination passing (#7359)

This implementation note describes the subset of manuscript §§4.4–4.5
that the compiler checks on the unoptimized Place IR. The source parser
retains the annotations. The ordinary type, ownership and layout passes see
their underlying types. The checker keeps a separate record of obligations
for the functions and binding sites that introduced them.

## Caller storage

```vesper
struct Pair { left: u64, right: u64 }

fn set(out value: u64) {
    value = 42;
}

fn fill(out pair: Pair, flag: bool) {
    if flag { pair.left = 1; } else { pair.left = 2; };
    set(out pair.right);
}

fn main() -> u64 {
    let mut pair: Pair;
    fill(out pair, true);
    pair.right
}
```

The implementation uses an uninitialized typed local for caller storage.
An `out` argument must identify fresh storage, a fresh field, or a forwarded
destination. A local becomes readable once its entire field tree is initialized.
An `out` parameter remains write-only throughout its body.

The checker propagates `OutInitTree` through control-flow joins and loop
backedges. A normal return needs full coverage. An unwind can leave the
destination unfinished if no linear field is live. A possible prior write
prevents a second initialization. The evaluator passes a slot, and native
code passes the caller's address through the exclusive parameter ABI.

### Indexed destinations and fixed-size slices

```vesper
fn set(out x: u8) { x = 7; }

fn fill(out left: [u8; 2], out right: [u8; 2]) {
    for i in 0..2 { set(out left[i]); }
    right = [3, 4];
}

fn main() -> u8 {
    let mut xs: [u8; 4];
    fill(out xs[..2], out xs[2..]);
    wrapping_add(xs[0], xs[3])
}
```

An argument slice has its own zero-based index space and borrows a
contiguous region of the caller's fixed array. The callee receives the
address of its first element. A destination `out left: Slice[u8, @2]`
uses the same fixed storage as `out left: [u8; 2]`. Two borrowed regions
have to be disjoint. Coverage and alias checks translate nested views
back to the caller's indices. For example, `xs[1..3][0]` aliases `xs[1]`.
An index selector on a *parameter*, such as `out xs[1..3]: [u8; 4]`
or `out xs[1, 2]: [u8; 4]`, keeps the full array's layout and original
indices. Only the selected elements may be initialized by that call.

The CFG pass keeps concrete integer counters for bounded range loops.
It checks early exits, repeated writes and gaps, including a loop that
might not run. A named index passed to a call must be immutable and have
a known value on every incoming path. A half-open interval needs static
bounds. An omitted lower bound uses zero. A named array can omit the
upper bound to use its full length.
The destination tree and CFG exploration have work limits. Dynamic
`Slice[T]` buffers, arena and pinned allocations, and destinations captured
by handlers or closures remain outside this implementation.

## Tail-modulo-cons

For a direct recursive constructor such as
`List::Cons(n, Box::new(build(wrapping_sub(n, 1))))`, optimized native
code can write the outer constructor to the caller's return buffer, allocate
the next box, and jump to the function's loop header with that box as the
next destination. The number of boxes still grows with the list length.
The construction loop uses constant stack space.

Each recursive branch may return directly, tail-call itself, or put
its recursive result under one or more boxed constructors. The pass
builds nested constructors from the outside in. It accepts independent,
total scalar operands after the recursive argument. Small enums returned
in registers use one local buffer for the first node. Larger values use
the caller's return buffer. An effect-free list map can advance a borrowed
input list while filling a separate output list. Its pattern matches leave
the input boxes with their owner. Other inputs and locals must be scalar.
The pass skips pending drops, slot reuse, multiple recursive holes and
observable work after recursion.

## Integer contracts

```vesper
type Small = { n: u8 | n < 10 };

fn advance(inout x: Small ~> { n: u8 | n == x + 1 }) {
    x = x + 1;
}

fn main() -> { n: u8 | n == 5 } {
    let mut x: u8 = 4;
    advance(inout x);
    x
}
```

In the postcondition, `n` denotes the updated value and `x` denotes its
entry value. A direct call checks the parameter predicates together against
the old arguments. The normal successor gets a fresh value for each updated
place. A call without a postcondition forgets the borrowed subtree's value.
Copies made before the call and disjoint siblings retain their original
meaning. Unwinding across a non-stationary parameter is rejected. A
stationary refined parameter must satisfy its invariant at a possible
abort as well as on return.

For a struct `State` with two integer fields a postcondition can read
`{ t: State | t.count == s.count +% 1 && t.tag == s.tag }`. Fixed arrays
support literal predicate indices such as `t[0]`. Symbolic reads and
writes in the body use a finite choice among in-bounds elements and
preserve all other fields on each path.

A refinement may sit under `Option`: `Option[{ v: u64 | v != 0 }]` is proved as
a pair of whether the option holds a value and its payload. `Some(e)` must
establish the predicate for `e`, `None` has no obligation, and the arm of a
`match` that binds `n` in `Some(n)` (the other arm is `None`) sees the
predicate for `n`. A parameter or result of that type works the same way,
at calls and at returns. Such an option may not be `inout`, `let mut` or a
struct field, and the payload must be a scalar. Lowering removes the
annotation once the checker has accepted the module, so `run` and `emit`
read `Option[u64]`. Niche packing into one word is separate work (#8153).

An owned box carries its payload in the symbolic heap. For example,
`inout b: Box[u8] ~> { v: Box[u8] | match v { Box(n) => n == 6 } }`
checks the replacement payload. A match on `b` in that predicate still
sees the original payload. The ownership checker enforces exclusivity.

For a local Cargo build, install the Bitwuzla CLI on `PATH` to discharge proof obligations. The
compiler sends bounded QF_UFBV queries over machine-width values. It
checks definedness for checked arithmetic and models wrapping arithmetic
modulo the width. Only `unsat` discharges the negated obligation. A missing
solver, timeout, unknown answer, unsupported predicate or exhausted budget
produces `E1599`.

The Bazel test `//:test/source_contracts` requires Bitwuzla even on a
host with no system install. The Linux all-targets CI job runs that test.
`MODULE.bazel` pins the upstream 0.11.1 archives and checksums for Linux
x86-64 and arm64, macOS arm64, and Windows x86-64. With Cargo, set
`VESPER_REQUIRE_BITWUZLA=1` to require the same positive tests. Otherwise
an absent solver exercises the failure path and skips solver-dependent cases.

The proof pass supports branches, bounded loops, immutable refined locals, integer
and product parameters and results, and strong updates to exclusive
places. It does not infer loop invariants or reason about arbitrary
shared heap aliases. Interface and native library exports reject signatures whose
contracts they cannot preserve. To invoke a function with an input
contract from a host, use a Vesper entry point that establishes it.

### Solver pipeline (`@vesper/sundance::refine`, #8146)

The Vesper solver answers refinement queries through one interface. A query
over bit-vector terms and uninterpreted functions (QF_UFBV) ends in `VALID`,
`INVALID` (a counterexample exists) or `UNKNOWN`, and only `VALID` admits an
obligation (`admits`). `UNKNOWN` carries its reason: a query past
`Limits::max_gates`, a search that spent `Limits::proof_budget`, a term outside
the logic (wrong sort, width or arity), more applications than
`Limits::max_applications`, or an exhausted inference limit. Every limit is a
count, so a run is deterministic.

Uninterpreted functions reduce to bit-vectors by Ackermann's construction: an
application is a fresh result word, applications to identical wires share it,
and each query adds one congruence implication per pair of applications of a
function. No quantifier enters the query, so a `VALID` answer still rests on the
replayed refutation of the underlying certified solver.

Invariant inference is separate from validity queries. A finite candidate set
(`add_bounds`, `add_relations`, `add_flag`, at most `Limits::max_qualifiers`) is
filtered by Houdini rounds: `retire_unproved` drops every candidate that is not
proved at loop entry, and then every candidate not proved after one iteration
from the survivors, until a round retires nothing. The surviving conjunction is
inductive because each member was proved, so inference needs no trust, and a
candidate lost to `UNKNOWN` only weakens the invariant. A truncated candidate
set or `Limits::max_rounds` exhausted before convergence answers `UNKNOWN`
instead of a partial invariant. The caller runs the symbolic body once per
round (`assume_alive` on the pre-state, `retire_unproved` on the post-state), so
the pipeline does not depend on how the body is evaluated.

The default proof budget is 131,072. The 16,384 of plain `prove` leaves even
`i < n => i + 1 <= n` over two free `u8` words unknown.

## Surface forms of §4.5 (#8152)

Three spellings from the manuscript reach the proof pass by rewriting, so the
solver, the call-site obligations and the erasure that follows all stay the
ones above. `refine_surface.ves` runs on a clone before the refinement gate:

- `T is lo..=hi` becomes `{ v: T | v >= lo && v <= hi }`. A bound is an
  integer literal, possibly negative, or a primitive limit such as `u64::MAX`
  or `i8::MIN`. The form is accepted wherever a type is: parameters, results,
  `let` annotations and `type` aliases (`type Port = u16 is 1..=65535;`).
- `fn f(a: T, b: U) where P, Q` conjoins `P && Q` to the precondition of the
  first parameter passed by value or `inout`. A parameter predicate may name
  every other parameter and a call checks all of them against one snapshot of
  the arguments, so `where a < b` relates two parameters. A function without a
  value parameter, or a generic one, keeps the E1599 answer.
- A refined alias (`type Small = { v: u8 | v < 10 };`) is expanded in the
  erased copy, so a parameter, result or `let` of that type checks and a
  strong update through it (`inout x: Small ~> { v: u8 | v == x +% 1 }`) is
  proved. Aliases of unrefined types still decline with `type-validity`.

- Predicates may name `usize` and `isize` (modelled at 64 bits, the width of
  every natively built target today) and module constants with an integer
  value (`const MAX_LEN: u64 = 4096;`), including as range bounds
  (`n: usize is 1..=MAX_LEN`).
- A struct field may carry a predicate (`struct Cell { a: u8 is 1..=9, b: u8 }`
  or `{ v: u8 | v < 10 }`). The predicate is the struct's invariant: a struct
  literal proves it for each field, and a parameter, `inout` argument or call
  result of the struct type assumes it. Assigning to a field (`c.a = n`, also
  through a path such as `w.p.hi = n`) proves the new value against the
  field's predicate. The prover tracks no declared type for a place, so the
  field is found by its name: a name that several structs share, one of them
  with a predicate, declines. A field passed as an `inout` or `out` argument
  (`step(inout c.a)`) is proved the same way: the value the callee hands back
  satisfies the callee's own postcondition, and that must imply the field's
  predicate.
- An integer literal pattern (`x: u8 is 5`, `i8 is -3`) is the predicate
  `v == 5`. An or-pattern (`u8 is 1 | 3 | 5..=9`) is the disjunction of its
  alternatives' predicates; each alternative is a literal or a range. In
  closure parameters `|` still closes the parameter list, so write the
  refinement on a `let` or a named function there. Boolean, tuple, wildcard
  and constructor patterns stay unsupported: they need the prover to model
  discriminants and tuple components.

`ensures` is not rewritten: `@vesper/verify-source` reads `requires` and
`ensures` from the signature, proves them (the result is `result`, the entry
value `old(x)`) and erases them before the checker runs. Pattern refinements over tuples,
constructors, booleans and `_` are not implemented.

## Index typestate

A struct with index generics (`struct Stats[@slot: u32, @n: u32]`) can appear
on both sides of a strong update:
`inout s: Stats[@slot, @n] ~> Stats[@slot, @(n + 1)]`. `index_typestate.ves`
follows the index state of each local of such a type, one linear term per
index (`7`, `n + 1`):

- a parameter starts in its declared (pre) state, a `let` in the state its
  annotation writes (`let mut s: Stats[@7, @0] = ..`);
- a call to a function of the module passes the local whole. Its generic
  arguments are written (`bump[@7, @0](inout s)`; each a sum of numbers and
  names, such as `@(n + 1)`) or, when every generic of the callee is an index
  binder, read off the states: a binder that stands alone in a pre type takes
  the term of that index (`bump(inout s)`), and one that stays unbound
  declines. The parameter's pre state, with the arguments substituted, must
  equal the local's state, or the argument is E1597; a `~>` parameter then
  replaces the state by its post state;
- terms are sums of names and constants, compared as bags (`n + 1` equals
  `1 + n`).

A callee's body is checked as far as the walk can see it: when its calls move
an `inout` parameter (`self.record(); self.record();`), the parameter must end
in its declared post state (its pre state when it has no `~>`), else E1597 at
the parameter, and a body that may return early (`?`, `return`) is not
followed. A body that moves nothing is a primitive transition and its signature
is what states it: an index is ghost, and the manuscript does not say how it
relates to runtime fields, so nothing ties `@n` to `pkts`. Straight-line code
is followed, plus `if` and `match` (every arm starts from the state before and
all must end in the same state; an absent `else` ends in the state before),
`for` and `while` (the body must end in the state it began in and may not
`break`, `continue`, `?` or `return`; a `while` ends in the state after its
condition). A mention of the local anywhere the walk does not account for (a
`loop` that is not a `while`, a `match` arm that rebinds the local, a closure,
a bare use, a
return), a stateful type written anywhere but a
parameter or a `let` annotation, or an argument that is not a term the walk can
add, leaves the module undecided and it declines as it did before. Once the
walk accepts, every index argument of those types becomes `@0`, each `~>`
becomes its pre type and each such call's generic arguments become `@0`
(written or not), so the ordinary index and mode gates, `run`, `emit` and
`build` see plain types.

Methods are followed too. A method of an `impl` without generics of its own
may declare index binders and `~>` on `self`; `s.record()` on a followed local
checks the receiver against the method's pre state like any argument and moves
it to the post state, with the binders read off the state or written out
(`s.record[@7, @0]()`). The checker's own index lookups do not handle binders
on methods (they are owned by `Type::method`, which the gates do not look up),
so erasure removes a followed type's method binders and their bounds together
with the indices, as it does for the types. A method call on a receiver the
walk does not follow may not write index arguments of such a method.

Ordinary type arguments may sit beside the indices (`struct Tagged[T, @n:
u32]`). Only the index positions are state: erasure turns them into `@0` and
keeps the others, a `~>` update may not change an ordinary argument, and a
call to a function that has ordinary generics too writes its generics in full
(the ordinary ones cannot be read off the states); erasure keeps those and
gives each index binder `@0`. An `impl[T] Tagged[T]` whose generics are all
ordinary is followed like a plain impl. Index binders on an impl itself are not.

## Sharing boundaries and atomic cells (#8148)

`[M-ContendStrip]` (manuscript 4.5) says that at a sharing boundary a
refinement keeps only the consequences that hold under every allowed
replacement of mutable state. The proof pass models it for `Atomic[T]` of an
integer or Boolean.

An `Atomic` cell is a one-element product with one of two labels. An
*exclusive* cell is one no other worker can reach: `Atomic::new(v)` holds `v`,
`store` replaces the content, `load` reads it, `swap` and `fetch_*` return
the old content, and `compare_exchange` stores the new value exactly when the
content equals the expected one. A read-modify-write leaves a fresh value, so
the model does not depend on the operation's overflow rule. A *contended*
cell has unknowable content: every `load` answers a fresh value and no store
teaches anything.

`contend` is `Heap.ForgetMutable`. It replaces the content of every
exclusive cell reachable from a value with a fresh variable and marks the cell
contended. Facts established earlier keep naming the old content, so a fact
survives the boundary exactly when the solver derives it without the cells.
`immutable == 1 && mutable > 0` keeps `immutable == 1 || mutable > 0`; the
`mutable > 0` branch alone does not. A candidate the solver cannot derive is
forgotten, never split syntactically.

The boundaries are:

- `parallel_for(in data, n, body)`: the frame is contended, `body`'s
  parameter preconditions are checked on the contended view, and the frame is
  contended again after the call;
- `Pulse::scope(|| a, || b)` (the standard library's function, matched by its
  resolved name): both closures run under a contended frame, and the closures
  may not return early, use `?` or assign;
- an `in` parameter, whose cells are contended at function entry because the
  caller may share them;
- any call that receives a value holding a cell: only the cells reachable from
  the passed subplace are contended.

A call is modelled only for the function it resolves to. The worker model
applies to the prelude's `parallel_for` and to no function the program
declares, whatever its name and generics. A local binding of the callee's
name shadows a function. A `compare_exchange` whose `Result` is dropped (an
expression statement or `let _ = ..;`) is stepped without building the value;
a used `Result` is the value described under "Values behind the boundary". An
annotated `let _: T = ..;` is a binding like any other: a refined `Result`
type has a predicate over a whole value, which the pass does not model, so it
declines.

Two rules keep a call honest about the cells it lends. Every argument runs
before any precondition is checked, so a lent place is read again after the
last argument: a later argument may have written the cell. A worker's
precondition is checked only where the worker's index is below the count, so
a body that needs `j < 10` accepts `parallel_for(in data, 10, body)`, rejects
a count of 20, and is not checked at all for a count of zero.

A package reaches the prover as a merged module, so the prover reads the
merged encoding: the `..base` slot of a struct literal is `none()` when
absent and a field expression's receiver pass is 0 when the source spelled
none. `Pulse::scope` is matched by name before any function lookup, because
a package that depends on `@vesper-std/core` carries the declaration too.

### Values behind the boundary (#8148)

More values give the boundary something to reach through.

- `Result[T, E]` of two scalars is a three-element product: whether it is `Ok`,
  the `Ok` payload, the `Err` payload. The side not held keeps a placeholder
  that a written type settles to a fresh value, as `None` does for `Option`.
  `Ok(e)` and `Err(e)` build one, and a `match` with one arm for each variant
  runs the `Ok` arm where the tag holds and the `Err` arm where it does not;
  each arm binds its payload. A payload may carry a refinement: it is proved
  where the side is built and returned, and assumed for a value from outside,
  under the side's tag (the `Ok` predicate where the value is `Ok`, the `Err`
  predicate where it is not). Such a `Result` may not be `inout`.
- `e?` on a `Result` or an `Option`, in a function that returns one, splits the
  path on the tag. Where the operand fails, the function returns the failure
  (`Err` with the operand's `Err` payload, or `None`), which owes the function's
  postconditions and the predicate of its own `Err` payload under that path's
  reach. Where it holds a value, the body continues with that payload, which
  keeps the predicate its producer proved.
- The `Result` of `compare_exchange` is a `Result[T, T]` whose tag is the
  exchange's hit and whose two payloads both hold the content the cell had
  before the call. On an exclusive cell the hit is decided by the content and
  the expected value, so an exchange that is certain to hit leaves the `Err`
  arm unreachable. On a contended cell the tag and the content are fresh
  values.
- `Box[T]` is a one-element product with its own label, built by `Box::new(e)`
  and read by `match b { Box(x) => .. }`, which binds the payload. A box is a
  heap block, so `contend` reaches the cells behind it exactly as it reaches a
  cell in a field: a call that receives the box contends the payload. Assigning
  a box rebuilds the product, and every earlier snapshot keeps the old payload,
  which is the strong update of the payload at the owner's place. Unpacking a
  box whose payload holds a cell that no worker can reach yet depends on who
  owns the box. A box a `let` introduced is owned, so `Box(x)` moves the
  payload out: `x` is its only owner and nothing is written back. A box
  behind a parameter, or a field of one, is borrowed: `x` is an `in` borrow
  of the payload and the place is frozen while the arm runs (writing it is
  `E0301`, as the manuscript's borrowed matching says), so a store through
  `x` is a store to the box's cell, and the payload `x` ends with becomes the
  payload of the place at the end of the arm. Inside that arm the box is not
  unpacked again and is not passed to a call, since either could write the
  payload that `x` stands for; those programs are undecided. A box whose owner is not known
  (a name a pattern bound, a place with a computed index) leaves the program
  undecided. A cell that a boundary has contended is unpacked freely.

- A user enum with two to eight variants is a product: one selector for each
  variant but the last, then one slot for each field of each variant, in
  order. The value is the first variant whose selector holds, or the last when
  none does, so every assignment of the selectors is exactly one variant. The
  variants not held keep placeholders that a written type settles to fresh
  values. A variant may be a unit, hold several fields, or name its fields;
  the enum may be generic over types; a field may be a scalar or a value the
  prover already models as a product (an option, a result, another enum, a
  struct). `Variant(e, ..)`, `Variant { f: e, .. }` and a unit variant build
  one. A `match` names each variant once and may end with `_`; the arm of a
  variant runs where the value holds it and binds its fields, by position or
  by name, and the places the arms change join by those conditions. A guarded
  arm (`V if c => ..`) leaves the match undecided, because a failing guard
  falls through to the later arms; so does a payload that holds a cell the
  program still owns, since the binding would be a copy. An enum nests in
  enums to three levels. A field that is a cell or a box, an enum that
  contains itself, a row generic or more than eight variants or sixteen fields
  leave the program undecided. Matching an enum `inout` is undecided too.
- A refinement under one of these values is proved where the value is built
  and assumed where it comes from outside, exactly as for `Result`. A field
  of an enum variant may be a scalar with a predicate: the construction owes
  it, and a value from outside is assumed to satisfy it under that variant's
  selector alone, so the other variants say nothing about it. The payload of
  a `Box` may carry a predicate in the same way, and so may a struct field of
  type `Option`, `Result` or `Box`: a struct literal and an assignment to the
  field owe the predicate, and a parameter or a call result is assumed to
  hold it. A struct may hold such a sum as a field.

Not covered: pointer fields, linear payloads, a refined `Option` or `Result`
as the field of an enum variant, a predicate that an enum reaches only through
its generic argument, a refined sum under `inout`, and `into_inner`.

## Self-hosted diagnostics

The portable `@vesper/check-diagnostics` package has no process capability.
It verifies a finite fragment by enumerating every possible input to a
single-byte or Boolean parameter, with work and depth limits. It can
also check scalar destinations, literal element writes and fixed selectors.
It passes the erased program to ordinary type and ownership checks only
after verifying the contracts. It declines unsupported inputs with
`source-contracts`. The usual `post-checks` response means the core checks
completed cleanly and subsequent checks still have to run.

See [the source tests](../../tests/source_contracts.rs) and
[the integer join regression](integer-fact-join497-integration.md).
