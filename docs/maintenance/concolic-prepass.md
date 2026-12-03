# Measuring the counterexample prepass

`vesper verify SOURCE --concolic-ms 3` gives concrete search three milliseconds per eligible postcondition. Ordinary file and package verification default to five milliseconds and accept whole milliseconds from one to five. The prepass covers checked Boolean contracts, including supported mutable arguments, closures and locally handled calls. The verifier checks call requirements first and leaves annotated loop obligations with the solver so their diagnostics keep the invariant's source span. Numeric and sequence-length witnesses use concrete replay of a solver model.

Run `aspect benchmark concolic` from the workspace root. To use a Stage 2 compiler already built from the checkout, run `aspect benchmark concolic -- /path/to/stage2.cwasm`. The task first compiles and runs a separate entry that imports only `Ffi[StdProcess]` and checks that its WASI monotonic clock advances.

For each source and budget, the task instantiates a precompiled benchmark component, checks and lowers the source, and selects its first pending postcondition. Each sample then starts a fresh CLI deadline, calls `prepass_plan` on the checked source, and runs `complete_before`. A separate pair of WASI clock reads brackets this work. Four warmups precede 31 recorded samples per source and budget. Parsing, typechecking, Wasmtime startup, compilation, and the subsequent proof search fall outside the timed interval.

The nested-call and captured-closure fixtures violate `result == x` at the first Boolean input. The last-row fixture violates `ensures result` only when all five inputs are true. The interior-row fixture violates the same postcondition only for the alternating input `10101`. The no-witness fixture returns true for all 32 inputs. The benchmark validates each published witness against the expected inputs and result. The JSON records witness counts, median preparation and total time, nearest-rank p95 and maximum total time, counts of preparation and total time crossing the budget, and maximum wall-time overrun.

The CLI checks a nanosecond deadline before and after each replay quantum. A quantum starts a candidate or advances its evaluator by up to eight steps. Preparation and an individual quantum can span the deadline, and a descheduled process can resume after it. A late result is discarded and the original proof obligation proceeds to its solver. Thus the budget controls witness publication and the start of further work. It cannot guarantee a bound on elapsed wall time.

## Warm measurements

On 2026-12-03, Wasmtime 50.0.1 ran the Stage 2 benchmark on Linux 6.18.64 x86-64 on an AMD EPYC 9V74. The container had a four-CPU quota. The benchmark was pinned to one logical CPU after the other compiler and integration jobs had finished. All durations below are milliseconds. Each row includes 31 measurements.

| Fixture | Budget | Witnesses | Median preparation | Median total | p95 total | Calls over budget | Maximum overrun |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Nested calls | 1 | 31 | 0.036 | 0.109 | 0.171 | 0 | 0.000 |
| Nested calls | 3 | 31 | 0.036 | 0.109 | 0.130 | 0 | 0.000 |
| Nested calls | 5 | 31 | 0.037 | 0.110 | 0.203 | 0 | 0.000 |
| All true | 1 | 31 | 0.049 | 0.211 | 0.259 | 0 | 0.000 |
| All true | 3 | 31 | 0.050 | 0.213 | 0.287 | 0 | 0.000 |
| All true | 5 | 31 | 0.049 | 0.211 | 0.283 | 0 | 0.000 |
| No witness | 1 | 0 | 0.031 | 1.038 | 1.747 | 31 | 1.361 |
| No witness | 3 | 0 | 0.032 | 2.190 | 3.062 | 4 | 0.149 |
| No witness | 5 | 0 | 0.032 | 2.034 | 2.610 | 0 | 0.000 |
| Captured closure | 1 | 31 | 0.365 | 0.498 | 0.613 | 0 | 0.000 |
| Captured closure | 3 | 31 | 0.378 | 0.478 | 0.692 | 0 | 0.000 |
| Captured closure | 5 | 31 | 0.393 | 0.495 | 0.658 | 0 | 0.000 |
| Alternating inputs | 1 | 0 | 0.053 | 1.034 | 1.133 | 31 | 0.144 |
| Alternating inputs | 3 | 30 | 0.054 | 2.160 | 2.628 | 1 | 0.059 |
| Alternating inputs | 5 | 31 | 0.055 | 2.187 | 2.621 | 0 | 0.000 |

At 1 ms the prepass found both easy input patterns and the captured-closure violation on every run. The interior mutation needed more search. Increasing the budget from 1 to 3 ms raised its witness yield from 0/31 to 30/31. All 465 preparations finished within budget. The largest wall-time overrun was 1.361 ms on the 1 ms no-witness case. An earlier unpinned run of the same five fixtures during the native integration suite recorded a 27.265 ms overrun.
