# RegionSeq Wasm execution matrix

`aspect ci test-region-sequence` builds each region-sequence program below
with two self-hosted compiler stages and runs it under the standalone Wasm
backend:

```sh
aspect ci test-region-sequence -- stage2_a.wasm stage2_b.wasm
```

Put Wasmtime on `PATH` or set `WASMTIME_BIN` to its absolute path. The task
reads this file: it takes the first `toml` block as the package manifest and,
for each `###` section below, the first `vesper` block as that program's
`src/lib.ves`. Every `###` heading must name a program the task expects, so
add a heading here only together with its expected result in
`.aspect/region-sequence.axl`.

For each program, each stage and each memory width (wasm32 and memory64),
the task builds a component, runs `main()`, and checks the result against the
table below. It then checks that both stages emitted byte-identical
components. As a width control it runs each component again with
`-W memory64=n`: a wasm32 component must return the same value, and a
memory64 component must fail with
`memory64 must be enabled for 64-bit memories`. The `physical` program runs
with a 128 MiB linear memory ceiling.

## Expected results

Usage is the logical byte charge reported by `r.used()`. Only the scalar
result is observed directly.

| Program | Charge and result |
| --- | --- |
| align | One u8 byte, seven padding bytes and eight u64 bytes give 16. |
| big | One u8 byte, fifteen padding bytes and sixteen u128 bytes give 32. |
| helper | The branded helper grows the u32 buffer from 4 to 8 bytes. Adding 24 read back gives 32. |
| interleaved | Two 16-byte reservations followed by a fresh 32-byte range retain 64 bytes. Reading 9 and 11 through the sequence and the other live view gives 84. |
| many | 4,096 one-byte exact increments at the tip consume 4,096. The last byte is 255, giving 4,351. |
| mixed | The 90-byte budget includes two tables and replacement storage. A table read and the first byte bring the result to 135. |
| recursive | Eight u32 pushes charge 32 bytes. The returned length and first element bring the result to 48. |
| pair | Two 16-byte records consume 32. Adding the first record's y field gives 52. |
| physical | A failed reservation leaves the first u16 intact. A subsequent push grows the logical charge to 4. Adding 23 gives 27. |
| probe | Five u32 pushes use capacities 1, 2, 4, 4 and 8, ending at 32 bytes. |
| records | One byte remains available after 1,048,576 allocations. The next record is refused and usage remains 1,048,576. |
| rollback | Length plus u64 maximum overflows. The next push succeeds and 8 bytes plus 23 gives 31. |
| slice | Two u32 buffers cost 8 bytes. A shared slice read after extending yields 42, giving 50. |
| unit | Maximum u32 capacity for Unit costs zero payload bytes. The first push yields length 1. |
| zoverflow | One existing Unit plus u32 maximum exceeds the count bound. The rejected reserve leaves charge zero and length 1. |

## Limitations

The `physical` program requests 536,870,912 u16 elements in total. Their
logical 1 GiB fits the region exactly, but Wasm stores each in an eight-byte
cell, so the data alone need 4 GiB. A wasm32 heap cannot fit that range, and
the memory64 run has the injected ceiling. Neither run tests successful
multi-GiB provisioning or real system-wide exhaustion. The rollback checks
cover the values read and the operations that follow; they do not inspect
hidden metadata or prove every allocator failure path. The matrix exercises
the standalone Wasm backend only.

The native compiler accepts only the region-sequence layouts and control flow
it can lower. For example, repeated construction needs a local receiver whose
uses cannot carry the descriptor across a loop edge.

## Programs

Each fixture is a separate package. Put its source below in
`<case>/src/lib.ves` and use the following `<case>/Loom.toml`, with
`<name>` equal to the case name except for `probe`, which uses `tip`.

```toml
[package]
name = "@vesper-test/<name>"
version = "0.1.0"
edition = "2026"
```

### align

```vesper
fn main() -> u64 {
    region r(cap = 16) {
        let mut a = r.seq[u8]();
        a.push(42u8);
        let mut b = r.seq[u64]();
        b.push(16u64);
        r.used()
    }
}
```

### big

```vesper
fn main() -> u64 {
    region r(cap = 32) {
        let mut a = r.seq[u8]();
        a.push(42u8);
        let mut b = r.seq[u128]();
        b.push(1u128);
        r.used()
    }
}
```

### helper

```vesper
fn add[r: Region](inout work: RegionSeq[r, u32]) -> bool eff [r: Region] {
    if work.try_reserve_exact(1) { work.push(24u32); true } else { false }
}
fn main() -> u64 {
    region r(cap = 12) {
        let mut a = r.seq[u32]();
        a.push(42u32);
        let ok = add[r: Region](inout a);
        r.used() +% (a.try_get(1).unwrap_or(0u32) :> u64)
    }
}
```

### interleaved

```vesper
fn main() -> u64 {
    region r(cap = 64) {
        let mut a = r.seq[u32]();
        a.reserve(4);
        a.push(9u32);
        let mut b = r.seq[u32]();
        b.reserve_exact(4);
        b.push(11u32);
        let v = b.as_slice();
        a.reserve(4);
        r.used() +% (a.try_get(0).unwrap_or(0u32) :> u64) +% (v.try_get(0).unwrap_or(0u32) :> u64)
    }
}
```

### many

```vesper
fn main() -> u64 {
    region r(cap = 4096) {
        let mut a = r.seq[u8]();
        for i in 0..4096u64 {
            a.reserve_exact(1);
            a.push(i as% u8);
        }
        r.used() +% (a.try_get(4095).unwrap_or(0u8) :> u64)
    }
}
```

### pair

```vesper
copy struct Pair { x: u32, y: u64 }
fn main() -> u64 {
    region r(cap = 32) {
        let mut a = r.seq[Pair]();
        a.push(Pair { x: 12u32, y: 20u64 });
        a.push(Pair { x: 1u32, y: 2u64 });
        match a.try_get(0) { Some(p) => p.y +% r.used(), None => 0u64 }
    }
}
```

### physical

```vesper
fn main() -> u64 {
    region r(cap = 1073741824) {
        let mut a = r.seq[u16]();
        a.push(23u16);
        if a.try_reserve_exact(536870911) { 0u64 } else {
            a.push(42u16);
            r.used() +% (a.try_get(0).unwrap_or(0u16) :> u64)
        }
    }
}
```

### probe

```vesper
fn main() -> u64 {
    region r(cap = 32) {
        let mut a = r.seq[u32]();
        a.push(10u32);
        a.push(20u32);
        a.push(30u32);
        a.push(40u32);
        a.push(50u32);
        r.used()
    }
}
```

### records

```vesper
fn main() -> u64 {
    region r(cap = 1048577) {
        for i in 0..1048576u64 {
            let mut a = r.seq[u8]();
            a.push(i as% u8);
        }
        let mut b = r.seq[u8]();
        if b.try_reserve_exact(1) { 0u64 } else { r.used() }
    }
}
```

### rollback

```vesper
fn main() -> u64 {
    region r(cap = 8) {
        let mut a = r.seq[u32]();
        a.push(23u32);
        if a.try_reserve_exact(18446744073709551615u64) { 0u64 } else {
            a.push(42u32);
            r.used() +% (a.try_get(0).unwrap_or(0u32) :> u64)
        }
    }
}
```

### slice

```vesper
fn read(in a: Slice[u32]) -> u64 { a.try_get(0).unwrap_or(0u32) :> u64 }
fn main() -> u64 {
    region r(cap = 24) {
        let mut a = r.seq[u32]();
        a.push(42u32);
        let mut b = r.seq[u32]();
        b.extend_from_slice(in a.as_slice());
        r.used() +% read(in b)
    }
}
```

### unit

```vesper
fn main() -> u64 {
    region r(cap = 1) {
        let mut a = r.seq[Unit]();
        a.reserve_exact(4294967295);
        a.push(());
        r.used() +% a.len()
    }
}
```

### mixed

```vesper
fn main() -> u64 {
    region r(cap = 90) {
        let mut a = r.seq[u8]();
        a.push(5u8);
        let items = r.slice(1u64, 2u64);
        let slots = r.slots(40u64, 3u64);
        r.set(items, r.get(slots));
        a.push(6u8);
        r.used() +% r.get(r.at(items, 0u64)) +% (a.try_get(0).unwrap_or(0u8) :> u64)
    }
}
```

### recursive

```vesper
fn fill[r: Region](inout work: RegionSeq[r, u32], n: u32) -> u64 eff [r: Region] {
    if n == 0u32 { return work.len(); }
    work.push(n);
    fill[r: Region](inout work, n -% 1u32)
}
fn main() -> u64 {
    region r(cap = 32) {
        let mut a = r.seq[u32]();
        let count = fill[r: Region](inout a, 8u32);
        r.used() +% count +% (a.try_get(0).unwrap_or(0u32) :> u64)
    }
}
```

### zoverflow

```vesper
fn main() -> u64 {
    region r(cap = 1) {
        let mut a = r.seq[Unit]();
        a.push(());
        if a.try_reserve_exact(4294967295) { 0u64 } else { r.used() +% a.len() }
    }
}
```
