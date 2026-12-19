# Anvil: the `@test` harness

Anvil is the test harness behind `vesper test`. A test's attributes, parameter
list and effect row decide how it runs, so one `@test` attribute covers unit
tests, property tests, deterministic simulation tests, budget gates and
negative checker tests. Consumer integration suites with containers are
described in [`packages/vesper-anvil`](../../packages/vesper-anvil/README.md).

## Packages

| Package | Role |
| --- | --- |
| `@vesper/test-runner` (`packages/vesper-test-runner`) | Discovery: `test_*` functions, `@test`, `@test_case` and `// @case` rows, `test { }` blocks, the harness plan of each test, mutation sites, doctest extraction, per-function digests and the text reports |
| `@vesper/test-engine` (`packages/vesper-test-engine`) | Execution on the Vesper evaluator: unit, property and SimPulse tests, `expect_error` checks, `--mutate` and `--doc` |
| `@vesper/anvil` (`packages/vesper-anvil`) | Consumer suites, containers and the `vesper-anvil` companion |

## Attributes

`@test` takes optional arguments:

| Argument | Meaning |
| --- | --- |
| `expect_error`, `primary`, `related`, `message`, `expected_span` | The test must fail to check with this diagnostic code, primary span, related label, message or span |
| `cases` | Number of generated inputs for a property test |
| `sim_schedules`, `fault_profile` | Number of SimPulse schedules to explore and the faults to inject |
| `max_stack`, `max_cycles`, `zero_alloc` | Budget gates |

`@test_case(arg, ...)` pins a regression input for a property test; the
language server offers to insert one for a counterexample. A
`// @case name(arg, ...)` comment row calls a non-generic function with fixed
arguments; reports name each row `function::name`.

## How a test is classified

The runner assigns each test one mode. The first rule that matches wins:

1. **Expect error.** `@test(expect_error = ...)`. The test is never run. The
   module without its `expect_error` functions must check clean; each such
   function is then checked on its own and its diagnostics are compared with
   the attribute.
2. **SimPulse.** The effect row has `Scope`, `Net`, `Storage` or `Clock`, or
   the attribute sets `sim_schedules` or `fault_profile`. The test runs under
   virtual time with DPOR schedule exploration and the fault profile.
3. **Property.** The test has a value parameter (a parameter that is not a
   capability such as `SimStorageCtl`, `SimNetCtl` or `Cap[...]`), or sets
   `cases`, or has `@test_case` pins. Inputs come from `@vesper/crucible`
   (`Rng`, `source_draw`) and failures shrink with its `Shrinker`. Pins run
   first.
4. **Budget gate.** The effect row has `ConstTime` or `Realtime`, or the
   attribute sets `max_stack`, `max_cycles` or `zero_alloc`.
5. **Unit.** Everything else: no parameters, pure or `Fail[E]`.

A unit test fails if it returns `false`, returns an `Err` variant, or raises
a runtime error.

## Verdict keys

The runner computes a BLAKE3 digest for every function and its callees
(`graph.ves`) and a verdict key over that digest, the simulation seed, the
target ISA and the harness version (domain `vesper.anvil.verdict.v1`). A test
is cacheable only when it is not ignored, needs no PMU counters, and has no
`Ffi`, `Unsafe`, `Io`, `Fs`, `Env` or `Process` effect.

## Known gaps

- Every test runs on the evaluator; there is no JIT engine.
- Budget gates are not enforced. A budget-gate test that passes is reported
  as failed with "budget gate not enforced" and the names of the gates.
- `vesper test` does not store verdicts. `--no-cache` is accepted and has no
  effect.
- Property inputs are limited to scalar carriers.
