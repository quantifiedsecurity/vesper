# `@vesper-std/sync`

Concurrency primitives for Vesper built over modal ownership, atomic memory operations, and the lexical `Park` effect.

## Architecture

- **`Park` effect (`src/lib.ves`)**: Abstracts thread parking (`alloc_key`, `epoch`, `wait`, `wake_one`, `wake_all`, `spin_hint`).
  - `run_with_os_park` bridges `Park` to host OS futexes via `StdSync` (`SYS_futex` on Linux, `__ulock_wait2`/`__ulock_wake` on macOS, `WaitOnAddress`/`WakeByAddress*` on Windows, and an in-process fallback on `wasip2`).
  - `run_with_sim_park` provides a pure, deterministic handler with instrumentation counters for unit tests and simulation.
- **No lock poisoning**: Vesper's keep-writes abort discipline prevents torn writes from escaping a failing critical section.
- **Linear tickets**: `MutexTicket`, `ReadTicket`, `WriteTicket`, `SpinTicket`, and `Permit` are `linear` resources that cannot be silently dropped.

## Primitives

| Primitive | File | Highlights |
| --- | --- | --- |
| `SpinLock`, `SpinTicket` | `src/spin.ves` | Freestanding spinlock (`eff []`, zero `Park` / `Alloc`) with exponential backoff |
| `RawMutex`, `MutexTicket`, `holding_lock` | `src/raw_mutex.ves` | 3-state futex lock (`UNLOCKED` / `LOCKED` / `CONTENDED`), uncontended fast path skips `wake_one` |
| `Mutex[T]` | `src/mutex.ves` | Typed lock with `with_lock`, `try_with_lock`, `with_ticket`, `into_inner` |
| `Condvar`, `WaitTimeoutResult` | `src/condvar.ves` | Sequence-counter condition variable with `wait`, `wait_while`, `wait_timeout_ns`, `notify_one`, `notify_all` |
| `RawRwLock`, `ReadTicket`, `WriteTicket`, `RwLock[T]` | `src/rwlock.ves` | Writer-preferring 32-bit state word with separate reader/writer wake keys and atomic `downgrade` |
| `Once`, `OnceState`, `OnceLock[T]` | `src/once.ves` | Poison-free one-time initialization with retryable `call_once_try` and `with_or_try_init` |
| `Barrier`, `BarrierWaitResult` | `src/barrier.ves` | Reusable generation-counted barrier taking `in self` |
| `Semaphore`, `Permit` | `src/semaphore.ves` | Counting semaphore issuing linear `Permit` resources |
| `BoundedQueue[T]`, `QueueError` | `src/queue.ves` | Bounded FIFO queue over `RawMutex` + `not_empty` / `not_full` `Condvar`s |
