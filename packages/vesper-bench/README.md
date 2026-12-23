# Bounded benchmark statistics and contracts

`@vesper/bench` holds the exact signed-rank probability and its confidence sets
and gates, the Hodges–Lehmann and Walsh estimates, exact paired differences,
the Mann–Whitney ranks and probabilities, the median-ratio interval,
`PairedSample`, the `@bench` attribute parser and contract gate, the
`PmuSampleWire` record, layout plans, and the configuration check and epoch
fold of a runner. It reads no clock. `@vesper/bench-time` times windows,
`@vesper/bench-layout` randomizes layouts and `@vesper/bench-causal` profiles
instrumented threads.

## Exact paired differences

`exact_paired_differences` converts up to 32 `PairedSample`s into integer
candidate-minus-baseline differences per operation, using the totals' common
unit. It rejects fractional or out-of-range differences instead of rounding,
and returns no partial vector on error. The caller must establish common units,
measurement provenance, and any downstream inference assumptions. This bridge
does not change the existing ratio-based regression gate.

## Paired Hodges–Lehmann estimate

`hodges_lehmann_paired` accepts up to 32 caller-provided signed integer paired
differences. It returns the median Walsh average scaled by four, plus a
two-sided signed-rank interval with bounds scaled by two and exact nominal
coverage when a finite interval of at least 95% is available. Smaller samples
can return an estimate without an interval. Zeros, tied absolute differences,
and tied Walsh averages are rejected conservatively.

The interval's interpretation requires independent, identically distributed
continuous differences symmetric about their population location. The API
does not establish those assumptions or convert benchmark measurements into
differences. It is separate from the ratio-based regression gate below.

`gate_paired_difference` compares those unrounded interval bounds against a
maximum candidate-minus-baseline difference in the same units. It passes only
when the upper bound is at or below the threshold, reports a regression only
when the lower bound is above it, and otherwise returns an inconclusive result.
It retains the estimate and interval and uses the same assumptions and input
restrictions; it does not establish measurement provenance or operate the
existing ratio gate.

`mann_whitney_ranks(first, second)` separately computes exact Mann–Whitney U
rank counts for two bounded `u64` samples. Counts are doubled to represent tied
pairs without rounding. It returns no p-value, confidence interval or gate
decision. Independent-sample inference requires appropriate independence and
distribution assumptions; ABBA epoch measurements are paired and do not
automatically satisfy those assumptions.

`mann_whitney_exact(first, second)` computes the exact untied permutation
probability for two nonempty samples of at most 32 observations each. It rejects
repeated values anywhere in the combined samples. The returned fraction uses
twice the smaller inclusive tail, capped at one; it is not rounded. Its null
interpretation requires exchangeable observations, and it is not a paired ABBA
test or a confidence interval. It does not participate in the regression gate.

`mann_whitney_exact_with_ties(first, second)` also supports repeated values,
using pooled midranks and counting all physical label assignments. It calculates
both inclusive tails separately before doubling the smaller one, because ties
can produce an asymmetric permutation distribution. It uses the same sample
limits and exchangeability assumption and likewise does not operate the gate.

## Optional population-median confidence gate

`analyze_pairs(samples, max_regression_bp)` targets the population median of the
paired ratio **B_total/A_total**. It implements an exact binomial/order-statistic
interval, not Mann–Whitney, Hodges–Lehmann, a mean-speedup estimate or a causal
experiment. For n epochs, choose the largest 1-based rank k satisfying

```text
200 * sum(j=0..k-1, choose(n,j)) <= 5 * 2^n
interval = [sorted_ratio[k], sorted_ratio[n-k+1]]
confidence >= 1 - 2 * sum(j=0..k-1, choose(n,j)) / 2^n >= 95%
```

Coverage assumes independent, identically distributed epoch ratios and a fixed
population median. For continuous distributions the binomial bound is exact;
ties/discrete observations are retained and make coverage conservative. Repeated
stateful/cache-correlated callbacks, drift, order effects, optional stopping and
cherry-picking can invalidate those assumptions. Coverage is per comparison;
there is no multiple-comparison or optional-stopping correction. ABBA can mitigate some order or
linear drift effects, but the runner does not prove independence or automatic
noise cancellation. Even exactly common additive drift changes ratio
**denominators**; only an unnormalized difference cancels that common term.

A finite interval needs at least six epochs. Valid smaller samples are
`Inconclusive`; empty evidence is an error. The upper interval endpoint at/below
the allowed threshold yields `Pass`; the lower endpoint strictly above it yields
`Regression`; overlap yields `Inconclusive`. The threshold is basis points of
relative elapsed regression, where 100bp = +1%. Values below -9999bp are rejected.
Exact u128 cross-products compare ratios and thresholds without truncation.
Displayed basis points use explicit floor/ceiling bounds in i128. All sample,
binomial and count arithmetic is checked or widened to a provably sufficient
integer width. Statistical work/data is bounded by 64 epochs.

## Unavailable evidence and helpers

This package has no PMU backend; hardware counters come from
[`@vesper/bench-pmu`](../vesper-bench-pmu/README.md). Without it,
hardware cycles, instructions, L1/LLC misses, branch misses, SIMD retired operations and TMA slots are structured
`NoPmuProvider` evidence. Allocation and compiler-vectorization requirements
are likewise unavailable. `evaluate_evidence_requirement` always returns
`Inconclusive`; no caller boolean or wall-clock value can make these gates pass.

`modular_counter_delta(start,end,width)` is only checked arithmetic for an
explicit 1..=64-bit model. Raw values must fit the width. Its residue equals a
true continuously-running counter increment only if that increment is below
2^width and the counter was not reset/reconfigured. Endpoints cannot distinguish
zero from one or more full-modulus wraps. Counter metadata, multiplexing, scaling
and hardware permissions belong to a real provider; 48 bits is not universal.

`layout_offset_bytes(seed,epoch)` is a deterministic modular offset generator of
64-byte values in [0,4096). It changes no code padding, executable mapping,
stack, cache, linker or entry point. It is not real Stabilizer randomization.

## Exact paired signed-rank probability

`signed_rank_exact` accepts up to 32 caller-provided paired integer differences.
It discards zeros using the Wilcoxon convention, assigns exact doubled midranks
to tied magnitudes, and reports a two-sided sign-randomization probability as
an exact fraction. It also reports discarded zeros and tied magnitude groups.
An empty input, more than 32 pairs, or an all-zero input is an explicit error.

Its null interpretation requires independent, equiprobable signs conditional
on the observed nonzero magnitudes and zero pattern. The API does not establish
these assumptions or measurement provenance; it does not compute a confidence
interval or operate the existing regression gate.

`signed_rank_exact_paired_samples` accepts the existing `PairedSample` totals
directly and ranks candidate-minus-baseline differences per operation as exact
rational values. Equivalent fractions tie without rounding. It uses the same
zero convention and statistical assumptions; callers must establish common
units and provenance.

`vesper bench FILE --signed-rank` optionally includes this exact paired
signed-rank report for the selected measured metric. It supports up to 32
measured epochs, or up to 32 aggregate randomized-layout samples; it excludes
deterministic mode. All-zero differences report unavailable. The report does
not add a gate and explicitly states the conditional-sign assumption.

With `--json`, `signed_rank.twice_w_positive` is twice the sum of positive
midranks. The two-sided probability is an exact fraction. Its numerator
and denominator are decimal strings, with one outcome per sign assignment
in the denominator (2 raised to the number of nonzero pairs). For example,
six positive differences give `2/64`. The report identifies the sample
source and unit, counts ties and discarded zeros, and omits the probability
when every difference is zero. `--max-regression-bp` still uses the paired
median interval.

## PMU sample records

`wire_encode` and `wire_decode` convert a `PmuSampleWire` to and from its exact
64-byte little-endian form. The record has no room for an availability flag, so
`wire_from_values(values, present)` zeroes the fields whose mask bit is clear
and the caller keeps the mask beside the record.
`wire_from_complete_values(values, present)` refuses a sample with any
unavailable field and names the missing ones.

## Running a benchmark in Lens

Select **Run benchmark** above a checked, parameterless function in a
pure scalar module. Lens passes the open text and entry name to
`vesper bench` in a private directory. The document URI never becomes a
filesystem path. The compiler checks the finite kernel restrictions before
running it. Listing lenses does no measurement.

`vesper.runBenchmark` takes one object containing `uri`, `version` and
`function`. It runs six paired epochs with a separately compiled copy of
the same source as the control and a 20-second process timeout. The result
is the JSON report including signed-rank evidence, or an unavailable
status and reason. The latest measured function shows candidate total
nanoseconds divided by total operations, rounded up. Clients supporting
`workspace/codeLens/refresh` receive a refresh request. Editing the source
invalidates the timing.

Lens uses its own executable by default. Set `VESPER_LENS_COMPILER` in the
server environment to the absolute path of another trusted `vesper` to run
benchmarks with it instead.

## Verifying hardware measurements

`aspect acceptance check-benchmarks --binary /absolute/path/to/vesper`
checks the exact probabilities independently and exercises the time,
cycles and instructions metrics with hardware observation enabled. Each
successful run must have positive cycles and instructions, equal positive
enabled and running times, and pairs that sum the actual ABBA windows.
On restricted hosts the check accepts a structured reason for every
unavailable request. Mixed success and unavailability fail the check.

The Linux canonical protocol job also runs the provider probe. If it can
read counters, all three CLI runs must provide measurements. Set the
GitHub Actions variable or local environment variable `VESPER_REQUIRE_PMU=1`
to require hardware coverage even when the probe cannot open counters.

## Tied paired signed-rank confidence sets

`signed_rank_confidence_set` inverts the exact two-sided 5% Wilcoxon
signed-rank test for up to 32 caller-provided integer paired differences. It
visits every distinct Walsh breakpoint and the intervals between them, discards
centered zeros, and uses doubled midranks for tied absolute differences. Its
ordered segments can be disconnected, open, closed, singleton, or unbounded;
finite endpoints are stored as twice the location without rounding. A candidate
with all centered differences zero is not rejected.

Coverage of at least 95% requires independent, equiprobable signs conditional
on the centered nonzero magnitudes and zero pattern at the true location. The
API does not establish those assumptions or measurement provenance, and it does
not alter the existing regression gate.

`paired_samples_confidence_set` builds that set directly from up to 32
samples with the same operations-per-arm count. It inverts exact total
differences: divide each finite returned endpoint by twice that common count to
obtain the per-operation location. Different
operation counts and total differences outside `i64` are rejected, not rounded.
The caller must establish common measurement units, provenance, and the same
conditional-sign assumptions.

`classify_samples(segments, operations, max_difference)` compares that complete
set with an integer per-operation maximum using exact arithmetic, and
`classify_differences(segments, max_difference)` compares a set from
`signed_rank_confidence_set` with a maximum difference in the same units. Each
returns 0 (pass) when every retained location is at or below the maximum, 1
(regression) when every location is strictly above it, 2 for an empty set and 3
for a set that does not separate the threshold. Open, closed and unbounded
endpoints keep their exact meaning, and the classification inherits the set's
stated assumptions.

## Tied Walsh point estimates

`walsh_pseudomedian` returns the Hodges–Lehmann point estimate for up to 32
caller-provided integer paired differences, retaining zeros and tied Walsh
averages with their full multiplicity. The result is scaled by four so even
medians and half-unit Walsh averages are exact. It uses bounded stack storage
and returns an explicit error for empty or oversized input. It does not return a
confidence interval or regression decision and does not establish measurement
provenance.
