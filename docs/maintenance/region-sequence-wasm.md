# RegionSeq Wasm execution matrix

The expanded matrix passed all 60 component builds, invocations and width
controls. All 30 pairs matched byte for byte. See the [qualification
record](region-sequence-qualification.md) for the updated compiler hashes.
The table and hashes below preserve the initial run for comparison.

On 2026-12-16 all 52 standalone Wasm component builds and invocations passed.
For each of 13 inputs and two memory widths, `cmp` found byte-identical output
from stages A and B. That comparison concerns the emitted test components.
The two compiler binaries themselves have different hashes.

## Artifact identity

The compiler inputs came from the fixed-point gate's
`vesper-stage2-gate-2669957-fixed-point-0` directory. They were copied before
test cleanup. The local evidence directory is `target/region-tmp/wasm-evidence`.
The table records SHA-256 values. The precompiled files are local trusted
artifacts for this host. Rebuild them from the corresponding Wasm binaries.

| Artifact | SHA-256 |
| --- | --- |
| Stage A, `stage2_a.wasm` | `63927cec29a2848d7479a21bfcc52ddb41f8bc1635f6fd2ad9a89415c5fc8df3` |
| Stage B, `stage2_b.wasm` | `da22bf4c967bd89ef88d0e92d346065f9732a6fa5937e033a0be212d83cfcfb7` |
| `stage2_a.cwasm` | `8ab64f586a7a406f0e3a88fda4e65ddb1cef8ec415115c56ed2161894ad78265` |
| `stage2_b.cwasm` | `92dbf8793f9e5fd1144aaf2d21bac0fd58308de62f52f679da7326e313a3539a` |
| Wasmtime 51.0.1, Linux x86-64 | `a29b54a6ab83f5d70d85af3f1315135ca573955a63e8b3296cd6ca8b374b6890` |

## Commands

Use the evidence directory as the working directory. Replace `<stage>` with
`a` or `b`, `<case>` with an input name below, `<repo>` with the absolute
checkout path and `<width>` with 32 or 64. Wasmtime used default optimization
settings. The 16 GiB reservation applies to the compiler. Only the second
build command requests an output with a 64-bit heap.

```text
wasmtime compile -O memory-reservation=17179869184 stage2_<stage>.wasm -o stage2_<stage>.cwasm
wasmtime run -O memory-reservation=17179869184 --allow-precompiled --dir .::/out --dir <repo>::/repo stage2_<stage>.cwasm /out/<case> /out/<case>-<stage>-32.wasm
wasmtime run -O memory-reservation=17179869184 --allow-precompiled --env VESPER_STAGE2_HEAP_PAGES=262144 --dir .::/out --dir <repo>::/repo stage2_<stage>.cwasm /out/<case> /out/<case>-<stage>-64.wasm
sha256sum <case>-<stage>-<width>.wasm
cmp <case>-a-<width>.wasm <case>-b-<width>.wasm
```

Use the first invocation for ordinary cases. Use the second for **physical**
on both stages and widths. This injects a 128 MiB linear memory ceiling.

```text
wasmtime run --invoke 'main()' <case>-<stage>-<width>.wasm
wasmtime run -W max-memory-size=134217728 --invoke 'main()' physical-<stage>-<width>.wasm
```

For the width control, repeat the appropriate invocation with
`-W memory64=n` after `run`. All 26 narrow components returned their original
values. All 26 wide components exited 1 with the expected diagnostic
`memory64 must be enabled for 64-bit memories`. These deliberate validation
failures are separate from the execution matrix.

## Expected observations and limitations

Usage is the logical byte charge reported by `r.used()`. Intermediate values
below follow from the operations. Only the scalar result is observed directly
in each case.

| Case | Charge and result |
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

The physical case requests 536,870,912 u16 elements in total. Their logical
1 GiB fits the region exactly. Wasm stores each in an eight-byte cell, so
the data alone need 4 GiB before headers. A wasm32 heap cannot fit that
range. The memory64 variant has enough address space but runs with the
injected ceiling. Neither run tests successful multi-GiB provisioning or
real system-wide exhaustion. The rollback checks cover the values read and
subsequent operations in the fixtures. They do not directly inspect hidden
metadata or prove every allocator failure path. This matrix exercises the
standalone Wasm backend only.

## Execution results

Build and run columns are process exit statuses. A build also had to produce
a new, hashable component. Each result matched its expected observation.
No cases were skipped and no fallback was used.

| Case | Compiler | Heap bits | Build | Run | Result |
| --- | --- | ---: | ---: | ---: | ---: |
| align | A | 32 | 0 | 0 | 16 |
| align | A | 64 | 0 | 0 | 16 |
| align | B | 32 | 0 | 0 | 16 |
| align | B | 64 | 0 | 0 | 16 |
| big | A | 32 | 0 | 0 | 32 |
| big | A | 64 | 0 | 0 | 32 |
| big | B | 32 | 0 | 0 | 32 |
| big | B | 64 | 0 | 0 | 32 |
| helper | A | 32 | 0 | 0 | 32 |
| helper | A | 64 | 0 | 0 | 32 |
| helper | B | 32 | 0 | 0 | 32 |
| helper | B | 64 | 0 | 0 | 32 |
| interleaved | A | 32 | 0 | 0 | 84 |
| interleaved | A | 64 | 0 | 0 | 84 |
| interleaved | B | 32 | 0 | 0 | 84 |
| interleaved | B | 64 | 0 | 0 | 84 |
| many | A | 32 | 0 | 0 | 4351 |
| many | A | 64 | 0 | 0 | 4351 |
| many | B | 32 | 0 | 0 | 4351 |
| many | B | 64 | 0 | 0 | 4351 |
| pair | A | 32 | 0 | 0 | 52 |
| pair | A | 64 | 0 | 0 | 52 |
| pair | B | 32 | 0 | 0 | 52 |
| pair | B | 64 | 0 | 0 | 52 |
| physical | A | 32 | 0 | 0 | 27 |
| physical | A | 64 | 0 | 0 | 27 |
| physical | B | 32 | 0 | 0 | 27 |
| physical | B | 64 | 0 | 0 | 27 |
| probe | A | 32 | 0 | 0 | 32 |
| probe | A | 64 | 0 | 0 | 32 |
| probe | B | 32 | 0 | 0 | 32 |
| probe | B | 64 | 0 | 0 | 32 |
| records | A | 32 | 0 | 0 | 1048576 |
| records | A | 64 | 0 | 0 | 1048576 |
| records | B | 32 | 0 | 0 | 1048576 |
| records | B | 64 | 0 | 0 | 1048576 |
| rollback | A | 32 | 0 | 0 | 31 |
| rollback | A | 64 | 0 | 0 | 31 |
| rollback | B | 32 | 0 | 0 | 31 |
| rollback | B | 64 | 0 | 0 | 31 |
| slice | A | 32 | 0 | 0 | 50 |
| slice | A | 64 | 0 | 0 | 50 |
| slice | B | 32 | 0 | 0 | 50 |
| slice | B | 64 | 0 | 0 | 50 |
| unit | A | 32 | 0 | 0 | 1 |
| unit | A | 64 | 0 | 0 | 1 |
| unit | B | 32 | 0 | 0 | 1 |
| unit | B | 64 | 0 | 0 | 1 |
| zoverflow | A | 32 | 0 | 0 | 1 |
| zoverflow | A | 64 | 0 | 0 | 1 |
| zoverflow | B | 32 | 0 | 0 | 1 |
| zoverflow | B | 64 | 0 | 0 | 1 |

## Emitted component hashes

Each SHA-256 applies to both stage outputs for that input and width.

| Case | Heap bits | SHA-256 |
| --- | ---: | --- |
| align | 32 | `ec2a55c25eb6e273505dc71012b7d4e95f4afc33edc8cb35d3d985b6b39b9e5b` |
| align | 64 | `6fad7efd22de0292c103e81b1fe8dd9d0c8a2994e1b89aee6289f874d98e09ce` |
| big | 32 | `3186173266c4987b292d9b4040d38f7488dec47157dc26b4274f227d4e44f524` |
| big | 64 | `1b55246dc7d2c3600f7419195e8700249b5672c7b4bdb4cd45a96ffa0bebb1fc` |
| helper | 32 | `cc022fe5488a4fb01fc572bbbdcf6e54a38b9c1536b165b48987aecfe4e5b9d8` |
| helper | 64 | `0a13b5922f4a6f84d5fbef85d22618123e2e93c6e8839c6d685bd016ffa5fbe3` |
| interleaved | 32 | `29ecc0c5e5bd713b6d54fe463b4bfdabca3329c6ce267b7985ccd48ee9db896e` |
| interleaved | 64 | `dcfefaca6cc320767355b29e864cd152c1fa38d25662a1a8e83034ee16287b34` |
| many | 32 | `1972da6beef52c4f5935f3337b9cbbecfe228113eab72b19169c0bca2a51c7af` |
| many | 64 | `7416d69ba9a5f7f0c43b745c237d0e4591fff4ee8d5538031bc3ec347f60f818` |
| pair | 32 | `f8fd701f8e2bd53a58fecd7d2f4b1cb33554b95cb9ec93f6ca0077a121df44b4` |
| pair | 64 | `28ae59dcb735b44526b15bb7e5102a7f482ad7ccc604975abd9e3eab4e38e4fb` |
| physical | 32 | `77e563da171b249ae298ba0247f95106379bc34e481994077da57260df6e4b8c` |
| physical | 64 | `01ae352c5bf51fca314e14f3ff3d7d60f6056e87fcf090e575227b4bdc026d01` |
| probe | 32 | `4d4466129f2d273106d39ee7795137ac123a56365684a19d6ecd1da272ebd102` |
| probe | 64 | `14c992243767f1d37a3486696256a687b1dcbcf603ddd606d347bc33149d0148` |
| records | 32 | `045fb6ac5cc9af3fc648f7fa495d1c4e178c596189000a7e1a8b7f2fca16a4df` |
| records | 64 | `d125f8b93d387e4a6f9013658e9ce054e9292b914822834d131c195c8d99453a` |
| rollback | 32 | `113876f066f658cda4b5d1859b88ef520b5412f399d858100d2d1d9a8b64d962` |
| rollback | 64 | `20bfa4f4193bcc4f65d3a95d989b1b36e0539f8b357320600882e92928b7131a` |
| slice | 32 | `8baab62968b0e047ae0286f7ce96f85e01458115de4b184c8b3451b8eace631e` |
| slice | 64 | `391474283516938c0f03714a713e7620d73d4e881923cf62e38a1c7e78cb9119` |
| unit | 32 | `d59142e2bbd4f20d42f026d2d71484e2759e640dc1f38c070cd90ce63865022c` |
| unit | 64 | `f9931805f78506624a02491f6f5c713ef1e311607ec04e801c1948543da92de8` |
| zoverflow | 32 | `ab69ed5a5f9c05f890665e31e547032e95ab5c41762b55c8fa824a57fd10f9cd` |
| zoverflow | 64 | `ef4a7773816618b39f192fb0dea4e103a5758b98f847cff4bb9b142c961f4e96` |

## Reproduction inputs

Run `aspect ci test-region-sequence -- stage2_a.wasm stage2_b.wasm`
with Wasmtime on PATH or set WASMTIME_BIN to its absolute path. The task
also covers mixed indexed storage and direct recursion, added after the
original 52 executions.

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
