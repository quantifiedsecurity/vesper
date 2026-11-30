# Linear ownership

## Require a decision at scope exit

A `linear struct` cannot drop implicitly when a block returns. Below, `main` opens a `Ticket` and exits with `0` while `t` is still live, triggering `E0302`. Unpack the linear binding with `let Ticket { seat } = t;` and return `seat`, then select Run to observe `3`.

~~~vesper E0302
linear struct Ticket {
    seat: u64
}
fn main() -> u64 {
    let t = Ticket {
        seat: 3
    };
    0
}
~~~

~~~vesper
linear struct Ticket {
    seat: u64
}

fn main() -> u64 {
    let t = Ticket {
        seat: 3
    };
    let Ticket {
        seat
    } = t;
    seat
}
~~~

## Finish on both paths

Every control-flow branch must agree on discharging a linear obligation. When `attended` is true, `ticket.redeem()` takes `sink self` and consumes `ticket`, but the `else` branch leaves `ticket` live (`E0309`). Destructure `let Ticket { seat } = ticket;` before returning `0` in `else`, then run with `true` (`3`) and `false` (`0`).

~~~vesper
linear struct Ticket {
    seat: u64
}
impl Ticket {
    fn redeem(sink self) -> u64 {
        let Ticket {
            seat
        }
        = self;
        seat
    }
}

fn finish(sink ticket: Ticket, attended: bool) -> u64 {
    if attended {
        ticket.redeem()
    } else {
        let Ticket {
            seat
        }
        = ticket;
        0
    }
}
fn main() -> u64 {
    finish(
        Ticket {
            seat: 3
        },
        true
    )
}
~~~

~~~vesper E0309
linear struct Ticket {
    seat: u64
}
impl Ticket {
    fn redeem(sink self) -> u64 {
        let Ticket {
            seat
        }
        = self;
        seat
    }
}

fn finish(sink ticket: Ticket, attended: bool) -> u64 {
    if attended {
        ticket.redeem()
    } else {
        0
    }
}
fn main() -> u64 {
    finish(
        Ticket {
            seat: 3
        },
        true
    )
}
~~~

# Field projections

## Limit a helper to one field

A projected parameter `inout room.{used}: Room` restricts exclusive write access to `used` without lifetime annotations. Because `room.seats` lies outside `{used}`, `main` can pass `inout room` and `in room.seats` in the same call. Select Run to verify that `room.used` updates to `8`.

~~~vesper
copy struct Room {
    seats: u64,
    used: u64
}
fn fill(inout room.{used}: Room, in limit: u64) {
    room.used = limit;
}
fn main() -> u64 {
    let mut room = Room {
        seats: 8,
        used: 2
    };
    fill(inout room, in room.seats);
    room.used
}
~~~

## Find a conflicting loan

`transfer` borrows `room.{used}` exclusively through its first parameter, and the call also passes `inout room.used` as the second argument. Hover over the highlighted argument to inspect `E0301` and the earlier overlapping loan on `room`. Change the second argument to `inout room.seats` so the two mutable projections are disjoint, then run the program.

~~~vesper E0301
copy struct Room {
    seats: u64,
    used: u64,
}

fn transfer(inout room.{used}: Room, inout other: u64) {
    room.used = other;
    other = 0;
}

fn main() -> u64 {
    let mut room = Room {
        seats: 8,
        used: 2
    };
    transfer(inout room, inout room.used);
    room.used
}
~~~

~~~vesper
copy struct Room {
    seats: u64,
    used: u64,
}

fn transfer(inout room.{used}: Room, inout other: u64) {
    room.used = other;
    other = 0;
}

fn main() -> u64 {
    let mut room = Room {
        seats: 8,
        used: 2
    };
    transfer(inout room, inout room.seats);
    room.used
}
~~~

# Test sugar

## Isolate one failing row

Parameterized test rows declared with `// @case` (or `@case(...)` attributes) expand into individually addressable test cases sharing one body. Run `test_reserve::over` to see the failing row: `reserve(3, 2)` clamps to `2` free seats, whereas the row expects `3`. Change `over(3, 2, 3)` to `over(3, 2, 2)`, re-run, and switch the selector to `test_reserve::exact` to verify the sibling case.

~~~vesper
fn reserve(wanted: u64, free: u64) -> u64 {
    if wanted > free {
        free
    } else {
        wanted
    }
}
test {
    // @case over(3, 2, 3)
    // @case exact(2, 2, 2)
    fn test_reserve(wanted: u64, free: u64, expected: u64) -> bool {
        reserve(wanted, free) == expected
    }
}
~~~

# Lexical effects

## Pass an effect to the caller

Checked integer addition `+` performs `Fail[ArithOverflow]` whenever overflow is not statically ruled out. Calling `next(n)` inside `advance` without handling or declaring that effect triggers `E0401`. Add `eff [Fail[ArithOverflow]]` after `-> i64` on `advance` and select Check.

~~~vesper E0401
fn next(n: i64) -> i64 eff [Fail[ArithOverflow]] {
    n + 1
}

fn advance(n: i64) -> i64 {
    next(n)
}
~~~

~~~vesper
fn next(n: i64) -> i64 eff [Fail[ArithOverflow]] {
    n + 1
}

fn advance(n: i64) -> i64 eff [Fail[ArithOverflow]] {
    next(n)
}
~~~

## Exercise the failure path

Incrementing `MAX_I64` overflows a signed 64-bit integer. Right now `main` calls `next(MAX_I64)` without a handler (`E0401`). Wrap the call in `handle Fail[ArithOverflow] in { next(MAX_I64) } with { return value => value, raise(error, _) => 0, }` so `main` discharges the effect and returns `0` on overflow.

~~~vesper E0401
fn next(n: i64) -> i64 eff [Fail[ArithOverflow]] {
    n + 1
}

const MAX_I64: i64 = 9223372036854775807;

fn main() -> i64 {
    next(MAX_I64)
}
~~~

~~~vesper
fn next(n: i64) -> i64 eff [Fail[ArithOverflow]] {
    n + 1
}

const MAX_I64: i64 = 9223372036854775807;

fn main() -> i64 {
    handle Fail[ArithOverflow] in {
        next(MAX_I64)
    } with {
        return value => value,
        raise(error, _) => 0,
    }
}
~~~

## Use the resumed result

Deadline logic written against wall-clock syscalls is hard to test deterministically. Declaring `linear effect Clock` lets `expired` call `Clock::now()` with ordinary function syntax while tests inject a stateful one-shot handler.

In the `now(tick, resume)` clause, `resume` takes the value returned to `Clock::now()` followed by the updated handler state for subsequent operations. Starting at `tick = 99` yields `99` on the first call and `100` on the second. Change `tick = 99` to `tick = 98` and run the test to watch the post-deadline check fail.

~~~vesper
linear effect Clock {
    fn now() -> i64;
}

fn expired(deadline: i64) -> bool eff [Clock] {
    Clock::now() >= deadline
}

test {
    fn test_crosses_deadline() -> bool {
        handle Clock state tick = 99 in {
            let before = expired(100);
            let after = expired(100);
            !before && after
        } with {
            return (crossed, _) => crossed,
            now(tick, resume) => resume(tick, wrapping_add(tick, 1)),
        }
    }
}
~~~

The same colorless call model extends to suspending I/O and concurrency: Pulse schedules fibers across worker threads inside lexical nurseries where child work joins before borrowed stack places expire.

<!-- figure:pulse-guide -->

## Prove a divisor is nonzero

Flow-sensitive range analysis tracks numeric facts established by dominating conditions. Because `84 / n` executes only inside `if n > 0`, the checker proves `n != 0` and elides `Fail[RuntimeError]` from `divide`'s signature. Replace the `if` expression with `84 / n` directly to see `E0401` demand `Fail[RuntimeError]`.

~~~vesper
fn divide(n: u64) -> u64 {
    if n > 0 { 84 / n } else { 0 }
}

fn main() -> u64 {
    divide(2)
}
~~~

# Allocation contracts

## Allocate in a lexical region

`region scratch(1024) { ... }` opens a bounded bump arena whose handles carry `scratch`'s lexical brand. Returning `value` directly tries to smuggle a region-allocated box past scope exit, raising `E0791`. Read the integer inside the region with `scratch.get(value)` so only the `copy` `i64` escapes, then run to see `42`.

~~~vesper E0791
fn main() -> i64 {
    let result = region scratch(1024) {
        let value = scratch.box(42);
        value
    };
    result
}
~~~

~~~vesper
fn main() -> i64 {
    let result = region scratch(1024) {
        let value = scratch.box(42);
        scratch.get(value)
    };
    result
}
~~~

## Carry an existing allocation forward

Marking a function `@fip` (functional-but-in-place) verifies that every heap constructor pairs with a matching deallocated input token so zero fresh heap allocations occur at runtime. Allocating `Box::new(41)` while `b` is still live fails with `E0804`. Destructure `b` via `match b { Box(value) => Box::new(wrapping_add(value, 1)), }` to recycle its storage slot in place.

~~~vesper E0804
@fip fn replace(sink b: Box[i64]) -> Box[i64] {
    Box::new(41)
}
~~~

~~~vesper
@fip fn replace(sink b: Box[i64]) -> Box[i64] {
    match b {
        Box(value) => Box::new(wrapping_add(value, 1)),
    }
}
~~~

## Group hot fields into tiles

`tiled(16) struct` arranges collections in an Array-of-Structures-of-Arrays (AoSoA) layout: sixteen `hot x` coordinates pack contiguously into one cache-aligned SIMD tile while `cold y` fields live in a separate cold plane. Delete the `hot` or `cold` tier modifier and select Check to inspect the layout diagnostic.

~~~vesper
copy tiled(16) struct Point {
    hot x: i64,
    cold y: i64,
}
~~~

# Capabilities and verification

## Check a masked vector load

Hardware intrinsics and portable SIMD lanes declare target requirements explicitly in `eff [Isa[...]]` rather than relying on unchecked `cfg` branches. Here `Vec::load_masked[u8, 16]` reads up to 16 bytes under `Isa[Baseline128]`, zero-filling trailing lanes past the end of `src`. Delete `eff [Isa[Baseline128]]` to see the missing-capability error.

~~~vesper
fn chunk(src: String, offset: u64) -> Vec[u8, 16] eff [Isa[Baseline128]] {
    Vec::load_masked[u8, 16](src, offset)
}
~~~

## Extract a Lean model

Because second-class `inout` loans end strictly at call return and never alias, Vesper extracts supported mutable functions into pure state-passing Lean 4 definitions without heap separation logic or backward prophecy variables. Select Extract Lean to inspect how `advance` returns the updated `UInt64` directly, then edit the arithmetic and extract again.

~~~vesper
fn advance(inout index: u64, in config: u64) {
    index = wrapping_add(index, config);
}

fn main() -> u64 {
    let mut index: u64 = 1;
    advance(inout index, in 41);
    index
}
~~~

# Define syntax

## Define a new expression form

While `macro` rules expand `name!(...)` calls, a `sugar` declaration teaches the enforester a custom grammar form parsed via import-free `PhraseSkeleton` lookahead. Here `twice $x:expr $body:block` rewrites into hygiene-preserving `wrapping_add($x, $x)`. Select Run to get `42`, select Expand to inspect single-evaluation binding of `$x`, and select Format after editing spacing to see Stylus format custom syntax.

~~~vesper
sugar twice: expr {
    rule (twice $x:expr $body:block) => { wrapping_add($x, $x) }
}

fn main() -> i64 {
    twice 21 {}
}
~~~

## Define your own sugar

`sugar` also supports custom operators with explicit precedence and associativity. Here `plus_wrap` registers `.+` as a left-associative operator at `additive` precedence and lowers it to `wrapping_add($a, $b)`. Change `wrapping_add` to `wrapping_mul`, then use Run and Expand to verify the rewritten expression.

~~~vesper
sugar plus_wrap: infix(`.+`, additive, left) {
    rule ($a:expr .+ $b:expr) => { wrapping_add($a, $b) }
}

fn main() -> i64 {
    41 .+ 1
}
~~~
