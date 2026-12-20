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

## Verdict cache

A passing property or `expect_error` test is kept under
`$HOME/.vesper/test-verdicts` (`$USERPROFILE` on Windows), one file per key
holding the verdict's message. The next run with the same key reports engine
`cache` and `"cached": true`. `--no-cache` bypasses the cache, and so does a
non-empty `VESPER_NO_TEST_CACHE`. The key of a property test is a BLAKE3 digest over:

- the test's kind, entry, case count, fuel and `@test_case` pins;
- the code the entry reaches by direct calls, with every name and type
  spelled out and without source offsets (`entry_code_bytes` of
  `@vesper/run-input`). Code that cannot be followed by direct calls (closures,
  handlers, `try`, sequences, vectors, indirect calls, views) makes every
  function of the program count as reached. Editing a function the entry does
  not reach, or the layout or comments of the source, leaves the key alone;
  selecting another model with `use model` changes it;
- a digest of the source's declarations (`source_digest` of
  `@vesper/test-runner`): the tokens of every top-level item that holds no
  code, so a changed type, struct field, effect or trait signature changes the
  key whether or not the entry uses it.

An `expect_error` test is keyed on its kind, entry, expectation and the exact
source text, because the spans an expectation names are matched byte for byte.

An expectation the checker does not meet is a decline, as a rule the checker does not
cover is; only a matched expectation is kept.

## Known gaps

- Every test runs on the evaluator; there is no JIT engine.
- Budget gates are not enforced. A budget-gate test that passes is reported
  as failed with "budget gate not enforced" and the names of the gates.
- `vesper test` keeps the verdicts of passing property and `expect_error`
  tests, not those of unit, SimPulse or integration tests (see "Verdict
  cache"). Verdicts of a failing test are never kept.
- Property inputs are limited to scalar carriers.
