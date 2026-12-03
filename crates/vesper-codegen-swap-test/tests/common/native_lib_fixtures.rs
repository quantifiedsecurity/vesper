//! The libraries of plain functions that `@vesper/native-lib` builds
//! byte-identical objects for (tests/self_host_native_lib.rs), shared with
//! the library IR pipeline differential (tests/self_host_library_ir.rs).

/// Libraries of plain scalar functions: arithmetic, branches, loops,
/// floats, narrow integers, direct calls between exports and locals, and
/// `fail_only` functions with their failure records (#2425).
pub const LIBRARIES: &[(&str, &str)] = &[
    (
        "some_bind",
        "pub copy struct E { pk0: u32, pk1: u32, pk2: u32, resource: u32, sync_before: u32, sync_after: u32, access_before: u32, access_after: u32 }
pub copy struct Placement { pk0: u32, pk1: u32, pk2: u32 }
pub struct Pl { buf: ChunkSeq[E] }
fn sync_union(a: u32, b: u32) -> u32 {
    if a == 0 { b } else if b == 0 { a } else { a | b }
}
fn no_access() -> u32 { 0x80000000 }
fn access_union(a: u32, b: u32) -> u32 {
    if a == no_access() { b } else if b == no_access() { a } else { a | b }
}
pub fn merge(inout pl: Pl, resource: u32, at: Placement, sync_before: u32, access_before: u32, sync_after: u32, access_after: u32) -> bool {
    for i in 0..pl.buf.len() {
        match pl.buf.try_get(i) {
            Option::Some(e) => {
                if e.pk0 == at.pk0 && e.pk1 == at.pk1 && e.pk2 == at.pk2 && e.resource == resource {
                    let mut m = e;
                    m.sync_before = sync_union(e.sync_before, sync_before);
                    m.sync_after = sync_union(e.sync_after, sync_after);
                    m.access_before = access_union(e.access_before, access_before);
                    m.access_after = access_union(e.access_after, access_after);
                    pl.buf.try_set(i, m);
                    return true;
                }
            },
            Option::None => (),
        }
    }
    false
}",
    ),
    (
        "generics",
        "fn grow(k: i64) -> i64 { if k > 100 { k } else { grow(wrapping_mul(k, 3)) } }
fn tagged[T: mod copy](x: T, k: i64) -> i64 { let y: T = x; grow(k) }
fn pick[T: mod copy](a: T, b: T, right: bool) -> T { if right { b } else { a } }
pub fn tag_u8(x: u8, k: i64) -> i64 { tagged(x, k) }
pub fn tag_f64(x: f64, k: i64) -> i64 { tagged(x, k) }
pub fn pick_u16(a: u16, b: u16, r: bool) -> u16 { pick(a, b, r) }",
    ),
    (
        "enums",
        "pub fn some_or(x: u64, some: bool, d: u64) -> u64 {
    let o: Option[u64] = if some { Option::Some(x) } else { Option::None };
    match o {
        Option::Some(v) => wrapping_mul(v, 3),
        Option::None => d,
    }
}
pub fn or_zero(x: u64, some: bool) -> u64 {
    let o: Option[u64] = if some { Option::Some(x) } else { Option::None };
    o.unwrap_or(0)
}",
    ),
    (
        // A world with element views (`World::element_views`, from the
        // generic `bump` that nothing instantiates). Their spans reach the
        // small-enum facts, so the sequence functions and the optimized
        // `Option` code beside them still build. `len_plus` also hoists the
        // header of a whole `ChunkSeq` parameter. `first_or` is a fused
        // `try_get` of a copy element: no view, so it keeps its plan.
        "views",
        "fn bump[T](inout s: ChunkSeq[T], i: u64) -> bool {
    match s.try_get_mut(i) {
        Option::Some(x) => true,
        Option::None => false,
    }
}
pub fn len_plus(in s: ChunkSeq[u64], d: u64) -> u64 {
    wrapping_add(s.len(), d)
}
pub fn some_len(in s: ChunkSeq[u64], some: bool) -> u64 {
    let o: Option[u64] = if some { Option::Some(s.len()) } else { Option::None };
    o.unwrap_or(0)
}
pub fn first_or(in s: ChunkSeq[u64], i: u64, d: u64) -> u64 {
    match s.try_get(i) {
        Option::Some(x) => x,
        Option::None => d,
    }
}",
    ),
    (
        "ord",
        "copy struct Key { a: u64, b: u64 }
impl Ord for Key {}
fn lt[T: mod copy + Ord](a: T, b: T) -> bool { match a.cmp(b) { Less => true, _ => false } }
pub fn key_lt(x: u64, y: u64) -> bool { lt(Key { a: x, b: 1 }, Key { a: y, b: 2 }) }",
    ),
    (
        "arith",
        "pub fn add3(a: i64, b: i64, c: i64) -> i64 { wrapping_add(wrapping_add(a, b), c) }
pub fn mix(a: u32, b: u32) -> u32 { (a ^ b) | (a & 7) }",
    ),
    (
        "branches",
        "pub fn sign(x: i16) -> i16 { if x < 0 { -1 } else if x == 0 { 0 } else { 1 } }
pub fn pick(c: bool, x: u8) -> u8 { let mut y: u8 = x; if c { y = x & 15; } y }",
    ),
    (
        "loops",
        "pub fn gcd(a: u64, b: u64) -> u64 {
    let mut x: u64 = a;
    let mut y: u64 = b;
    loop {
        if y == 0 { break; }
        let t: u64 = y;
        y = x % y;
        x = t;
    }
    x
}",
    ),
    (
        "floats",
        "pub fn lerp(a: f64, b: f64, t: f64) -> f64 { a + (b - a) * t }
pub fn half(x: f32) -> f32 { x * 0.5 }",
    ),
    // String literals (#2653): static data, and a `String` result built
    // in the frame's result; `reserve` on a local's storage, as the
    // prelude's `String::with_capacity`.
    (
        "strings",
        "pub fn empty() -> String { \"\" }
pub fn greeting() -> String { \"hello, world\" }
pub fn greeting_len() -> u64 { \"hello, world\".len() }
pub fn byte_of(i: u64) -> u64 eff [Fail[RuntimeError]] { widen_u64(\"abcdefghijk\".byte_at(i)) }
pub fn with_room(n: u64) -> String {
    let mut s = \"\";
    s.reserve(n);
    s
}",
    ),
    (
        "calls",
        "fn square(x: i64) -> i64 { wrapping_mul(x, x) }
pub fn sum_squares(a: i64, b: i64) -> i64 { wrapping_add(square(a), square(b)) }
pub fn quad(x: i64) -> i64 { square(square(x)) }",
    ),
    (
        "fails",
        "fn step(a: u64, b: u64) -> u64 eff [Fail[ArithOverflow]] { a * b + 1 }
pub fn total(a: u64, b: u64) -> u64 eff [Fail[ArithOverflow], Fail[RuntimeError]] { step(a, b) / b }",
    ),
    // 128-bit parameters and results (#1277): each export symbol is a
    // `define_wide_entry` adapter around a local function.
    (
        "wide",
        "pub fn xor128(a: u128, b: u128) -> u128 { a ^ b }
pub fn negate(a: i128) -> i128 { wrapping_sub(0, a) }
pub fn is_zero(a: u128) -> bool { a == 0 }
pub fn mixed(x: u64, a: i128, y: f64) -> f64 { if a < 0 { y } else { y + 1.0 } }
pub fn scaled(a: u128, b: u64) -> u64 eff [Fail[ArithOverflow]] { b * 2 }",
    ),
    // (Checked 128-bit arithmetic has no body plan yet, so a failing
    // function with a wide result stays out.)
    // Cold paths the outliner moves into helpers: an asymmetric slow
    // tail and a loop's early exit.
    (
        "cold",
        "fn slow(x: u64, y: u64, z: u64) -> u64 {
    let mut a: u64 = x;
    let mut acc: u64 = 0;
    for i in 0..8 {
        acc = wrapping_add(acc, wrapping_add(a, y));
        a = wrapping_add(a, i);
        acc = wrapping_add(acc, z);
    }
    acc
}
pub fn dispatch(x: u64, y: u64, z: u64) -> u64 {
    if x < 100 {
        wrapping_add(wrapping_mul(x, 3), y)
    } else {
        let a = slow(x, y, z);
        let b = slow(y, z, x);
        wrapping_add(a, b)
    }
}
pub fn early(n: u64, x: u64, y: u64) -> u64 {
    let mut acc: u64 = 0;
    for i in 0..n {
        if wrapping_add(i, x) > 50 {
            let mut tmp: u64 = 0;
            for j in 0..4 {
                tmp = wrapping_add(tmp, slow(i, j, y));
            }
            return tmp;
        }
        acc = wrapping_add(acc, wrapping_add(i, y));
    }
    acc
}",
    ),
    // Early returns (`Op::Exit`, #2832) of a string result, which the
    // frame returns from its buffer in registers.
    (
        "early_returns",
        "fn label(k: u32) -> Str {
    if k == 0 {
        return \"zero\";
    }
    if k == 1 {
        return \"one\";
    }
    \"many\"
}
pub fn label_len(k: u32) -> u64 { label(k).len() }",
    ),
    // Results built in place (#2843): constructors and calls that
    // `aggregates::plan` builds in the result, through a branch's join,
    // for a register result (`Pair`) and an `sret` one (`Quad`).
    (
        "homes",
        "pub copy struct Pair { a: u64, b: u64 }
pub copy struct Quad { a: u64, b: u64, c: u64, d: u64 }
fn quad_of(x: u64, n: u64) -> Quad {
    if n == 0 { Quad { a: x, b: 1, c: 2, d: wrapping_add(x, 9) } } else { quad_of(x ^ n, wrapping_sub(n, 1)) }
}
pub fn pair(x: u64, n: u64) -> Pair {
    if n == 0 { Pair { a: x, b: wrapping_mul(x, 3) } } else { Pair { a: n, b: x ^ n } }
}
pub fn quad(x: u64, n: u64) -> Quad { quad_of(x, n) }
pub fn checked(a: u64, b: u64) -> Pair eff [Fail[ArithOverflow]] { Pair { a: a + b, b: b } }",
    ),
    // Calls to callees with a register result (#2893): the call's words
    // stored to the caller's result, through a branch's join and for one
    // and two words.
    (
        "register_calls",
        "pub copy struct Pair { a: u64, b: u64 }
pub copy struct One { a: u32 }
fn pair_of(x: u64, n: u64) -> Pair {
    if n == 0 { Pair { a: x, b: 1 } } else { pair_of(x ^ n, wrapping_sub(n, 1)) }
}
fn one_of(x: u32) -> One { One { a: x | 1 } }
pub fn pair(x: u64, n: u64) -> Pair { pair_of(x, n) }
pub fn pick(x: u64, c: bool) -> Pair { if c { pair_of(x, 2) } else { Pair { a: 0, b: x } } }
pub fn one(x: u32) -> One { one_of(x) }",
    ),
    // Small enum results returned as words whose early return builds the
    // value in the result home (#2893), as alloc's `mul_bytes` and
    // beacon's `hex8` do.
    (
        "enum_returns",
        "fn bytes(a: u64, b: u64) -> Option[u64] {
    if a == 0 || b == 0 {
        return Option::Some(0);
    }
    if b > 1000 { Option::None } else { Option::Some(wrapping_mul(a, b)) }
}
fn lanes(x: u64) -> Option[u64] {
    if x & 128 != 0 {
        return Option::None;
    }
    Option::Some(x ^ 48)
}
pub fn total(a: u64, b: u64) -> u64 { bytes(a, b).unwrap_or(7) }
pub fn lane(x: u64) -> u64 { lanes(x).unwrap_or(1) }",
    ),
    // v2 libraries: the runtime entry points next to the functions, and
    // the drop glue of a handle type.
    (
        "v2",
        "// @export abi 3
pub fn add(a: u64, b: u64) -> u64 { wrapping_add(a, b) }",
    ),
    (
        "v2_wide",
        "// @export abi 3
pub fn twice(a: i128) -> i128 { wrapping_add(a, a) }
pub fn keep(x: u32) -> u32 { x }",
    ),
    (
        "v2_handle",
        "// @export abi 3
pub struct Buf { data: ChunkSeq[u8], n: u64 }
pub fn count(inout b: Buf) -> u64 { 7 }",
    ),
    // `Option::unwrap_or` and its siblings at several payload widths
    // (#2841): the method calls the free generic, so ir_inline keeps the
    // method's instances as definitions of their own.
    (
        "options",
        "pub fn u16_or(x: u16, some: bool) -> u16 {
    let o: Option[u16] = if some { Option::Some(x) } else { Option::None };
    o.unwrap_or(7)
}
pub fn u8_or(x: u8, some: bool) -> u64 {
    let o: Option[u8] = if some { Option::Some(x) } else { Option::None };
    widen_u64(o.unwrap_or(0))
}
pub fn u32_some(x: u32, some: bool) -> bool {
    let o: Option[u32] = if some { Option::Some(x) } else { Option::None };
    o.is_some()
}
pub fn i64_or(x: i64, some: bool, d: i64) -> i64 {
    let o: Option[i64] = if some { Option::Some(x) } else { Option::None };
    o.unwrap_or(d)
}
pub fn u32_or(x: u32, some: bool, d: u32) -> u32 {
    let o: Option[u32] = if some { Option::Some(x) } else { Option::None };
    o.unwrap_or(d)
}",
    ),
    // An `Option` passed `in` by value to a definition the inliner keeps
    // (#2841): `Option::unwrap_or` hands its receiver on to the free
    // `unwrap_or` this way when the program's inline budget runs out. A
    // comparison keeps each generic out of the inliner.
    (
        "option_args",
        "fn or_at[T: mod copy](o: Option[T], d: T, k: u64) -> T {
    if k > 3 { d } else { match o { Option::Some(v) => v, Option::None => d } }
}
fn hand_on[T: mod copy](o: Option[T], d: T, k: u64) -> T {
    if k == 0 { d } else { or_at(o, d, k) }
}
pub fn top_u32(x: u32, some: bool, k: u64) -> u32 {
    let o: Option[u32] = if some { Option::Some(x) } else { Option::None };
    hand_on(o, 9, k)
}
pub fn top_u64(x: u64, some: bool, k: u64) -> u64 {
    let o: Option[u64] = if some { Option::Some(x) } else { Option::None };
    hand_on(o, 5, k)
}",
    ),
    (
        "generic_callees",
        "fn inner[T: mod copy](x: T) -> T { x }
fn outer[T: mod copy](x: T, k: i64) -> T { if k > 0 { inner(x) } else { x } }
pub fn chain(x: u64, k: i64) -> u64 { outer(x, k) }
pub fn chain_f64(x: f64, k: i64) -> f64 { outer(x, k) }",
    ),
    (
        "generic_callees",
        "fn inner[T: mod copy](x: T) -> T { x }
fn outer[T: mod copy](x: T, k: i64) -> T { if k > 0 { inner(x) } else { x } }
pub fn chain(x: u64, k: i64) -> u64 { outer(x, k) }
pub fn chain_f64(x: f64, k: i64) -> f64 { outer(x, k) }",
    ),
    (
        "fused",
        "pub fn byte(in s: Slice[u8], i: u64) -> u8 {
    match s.try_get(i) {
        Option::Some(b) => b,
        Option::None => 0,
    }
}
pub fn word(in s: Slice[u64], i: u64) -> u64 {
    match s.try_get(i) {
        Option::None => 5,
        Option::Some(v) => v,
    }
}",
    ),
    // A sequence field of an `in` struct parameter read once at entry
    // (#2873): its handle loaded from the field's offset.
    (
        "field_views",
        "pub struct Bag { width: u64, xs: ChunkSeq[u64] }
fn at(in s: Slice[u64], i: u64) -> u64 {
    match s.try_get(i) {
        Option::Some(v) => v,
        Option::None => 0,
    }
}
pub fn bag_sum(in b: Bag) -> u64 {
    let mut s: u64 = 0;
    let mut j: u64 = 0;
    loop {
        if j >= b.width {
            break;
        }
        s = wrapping_add(s, at(in b.xs.as_slice(), j));
        j = wrapping_add(j, 1);
    }
    s
}",
    ),
    // A generic instance whose receiver is a struct holding a sequence of
    // the type parameter (`Arena::get_or`, #4336): a fused `try_get` of a
    // `mod copy` element is no element view, and the instance loads the
    // sequence's data pointer lazily, as the walk does.
    (
        "generic_get_or",
        "pub struct Store[T] { items: ChunkSeq[T] }
impl [T: mod copy] Store[T] {
    pub fn get_or(in self, i: u64, fallback: T) -> T {
        match self.items.try_get(i) {
            Option::Some(v) => v,
            Option::None => fallback,
        }
    }
}
pub fn probe(x: u64, i: u64) -> u64 {
    let mut s: Store[u64] = Store { items: ChunkSeq::new[u64]() };
    s.items.push(x);
    s.get_or(i, 77)
}
pub fn probe_u8(x: u8, i: u64) -> u8 {
    let mut s: Store[u8] = Store { items: ChunkSeq::new[u8]() };
    s.items.push(x);
    s.get_or(i, 7)
}",
    ),
    // 128-bit division by the word algorithm (#2873), as the prelude's
    // `checked_mul_u128` (highlight, hybrid_parse).
    (
        "wide_divisions",
        "pub fn tenth(x: u128) -> u128 {
    x / 10
}
pub fn signed_rem(x: i128) -> i128 {
    x % 7
}
pub fn product(a: u128, b: u128) -> u64 {
    match checked_mul_u128(a, b) {
        Option::Some(p) => wrapping_u64(p),
        Option::None => 1,
    }
}",
    ),
    // A `Box` world (#2909): a field type that mentions `Box` loads the
    // prelude, and drop elaboration keys each `Return` block's entry with
    // no drop listed, which leaves the graph plain.
    (
        "box_world",
        "struct Holder { b: Box[u64] }
pub fn scaled(a: u64, b: u64) -> u64 { wrapping_mul(a, b) }
pub fn pick(c: bool, a: u64, b: u64) -> u64 {
    if c { a } else { b }
}",
    ),
    // The empty sequence header before anything defined the sequence
    // runtime (#2909): the body defines it there, as the walk's
    // `seq_empty_header` does in a hosted object.
    (
        "empty_seqs",
        "pub fn empty_words() -> ChunkSeq[u64] {
    ChunkSeq::new[u64]()
}",
    ),
];
