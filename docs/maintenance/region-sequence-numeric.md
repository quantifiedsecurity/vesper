# Independent numeric region emitter

On 2026-12-16 the linked x86-64 Linux probe passed with allocation counters
enabled and disabled. It reached the typed `@vesper/cranelift-native` API
through `@vesper/codegen-numeric` directly. No retired Rust shim, JIT hook or
Rust backend was needed. This is a separate code path from the SH7 compiler.
No other target was executed or cross-compiled in this probe.

## Coverage and limits

`define_region_runtime` emits a local `vesper_region_seq_reserve` function.
The caller supplies a live region, a descriptor, an additional count and two
policy bits. The descriptor holds length, capacity, data address, stride and
alignment, each one word. `region_sequence_new` builds it on the stack from
a checked target layout. `region_sequence_reserve` emits the call. The direct
probe builds an extra function using both APIs, then links it to a C caller.
The local names are made global only in the test copy of the object.

The runtime retains the original allocation pointer separately from the
aligned base. The cursor advances by logical bytes, including any padding.
Ordinary word slots align the cursor before use, and release restores its
previous value. On a move, the helper copies only initialized elements.
Existing builder support for allocation, loads, stores and calls suffices for
this test. The historical numeric request hook is absent on this checkout.
The C harness supplies length changes and payload access for the stress
cases. These tests cover emitted reservation and region accounting. They
do not qualify source-level type checking, loans, indexing or cleanup on
every control path. Those need the shipped backend's own tests.

| Observation | Counters enabled | Counters disabled |
| --- | --- | --- |
| Normal run | `counters on`, exit 0 | `counters off`, exit 0 |
| Full four u32 in 24 bytes, geometric fifth push | region bound exhausted, exit 70 | region bound exhausted, exit 70 |
| Injected table allocation failure, infallible push | out of memory, exit 70 | out of memory, exit 70 |
| `nm` data symbol `vesper_alloc_stats` | present | absent |
| `objdump -d` instructions with lock prefix | 23 | 0 |

The first measured window includes opening a 24-byte region, four pushes,
a refused geometric growth, exact growth to six entries, two more pushes
and close. It recorded two allocations, one reallocation, three frees and
815 requested bytes. The record takes 88 bytes. The 24-byte backing requests
63 additional bytes for alignment. The first table requests 16 slots of
40 bytes each.

The success run also checks the generated builder function at 19 and 20
bytes, alignment through 64 bytes, the preservation of an unrelated live
view, mark protection, rewind, commit, zero-sized elements, count overflow,
and forced record and serial limits. The linker wraps malloc and realloc
to fail separate requests. Each failed try compares the entire region record
and descriptor before and after, followed by a successful retry. This
comparison covers the headers. It does not byte-compare the whole backing
allocation or simulate operating-system exhaustion.

## Reproduction

Use the Stage B compiler recorded in [the Wasm matrix](region-sequence-wasm.md)
and Wasmtime 51.0.1. The host C compiler was GCC 15.2.0. The evidence directory
`<dir>` is the absolute path to `target/region-tmp/numeric` in the checkout.
Run the first two commands at the repository root. Run the remaining commands
in the evidence directory. Repeat with the disabled driver below. Use fresh
outputs for each build.

```text
wasmtime run -O memory-reservation=17179869184 --allow-precompiled --dir . --dir .::/repo --dir <dir>::/out target/region-tmp/wasm-evidence/stage2_b.cwasm target/region-tmp/numeric/probe /out/emit.wasm
wasmtime run --dir <dir>::/out <dir>/emit.wasm
nm numeric.o
objdump -d numeric.o
objcopy --wildcard --globalize-symbol='vesper_region_*' numeric.o numeric.link.o
cc -O2 -no-pie -Wl,--wrap=malloc,--wrap=realloc probe.c numeric.link.o -o numeric
./numeric
./numeric full
./numeric oom
```

| Artifact | SHA-256 |
| --- | --- |
| Driver with counters | `be0cdbcbc8a50c0a76e96476944a2a716db36ddf984ecfc2da55dd9cf9d5ec3a` |
| Object with counters | `0fea4fe5f4ed0a384c80515d8de0dd517e8570ee251a2f36ca198d72585ad441` |
| Driver without counters | `021693e047f032f91047e455cfe7bfe07ba3decd5c1b331bcb25c1c4b5d27594` |
| Object without counters | `7904f74994b4bb92946cb7c27b70081620a4c759234d692bf3cf221bc9dfff53` |
| C harness | `0cadebaecb0c11fe74caac09173e302430681f0f83574cbe9b9d50ef26f6be0c` |

### probe/Loom.toml

```toml
[package]
name = "@vesper-test/numeric"
version = "0.1.0"
edition = "2026"
[dependencies]
"@vesper/cranelift-native" = { version = "^0.1", path = "../../../../packages/vesper-cranelift-native" }
"@vesper/codegen-numeric" = { version = "^0.1", path = "../../../../packages/vesper-codegen-numeric" }
"@vesper-std/fs" = { version = "^0.1", path = "../../../../packages/vesper-std/fs" }
```

### probe/src/lib.ves

For the disabled run omit the five lines starting with `let stats =` and
ending with the `define_data` check. Leave the imports unchanged.

```vesper
use @vesper/cranelift-native::api::{declare_data,data_new,data_zeroinit,data_align,define_data,linkage_export,builder_new,block_param,ins_return1,module_new,module_error_text,module_finish,object_bytes};
use @vesper/codegen-numeric::regions::{define_region_runtime};
use @vesper-std/fs::{IoError,write_path};

use @vesper/codegen-numeric::region_ops::{region_sequence_new,region_sequence_reserve};
use @vesper/codegen-numeric::rt::{rt_sig,rt_local,rt_entry,rt_finish,rt_k};

pub fn main() -> u64 eff [Ffi[StdFs]] {
    let mut m = match module_new(in "x86_64-unknown-linux-gnu".as_bytes(), in "".as_bytes(), in "numeric".as_bytes()) {
        Some(m) => m,
        None => return 1,
    };
    let stats = declare_data(inout m, in "vesper_alloc_stats".as_bytes(), linkage_export(), true);
    let mut data = match data_new() { Some(d) => d, None => return 4 };
    data_zeroinit(inout data, 32);
    data_align(inout data, 8);
    if !define_data(inout m, stats, sink data) { return 5; }
    let mut ok = define_region_runtime(inout m);
    if ok {
        let f = rt_local(inout m, in "vesper_region_probe".as_bytes(), 1, true);
        let sig = rt_sig(inout m, 1, true);
        let mut b = match builder_new(in m, sig) { Some(x) => x, None => return 6 };
        let entry = rt_entry(inout b, false);
        let r = block_param(inout b, entry, 0);
        let seq = match region_sequence_new(inout b, in m, 4, 4) {
            Some(s) => s, None => return 7,
        };
        let count = rt_k(inout b, 5);
        let result = region_sequence_reserve(inout b, inout m, r, seq, count, true, true);
        ins_return1(inout b, result);
        ok = rt_finish(inout m, f, sink b);
    }
    let bytes = if ok {
        match module_finish(sink m) {
            Some(o) => object_bytes(sink o),
            None => return 2,
        }
    } else {
        module_error_text(in m)
    };
    let wrote = handle Fail[IoError] in {
        write_path(in "/out/numeric.o".as_bytes(), in bytes.as_slice());
        true
    } with {
        return v => v,
        raise(_e, _k) => false,
    };
    if wrote && ok { 0 } else { 3 }
}
```

### probe.c

```c
#include <assert.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
typedef uint64_t Word;
typedef struct {
    Word len, cap;
    void *data;
    Word stride, align;
} Seq;
typedef struct {
    void *base;
    Word cap, used;
    void *slots;
    Word count, available;
    void *marks;
    Word nmarks, markcap, serial;
    void *raw;
} Region;
enum { EXACT = 1, FALLIBLE = 2, TRY_EXACT = EXACT | FALLIBLE };
enum { ALLOC, REALLOC, FREE, BYTES };
extern Word vesper_region_probe(Region *);
extern Region *vesper_region_open(Word);
extern Word vesper_region_close(Region *);
extern Word vesper_region_alloc(Region *, Word);
extern Word vesper_region_release(Region *, Word);
extern Word vesper_region_used(Region *);
extern Word vesper_region_seq_reserve(Region *, Seq *, Word, Word);
extern Word vesper_region_checkpoint(Region *);
extern Word vesper_region_commit(Region *, Word);
extern Word vesper_region_rewind(Region *, Word);
extern Word vesper_region_load(Region *, Word, Word);
extern Word vesper_region_store(Region *, Word, Word, Word);
extern Word vesper_alloc_stats[] __attribute__((weak));
void *__real_malloc(size_t);
void *__real_realloc(void *, size_t);
static int fail_data, fail_table;
void *__wrap_malloc(size_t n) { return fail_data ? NULL : __real_malloc(n); }
void *__wrap_realloc(void *p, size_t n) { return fail_table ? NULL : __real_realloc(p, n); }
static int reserve(Region *r, Seq *s, Word n, Word policy) {
    return vesper_region_seq_reserve(r, s, n, policy);
}
static void push(Region *r, Seq *s, uint32_t v) {
    assert(reserve(r, s, 1, 0));
    ((uint32_t *)s->data)[s->len++] = v;
}
static void rejects(Region *r, Seq *s, Word n) {
    Region snapshot = *r;
    Seq before = *s;
    assert(!reserve(r, s, n, TRY_EXACT));
    assert(!memcmp(r, &snapshot, sizeof snapshot));
    assert(!memcmp(s, &before, sizeof before));
}
int main(int argc, char **argv) {
    Seq a = {.stride=4,.align=4};
    Region *r = vesper_region_open(24);
    if (argc > 1 && !strcmp(argv[1], "oom")) {
        fail_table = 1;
        push(r, &a, 1);
        return 1;
    }
    assert(reserve(r, &a, 0, 0) && !r->raw && !r->count);
    Word trace[] = {4,8,16,16};
    for (int i=0;i<4;i++) {
        push(r,&a,i);
        assert(vesper_region_used(r)==trace[i] && r->count==1);
    }
    if (argc > 1) { push(r, &a, 5); return 1; }
    assert(!reserve(r,&a,1,FALLIBLE));
    assert(reserve(r,&a,2,EXACT) && r->used==24);
    push(r,&a,4);
    push(r,&a,5);
    vesper_region_close(r);
    if (vesper_alloc_stats) {
        assert(vesper_alloc_stats[ALLOC]==2 && vesper_alloc_stats[REALLOC]==1);
        assert(vesper_alloc_stats[FREE]==3);
        assert(vesper_alloc_stats[BYTES]==sizeof(Region)+24+63+16*40);
    }
    r = vesper_region_open(23);
    a=(Seq){.stride=4,.align=4};
    fail_data=1;
    rejects(r,&a,1);
    fail_data=0;
    fail_table=1;
    rejects(r,&a,1);
    fail_table=0;
    for (int i=0;i<4;i++) push(r,&a,i);
    rejects(r,&a,2);
    rejects(r,&a,UINT64_MAX);
    assert(reserve(r,&a,1,TRY_EXACT) && r->used==20);
    assert(((uint32_t*)a.data)[3]==3);
    vesper_region_close(r);
    r=vesper_region_open(64);
    a=(Seq){.stride=4,.align=4};
    Seq b=a;
    for (int i=0;i<4;i++) push(r,&a,41+i);
    assert(reserve(r,&b,4,EXACT));
    push(r,&b,73);
    uint32_t *view=b.data;
    push(r,&a,45);
    assert(r->used==64 && r->count==3 && *view==73);
    for (int i=0;i<5;i++) assert(((uint32_t*)a.data)[i]==(uint32_t)(41+i));
    vesper_region_close(r);
    r=vesper_region_open(128);
    Seq byte={.stride=1,.align=1};
    assert(reserve(r,&byte,1,EXACT));
    Word h=vesper_region_alloc(r,1);
    assert(r->used==16);
    vesper_region_store(r,h,0,91);
    assert(vesper_region_load(r,h,0)==91);
    vesper_region_release(r,h);
    assert(r->used==1);
    Seq wide={.stride=64,.align=64};
    assert(reserve(r,&wide,1,EXACT) && r->used==128);
    assert(!((uintptr_t)wide.data & 63));
    vesper_region_close(r);
    r=vesper_region_open(64);
    a=(Seq){.stride=4,.align=4};
    push(r,&a,7);
    Seq unit={.align=1};
    assert(reserve(r,&unit,UINT32_MAX,EXACT));
    unit.len=1;
    rejects(r,&unit,UINT32_MAX);
    Word serial=r->serial;
    r->serial=UINT64_C(1)<<42;
    Seq other={.stride=4,.align=4};
    rejects(r,&other,1);
    push(r,&a,8);
    r->serial=serial;
    assert(r->used==8 && r->count==1);
    Word mark=vesper_region_checkpoint(r);
    push(r,&a,9);
    assert(r->used==24 && r->count==2);
    vesper_region_commit(r,mark);
    mark=vesper_region_checkpoint(r);
    push(r,&other,11);
    vesper_region_rewind(r,mark);
    assert(r->used==24 && r->count==2);
    vesper_region_close(r);
    r=vesper_region_open(128);
    Seq slots[17]={0};
    for (int i=0;i<17;i++) slots[i]=(Seq){.stride=1,.align=1};
    for (int i=0;i<16;i++) assert(reserve(r,&slots[i],1,EXACT));
    fail_table=1;
    rejects(r,&slots[0],2);
    fail_table=0;
    assert(reserve(r,&slots[0],2,EXACT) && r->count==17 && r->used==18);
    r->count=1048576;
    rejects(r,&slots[16],1);
    r->count=17;
    vesper_region_close(r);
    r=vesper_region_open(20);
    assert(vesper_region_probe(r)==1 && r->used==20 && r->count==1);
    vesper_region_close(r);
    r=vesper_region_open(19);
    assert(!vesper_region_probe(r) && !r->count && !r->used);
    vesper_region_close(r);
    puts(vesper_alloc_stats ? "counters on" : "counters off");
}
```
