# Pulse pool depth (wave nine, lane 22)

> Retained work context for open issues, unmerged branches, or their dependencies.
> The [manuscript](../manuscript/README.md) is the sole specification; use the
> [section map](../section-map.md) for earlier numbering. Confirm live ownership before acting.

Claim: #599. Base: `db62471` (main). Spec: the Pulse chapter of
`docs/manuscript/content.typ` (worker shards, work-stealing `spawn` and
core-pinned `spawn_local`). Exclusive paths: `crates/vesper-pulse/**`, this
report. Part 1 (PR #1058) built the deques, the long-lived pool and pinning;
part 2 the driver items (pollable descriptor, sends, IOCP socket mode and
offload cap).

## Current runtime and cancellation checks (#7353)

The historical results below predate the port of the queues to Vesper.
The current worker uses the Vesper single-producer atomic FIFO ring and
LIFO slot. A segmented concurrent queue handles overflow and outside
submissions. The compiler seed uses the segmented queue and a one-element
atomic slot. A displaced child becomes stealable during its parent's
resumption. Only pinned work uses a locked queue, which serializes local
submission against driver failure. Worker parking, startup and result
collection still involve synchronization. The original throughput figures
below apply only to the version measured there.

The Unix pollable descriptors are the epoll or kqueue descriptor and
the registered io_uring eventfd. A short ring submission signals the
eventfd again so an outside loop can flush remaining work. A cancellation
acknowledgement and a completion with `IORING_CQE_F_MORE` both leave the
original request, buffer and parked owner quarantined. The original
request's terminal completion releases them. If a driver cannot establish
quiescence at close it deliberately retains outstanding owners. The final
Vesper drain can complete additional requests after Rust's last poll.
Rust checks the remaining tokens before dropping those completed owners.
If the count or tokens disagree with the Rust table, it keeps the
remaining owners to prevent premature stack reuse. Native
reads use driver-owned storage and copy back on completion.

Each Vesper ring attempts to register one 16 KiB iovec. Four independent
4 KiB subranges are returned on the original terminal CQE. Requests
that are larger, arrive when all slots are busy or run without memlock
permission use individual allocations. The Rust seed keeps its existing
owned buffers. Each native worker can retain four guarded default-size
stack mappings. It discards the usable pages on Linux or zeroes them
before reuse elsewhere. Unix can convert a covering idle reservation
in place for a fixed-address restore. Live stacks never enter the cache.

### Cancellation evidence

The outer Linux host denied `io_uring_setup` with EPERM. A Debian Linux
6.12.117 x86-64 guest under QEMU TCG ran the same Rust test binaries
against actual rings and epoll. The driver suite passed eight tests and
the pollable suite passed two. The native lifecycle test verified that
a second fixed-address reservation fails after cancellation and succeeds
after the drained task is dropped on both drivers. The Vesper ring test
exhausted all four slots, submitted a fifth read and verified all five
continuations and all four slots returned exactly once. A live multishot
poll retained ownership through a successful nonterminal CQE. A split
submission gave the kernel one of two outstanding reads before shutdown.
Both owners returned once. A late cancellation returned ENOENT after the
read completed, preserving the read result. Fifteen focused ring tests
passed in the guest. Two additional unit tests simulate a partial close
and inconsistent tokens. They verify that owners drained during close
are dropped once and that duplicate, absent or miscounted tokens cannot
authorize releasing the remaining owners.

For the alignment check, the guest mounted a
virtio block image with the ext4 driver. Five simultaneous `O_DIRECT`
reads returned the expected 4 KiB from each of four registered slots
and one fallback allocation. All eight long-lived pool tests passed in
the guest. On both io_uring and epoll, eight workers resumed 2,048
fibers exactly 43,008 times. Two pinned workers reported distinct cores.
The pool suite also passed with a 1,024 descriptor limit on the outer
host. The registered-buffer implementation matched
the Rust reference on all 40,000 steps of
`port_matches_the_rust_io_uring_driver` in the same guest kernel.
Ledger fixtures independently force both acknowledgement orders.
These checks exercise the kernel ownership protocol with emulated CPUs. They do not
measure physical device DMA.

### Paired queue benchmark

The [80 raw runs](pulse-pool-queue-latency.csv) compare the previous
mutex-backed overflow, spill and injector paths at `6f8ef985a` with this
branch. Both builds used Rust 1.100.0 in release mode with
`CARGO_PROFILE_RELEASE_LTO=false`. The Linux x86-64 container reported
an Intel Xeon Platinum 8573C, five visible CPUs and a four-CPU quota.
The driver was epoll. Background build and guest jobs were paused
during measurement.

| Median of 40 runs | Polls/s | p50 time queued | p99 time queued |
| --- | ---: | ---: | ---: |
| Previous | 14,879,895 | 37.87 µs | 224.91 µs |
| Current | 15,136,230 | 37.54 µs | 244.97 µs |

Throughput rose 1.7% and median time queued fell 0.9%. **The median
per-run p99 worsened by 8.9%.** The interquartile ranges of p99 were
169–384 µs and 174–541 µs respectively. Variability in the shared
environment exceeds the measured changes. The data do not establish a
consistent improvement in tail latency.

To repeat, use the same `crates/vesper-pulse/tests/pool_throughput.rs`
on both revisions and build each with a separate target directory.

```
cargo +1.100.0 test --locked --release -p vesper-pulse --test pool_throughput --no-run
```

Run each emitted test binary with `queue_latency --ignored --nocapture`
once to warm up. Repeat the order previous, current, current, previous
20 times. Each trial uses four workers, 64 roots with 15 children each
and 256 yields per fiber. Every sixteenth yield records elapsed time
until the next poll. The throughput timer includes worker startup,
shutdown and collection. The reported percentiles come from the 16,384
samples in each trial, before taking medians across trials.

### Linux hardware reruns on 2026-12-13

The four-worker test above ran on an AMD EPYC 4344P with io_uring,
pinned to CPUs 0–3. Each column is the median of 40 release runs in
20 ABBA blocks. Other builds were active on the host.

| Revision | Polls/s | p50 time queued | p99 time queued |
| --- | ---: | ---: | ---: |
| Main at `709244f61` | 32,294,546 | 28.70 µs | 42.41 µs |
| Combined worker pick | 33,624,422 | 28.10 µs | 41.35 µs |

An earlier run under different build load reversed the direction of
the p99 change. These measurements do not establish a tail latency win.
The separate 30-epoch ABBA tests on CPU 3 gave 95% median intervals
for Vesper time divided by Rust time of 1.031–1.191 for epoll and
6.305–6.475 for the initial combined pool policy.

The follow-up caches 64 picks per worker and returns both parts of a
rotated victim scan in one call. A fresh comparison on CPU 3 measured
6.225–6.283 for the initial combined policy and 2.517–2.546 for the
cached policy, both relative to their Rust implementations.

| Follow-up, median of 40 runs | Polls/s | p50 time queued | p99 time queued |
| --- | ---: | ---: | ---: |
| Combined pick at `adfb18996` | 38,640,778 | 25.25 µs | 38.00 µs |
| Cached picks and victim ranges | 39,206,002 | 24.58 µs | 37.71 µs |

The next revision loads one Vesper policy plan per worker. It replaces
mask reloads with an exact divisibility test, supplies the victim stride
and caches the result for queues large enough to fill a steal batch.
Shorter queues still call Vesper directly.

On each CPU the order was `66de883a3`, plan, plan, `66de883a3`.
Each invocation of `abba_pool_policy` ran 30 measured epochs against
its Rust reference. The table gives the outer endpoints of the two
95% median intervals per build. Ratios below 1.50 meet the target.

| CPU | Cached windows / Rust | Worker plan / Rust |
| --- | ---: | ---: |
| 3 | 2.525–2.528 | 1.409–1.412 |
| 4 | 2.530–2.546 | 1.367–1.371 |
| 5 | 2.535–2.681 | 1.340–1.401 |
| 6 | 2.109–2.115 | 1.107–1.110 |

Each cycle includes worker policy initialization, 1,000 picks and
125 eight-worker scans with full steal batches. The differential
covered 198,143 cases with zero differences, including short queues,
victim scans across integer wraparound and ticks around multiples of 61.

Repeating the four-worker io_uring experiment on CPUs 0–3 gave the
following medians. The policy speedup had little effect on throughput.

| Median of 40 runs | Polls/s | p50 time queued | p99 time queued |
| --- | ---: | ---: | ---: |
| Cached windows at `66de883a3` | 37,968,225 | 25.60 µs | 36.69 µs |
| Worker plan | 37,892,626 | 25.60 µs | 36.37 µs |

### Victim scans and wakeups

The worker uses a mask for power-of-two rings and at most one
subtraction for a unit-stride walk from a valid start. On yield it
checks for sleeping workers before reading the queue length. Workers
that park later recheck for published work before sleeping.

The original eight-worker test has a constant divisor. The separate
`abba_victim_scans` test passes the worker counts 4, 7, 8 and 13 through
`black_box` and walks each ring from every possible start. Both arms
include policy setup. The comparison binary uses the same test with
the earlier modulo operation. Each cell spans the two 95% median
intervals from 30-epoch ABBA runs, relative to Rust.

| CPU | Original policy test after changes | Scans before | Scans after |
| --- | ---: | ---: | ---: |
| 3 | 1.285–1.405 | 1.014–1.020 | 0.549–0.607 |
| 4 | 1.103–1.106 | 1.000–1.002 | 0.334–0.335 |
| 5 | 1.107–1.108 | 1.000–1.001 | 0.334–0.336 |
| 6 | 1.105–1.108 | 1.000–1.002 | 0.335–0.336 |

After the release tests finished, the four-worker io_uring test on
CPUs 0–3 measured 3.0% more polls per second. The shared host was
under variable load, so compare revisions within this run.

| Median of 40 runs in 20 ABBA blocks | Polls/s | p50 time queued | p99 time queued |
| --- | ---: | ---: | ---: |
| Worker plan at `b148614bd` | 32,000,867 | 25.46 µs | 41.70 µs |
| Faster scans and wakeup check | 32,959,199 | 23.69 µs | 40.97 µs |

### Direct I/O

The composed Stage 2 CLI emitted the workers used by the direct I/O
test on an ext4 mirror of two Micron 7450 NVMe drives. All 4,096
two-read rounds returned both expected blocks. The worker thread made
no allocations during those rounds or the following 4,096 cancellation
races. Every direct read won the race. A separate blocked pipe read
exercised cancellation before completion.

## Original wave-nine results

### Lock-free run queues

Each worker's run queue is now a Chase-Lev deque (`crossbeam-deque` 0.8.8,
already in `Cargo.lock` through rayon) and the shared injector a lock-free
`Injector`. They replace `Mutex<VecDeque>`.

* Only the owning worker pushes or pops at its deque's owner end. Thieves
  use the deque's `Stealer`: `steal_batch_and_pop` takes about half the
  victim's queue (at most 32 fibers, crossbeam's batch limit), runs the first
  and keeps the rest. Previously a thief took exactly half.
* A fiber spawned from inside a running fiber still goes to the LIFO slot.
  The fiber it displaces (or every child when the LIFO slot is off) goes to
  a per-worker `spill` list, and the worker moves it onto its own deque when
  the resumption returns, because only the owner may push there. Siblings
  can steal it from that point on.
* The LIFO slot, the pinned queue and the spill list keep their mutexes, but
  each has an atomic length that the hot path reads first, so a worker no
  longer takes a lock per resumption for an empty side queue. The
  park/notify recheck (`has_own`) still locks, so the Dekker handshake is
  unchanged.
* Cancellation still wraps every queued event in `Event::Cancelled`. This
  happens when the fiber is taken off a queue, not while it sits there (the
  deques cannot be edited in place); the observable rule is the same.
* `run_seeded` stays deterministic: identical seeds give identical traces,
  outputs and statistics (the existing replay test passes unchanged).

### A long-lived pool

`Pool::start(factory) -> Result<RunningPool<C>, RunError<C>>` runs the
workers on background threads (`C: Send + 'static`, and a `Send + Sync +
'static` factory). The pool does not end when it runs out of fibers. Idle
workers park on the condition variable, or in their driver when they own
I/O, and any thread can spawn through `RunningPool::spawner()`.

* `start` returns once every driver is built. If one cannot be built, it
  returns `RunError::Setup` with the pool and its queued fibers, and that
  pool can be started again.
* `RunningPool::{spawn, spawn_pinned, spawner, cancel, workers, live}`.
* `RunningPool::shutdown()` stops new work once the live fibers are done.
  Fibers may still spawn children while it drains. It then joins the
  workers and returns the `PoolOutput`, and re-raises a worker's panic.
  Dropping a `RunningPool` shuts it down the same way and discards the
  output.
* `PoolConfig::keep_results(false)` keeps no per-fiber results, so a
  long-lived pool whose fibers report results themselves uses bounded
  memory.

### CPU pinning

`PoolConfig::pin_cores(true)` pins worker *i* to the *i*-th core the OS
reports, round robin (`core_affinity` 0.8.3). `WorkerStats::pinned_core`
records the core, or `None` when the OS refused. Linux and Windows honour
hard affinity, and the test checks that each worker gets its own core
there. macOS has no hard affinity (`THREAD_AFFINITY_POLICY` is a hint and
is not supported on Apple Silicon), so the test only prints what it got.
`run_seeded` never pins because it runs on the caller's thread.

## Tests

* New `tests/long_lived_pool.rs`, run on every host driver (io_uring and
  epoll here, kqueue on macOS, IOCP on Windows):
  * `an_idle_pool_stays_alive_and_takes_spawns_from_many_threads`: an
    idle wait, then 6 outside threads released together spawn 900 fibers
    doing file writes and reads, then another idle wait and a second burst,
    then shutdown. After shutdown, spawning returns `PoolError::Closed`
    with the fiber.
  * `fibers_spawned_inside_a_running_pool_finish_before_shutdown_returns`:
    40 parents fan out 9 children each, and shutdown is called at once.
  * `contended_queues_resume_every_fiber_exactly_as_often_as_it_yields`:
    8 workers and 4 feeder threads, with 64 roots fanning out 31 children
    each (2,048 fibers, 43,008 resumptions). Every fiber runs exactly
    `yields + 1` times.
  * `pinned_workers_report_their_core_where_the_os_allows_it`,
    `a_failed_start_returns_the_pool_with_its_fibers`,
    `dropping_a_running_pool_shuts_it_down`.
* The existing pool unit tests and `tests/pool.rs` pass unchanged.
* Locally, all of `cargo test -p vesper-pulse` and the two pool
  integration tests passed 8 and 15 times in a row.

## Throughput against the mutex version

`tests/pool_throughput.rs` (ignored; `cargo test --release -p vesper-pulse
--test pool_throughput -- --ignored --nocapture`) uses only `Pool::run`, so
the same file runs on `main`. Each fiber only yields, so it measures the
queues, stealing and parking, not I/O, and fibers share no cache lines
while they run. Setup: the cloud container with 4 vCPUs, the io_uring
driver, Rust 1.97 release builds, best of 5. The numbers are the second
of two alternating runs per build, in millions of resumptions per second.

| Workers | Fibers (roots x fan-out, yields) | main (mutex) | this PR | Speedup |
| --- | --- | --- | --- | --- |
| 1 | 64 x 64, 400 | 9.61 | 15.19 | 1.58x |
| 2 | 64 x 64, 400 | 18.83 | 27.19 | 1.44x |
| 4 | 64 x 64, 400 | 27.65 | 54.53 | 1.97x |
| 8 | 64 x 64, 400 | 30.30 | 54.63 | 1.80x |
| 4 | 4,096 x 1, 400 | 28.16 | 54.55 | 1.94x |
| 4 | 64 x 1,024, 4 | 9.95 | 15.48 | 1.56x |

The first run of each build was within about 12% of these figures. Four workers
on 4 vCPUs now scale about 3.6x over one worker, against 2.9x before.

## Decisions

* The fiber that a LIFO-slot spawn displaces goes to the spill list rather
  than straight onto the deque. A thread-local handle to the owner's deque
  would need unsafe lifetime erasure. The spill list costs one uncontended
  lock per such spawn, and a sibling cannot steal that fiber until the
  parent's resumption returns.
* The injector is drained one fiber at a time. A batch steal from the
  injector changes which fiber IDs children get under `run_seeded`, which
  the replay test pins down, and it made no measurable difference here.
* Rust ownership here is runtime evidence only. It is not an
  implementation of the Vesper source typing rules for portable fibers.

## Part 2: driver items

### A pollable descriptor per driver

`CompletionDriver::pollable_fd()` (Unix) returns a descriptor that turns
readable when `poll` may have completions, so an outside event loop (a GLib
main context, for lane 23) can wait on it and then call `poll(false)`:

* epoll and kqueue return the epoll or kqueue instance itself.
* io_uring creates an `eventfd` on the first call and registers it with the
  ring (`IORING_REGISTER_EVENTFD`). `poll` resets the counter before it
  harvests, so a completion posted later signals again. The first wait after
  registration returns at once (a completion posted before registration
  would not signal), which costs the loop one empty `poll(false)`. Pool
  workers that never ask for the descriptor pay nothing.
* `CompletionDriver::has_ready()` reports completions that finished at
  submission (zero-length transfers, regular files on the readiness
  drivers): they never make the descriptor readable, so the loop's `prepare`
  step must check it.
* IOCP has none: a completion port cannot be waited on with
  `WaitForMultipleObjects`, and the default returns `ErrorKind::Unsupported`.

* io_uring `submit` and `cancel` hand their entries to the kernel at once
  while the eventfd is in use, since an outside loop waits instead of
  calling `poll`; a failed flush signals the eventfd so the next `poll`
  reports it.

Tests: `tests/pollable.rs` on every Unix driver (not readable before data,
readable after the peer writes with no `poll` in between, quiet again once
harvested; a cancellation wakes the loop; `has_ready` for a zero-length
read).

### Socket sends and blocking mode (IOCP)

* A send is split into 256 KiB `send` calls and keeps going while the socket
  takes them, so a huge buffer never asks Winsock to lock it all at once
  (`WSAENOBUFS`). It completes with the bytes sent once the socket would
  block, like a short `write(2)` on the other drivers.
* Sockets can come back in blocking mode, opt-in through
  `IocpDriver::restore_blocking_sockets(true)`. A process-wide count of
  in-flight requests per base socket (a socket may be used by several
  drivers at once) keeps it non-blocking until the last request leaves a
  driver's table, then clears `FIONBIO`; while the option is on the driver
  re-asserts non-blocking mode before every transfer. It is off by default
  because Winsock cannot report a socket's previous mode, and handles
  duplicated with `DuplicateHandle` or `WSADuplicateSocket` share the mode
  but may not be recognised as one socket (Codex review): restoring then
  could make another request's transfer block a worker.

### Offload thread cap (IOCP)

`IocpDriver::set_offload_limit(n)` (default `DEFAULT_OFFLOAD_LIMIT` = 64)
caps the threads that wait on synchronous non-disk handles. When all are
busy, the request is refused with `ErrorKind::WouldBlock` and handed back
instead of starting a thread. The refusal is typed and immediate rather
than queued: a queued read behind a pipe read that never finishes could
wait forever.

Tests (Windows CI only, since this container has no Wine):
`sockets_come_back_in_blocking_mode`,
`a_large_send_goes_out_in_pieces_and_completes_with_its_count` (3 MiB),
`offload_threads_are_capped_and_refuse_with_would_block`.

## Remaining

* Scoped workers for compiled Vesper (`@vesper-std/sync` `scope`/`spawn`,
  #1037) can now be built on `Pool::start` and `Spawner`. That work belongs
  to the atomics lane, not this one.
