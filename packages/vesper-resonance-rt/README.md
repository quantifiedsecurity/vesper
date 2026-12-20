# @vesper/resonance-rt

Real-time plumbing for the resonance audio engine, written in Vesper.

* `ring_new` builds a bounded single-producer, single-consumer ring of `u64` words. Slots are atomic cells, so the two ends share the ring through `in` and need no lock.
* `retire` pushes a word and hands back `false` when the ring is full. `pop` and `drain` take words in arrival order.
* `producer_close` and `consumer_close` mark an end as gone; `janitor_gone` and `sink_gone` let the other end see it.
* `mailbox_swap_in_latest` takes the newest word from a mailbox ring, retires the word it replaces into a sink ring, and defers when the sink is full. One call swaps at most as many words as were pending on entry.

The protocol follows `lean/ResonanceSpsc.lean`. `parallel_for` runs sequentially under the evaluator, so the tests here cover ordering, wrap-around, bounds and abandonment on one thread.

## Output port and lease

`port_new` builds an output port of preallocated period buffers. `lease` hands out one period as a `BufferLease`, a `linear struct`: it must end in `commit`, `emergency_silence_and_commit`, `abandon` or `forfeit`, and a lease that is dropped without one is a compile-time error.

* `write_frame` writes frames in order and checks the channel count and finiteness through `@vesper/resonance`.
* `commit` takes a fully written period and hands an incomplete one back. `emergency_silence_and_commit` zero-fills the unwritten frames. A lease from another port is always handed back.
* `abandon` gives a lease up deliberately; the audit counts it as leaked and the buffer is not recycled. A lease from another port is handed back unchanged and nothing is counted; `forfeit` ends such a lease and returns the id of the port that issued it.
* `complete` is the driver side: it copies the oldest committed period out in commit order and recycles the buffer. `audit` returns the issued, committed, silenced and leaked counts.

## Denormals and the stress test

`eff [ConstDenorm]` is the language's flush-to-zero scope, so the package needs no register guard of its own: inside such a function subnormal floats read and write as zero, and the scope ends with the function. `denorm_tests.ves` checks the decaying IIR case.

`spsc_stress_tests.ves` runs a producer and a consumer through `parallel_for`. The evaluator runs the two bodies one after the other and the JIT runs them on separate threads; the test asserts what every schedule keeps (no word lost, repeated or reordered).
