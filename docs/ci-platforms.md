# CI platform lanes

Linux runs the workspace, lint, proof, and general acceptance suites in the
BuildBuddy `Test all targets` and `Native and acceptance scripts` workflows.
The GitHub `Platforms` workflow checks the exact planned SHA on macOS AArch64
and Windows x86_64 MSVC. Both required check names remain unchanged.

The native lanes run only host-specific coverage:

- macOS runs direct-fiber ABI tests, Pulse's host-driver and pool tests against
  kqueue, the macOS temporary-directory symlink regression, and Mach-O
  executables built and run on Apple silicon.
- Windows runs its direct-fiber and IOCP suites, Pulse's host-driver and pool
  tests against IOCP, and COFF executables linked with MSVC and run on Windows.
- Both run the export ABI tier from `scripts/port-abi-plan.json`
  (`VESPER_PORT_HARNESS_SCOPE=abi`): the port pilot's export ABI v2 kit and
  v3 gauge against their Rust builds, their divergence and leak checks,
  `vesper-port-build` package linking, and the port closure guard. These
  link Vesper-compiled Mach-O or COFF objects into Rust, so they depend on the
  host's object format and calling convention.

The `vesper-cranelift-sys` shim test builds with the `port-compiler` Cargo
profile: release optimizations with debug assertions and overflow checks kept
on. The fiber, `vesper-pulse` and Loom tests and the port ABI tier's Rust tests
build for debug.

Neither lane builds the Rust compiler (#7075). The `vesper` they run is the
Stage 2 build of `packages/vesper-cli`: an object for another target needs
no machine of that kind, so `Stage 2 vesper object (Linux for macOS)` and
`(Linux for Windows)` build the arm64 Mach-O and x64 COFF objects on
`ubuntu-latest` with the Stage 2 exe builder
(`.github/actions/stage2-cli-object`, which runs the Aspect task
`aspect ci build-stage2-cli-object`; also used by `macos-vesper-cli.yml`
and `windows-vesper-cli.yml`, which upload the linked binaries as the
`macos-vesper-cli` and `windows-vesper-cli` artifacts). Each native job
downloads its object, builds the Cranelift C-ABI static library and links
`target/stage2/vesper` (`aspect ci link-stage2-cli`) or
`target/stage2/vesper.exe` (`scripts/windows/link-vesper-exe.ps1`, static
CRT). Every step after the link sees it as `VESPER_PORT_COMPILER`, so the
port-backed crates (`vesper-pulse`, `vesper-fiber-abi`) compile their Vesper
with it, and the native-executable checks run it as `VESPER_NATIVE_BINARY`.
`Platform validation complete` requires both native jobs; a failed object
job fails the native job that needs it.

The codegen swap point tests (`vesper-codegen-swap-test`) and the native
scripting test (`script_cli`) used to run here too. They build the Rust
compiler's crate, so they left these jobs with it; the Rust-versus-Vesper
comparisons end when the Rust emitters are deleted, and `script_cli` returns
to these lanes when it moves to `vesper-cli-tests`.

Checking the corpus, not comparing it, is most of each test binary's time.
Built for debug, the suite took about 55 minutes of a 60 minute macOS job
and 35-61 minutes on Windows (November 2026). On a 4-core Linux machine the
whole sweep took 13.7 minutes optimized, and `self_host_codegen_seq` alone
97 s against 319 s for debug; building the optimized test binaries from
scratch took 7 minutes against 4 for debug. Over a quarter of the corpus the
suite took 4.5 minutes. Bazel also runs the suite, unoptimized and for
Linux objects, in `Self-host codegen differentials`.

The rest of the port harness, every ported crate's tests against both builds
and its divergence checks, is platform-neutral once the ABI tier passes. It
runs once, in the `Vesper ports (Linux n/9)` jobs of the same workflow, on
`ubuntu-latest` (#1010). Before that, macOS and Windows each ran the whole
harness, which took 27 and 39 minutes of 34 and 50 minute jobs on main
(November 2026). Some divergence assertions exist only in this Cargo run (the
Bazel targets of those crates build the divergent objects but do not run
them), so the Linux job is not a duplicate of BuildBuddy. `Platform
validation complete` requires it. A new port appends its lines after the ABI
tier, so it runs on Linux only.

The Linux job runs as nine parallel shards, `Vesper ports (Linux 1/9)` to
`(Linux 9/9)` (`VESPER_PORT_HARNESS_SHARD`, #1019, #1100, #1924). With one job, a run
took 52 minutes and others hit the 60 minute limit once Loom, Crucible and
serde landed; with three, the last shard ran past its 90 minute limit once
the P3a ports landed. Each shard runs consecutive port tasks. Shard 1 covers
the ABI tier through Ignis, 2 Quarry through pact, 3 semver through
Crucible, 4 serde, 5 aegis through bench, 6 eBPF and silicon, 7 Warp through
diagnostics, 8 fmt through lint, and 9 sim-session and every port appended
after it. Each takes about 10-30 minutes after a 2-4
minute compiler build; the 60 minute job timeout is a backstop. When a shard
passes about 35 minutes, move a shard boundary or add a shard in
`scripts/port-harness-plan.json`. The workflow uses the selected checkout's
plan when present. For older revisions it uses the plan pinned to the
workflow and runs the available port tasks against the selected revision.

Nearly all of the harness's time is the compiler compiling Vesper sources:
the Rust tests themselves finish in seconds. So one `Vesper ports compiler`
job provides `vesper` once and every shard downloads that binary instead of
building a compiler of its own (#1103). It is the shipped compiler, the
Stage 2-built `//:vesper_shipped_compiler`
(`.github/actions/shipped-compiler`), which the Actions cache keeps per
source revision: the first workflow on a revision builds it (about 48
minutes) and the others restore it (#7075).

On pull requests the plan job also picks the ports to test
(`aspect ci port-harness-selection`, `VESPER_PORT_HARNESS_CRATES`). If
every changed file is documentation or sits inside workspace crates outside
the compiler's dependency closure, only those crates' blocks of the harness
and the blocks of the crates that depend on them run; a documentation-only
change runs none. Any other change (the compiler, std packages, a seed copy
the compiler links, the harness, CI, the root manifests or lockfile) runs
every port, and so do pushes to main, merge queue groups and the nightly.
Since #1479 the shards do not run for pull requests at all: the Platforms run
that `Native platform checks` dispatches for a pull request sets the plan's
ports to `none`. The selection still applies to manual `pr` runs.
Each block of the script names its crate directory with `if ported vesper-x;
then ... fi` or `skip_port vesper-x || ...`; a line without a guard always
runs.
When the plan names no port, the nine shard jobs are skipped as jobs, so
they take no runners, and `Platform validation complete` accepts that skip
(#1321).

## Keeping the queue short

GitHub runs a limited number of jobs at once per account (5 on macOS), and
every push to a pull request reruns its workflows. On 2026-11-21 that left 78
runs queued and every Platforms run cancelled by the next push before it
finished (#1321). To keep pull requests within the limit:

- `Hybrid compiler` and the `Vesper ports` jobs (the compiler build and its
  nine shards, about eleven Linux runners) run only on pushes to main, the
  nightly schedule and manual runs, not on pull requests (#1479). Neither is
  a required check, and Bazel builds and tests both crates on every pull
  request.
- The narrow integration lanes (Kafka, lavapipe GPU, Ignis Vulkan, Aura GTK,
  QEMU vectors) are not triggered on pull requests by `Cargo.toml` or
  `Cargo.lock` alone; pushes to main still run them on those changes.
- A push to main cancels the older main run of the same workflow, except
  Platforms and `Hybrid compiler`: pull requests skip the port shards and the
  hybrid job, so their main runs must finish. They run one at a time on main,
  and a burst of merges waits as a single newest run (#1479). A maintainer
  who wants a pull request's port shards before it merges can dispatch
  Platforms on its branch with profile `pr` and `pull_request` left empty;
  that runs every port shard. Agents never start Platforms by hand
  (AGENTS.md). A newer such dispatch, or the automatic one for a newer push,
  cancels the older run on that branch, so dispatching again does not queue
  a second macOS job. On 2026-11-25 twelve of the fifteen Platforms runs
  queued for a macOS runner were hand dispatches, three of them for one
  branch.
- `Hybrid compiler` runs its nine divergent rebuilds (the checks that its
  harnesses catch a wrong layout, parse, IR check, inliner, optimizers, trait
  pass, doc pages or stack bound) on Linux only. The harnesses are the same
  code on every host; macOS and Windows still build the hybrid and run its
  tests, the CLI suites included.
- The merge gate (`.github/actions/merge-gate`, `aspect ci merge-gate`)
  enforces the project rule that pull requests which cannot merge yet get no
  CI: when a pull request's base is not main, its branch carries another open
  pull request's commits (a merged-in parent that has not landed), or it
  conflicts with main, the gate cancels every Actions run for that push and
  fails with the reason. Push again once the parent has merged. It is the
  first step of every job that runs on pull requests, so it takes no runner
  of its own; as a separate `Merge gate` job it waited over an hour for a
  Linux runner ahead of everything else (#1479). The gate also stops a pull
  request that changes the generated `docs/maintenance/rust-census.md` along
  with anything else: lanes edit the STATUS tables in
  `.aspect/rust-census.axl`, and the report is regenerated with
  `aspect maintenance rust-census` in a pull request of its own. Nothing
  regenerates it automatically; the refresh workflow kept CI busy after
  every push to main.
- `macOS (AArch64)` and `Windows (x86_64 MSVC)` start only when a pull
  request can merge. Platforms no longer runs on pull request pushes;
  `Native platform checks` (`.github/workflows/native-checks.yml`) runs on
  each BuildBuddy status and, once `Native and acceptance scripts` is green
  on the head commit, no BuildBuddy check has failed and the merge gate
  passes, dispatches Platforms on the branch with `pull_request` set. So
  macOS and Windows run alongside the slower BuildBuddy checks: waiting for
  all of them to go green added about 40 minutes (a median of 43 minutes
  from push to the last BuildBuddy status, against 7 for the acceptance
  check, November 2026). A BuildBuddy check that fails later leaves that run
  going, and the next push cancels it. A pull request that changes only
  documentation (`docs/` and top-level Markdown files) or paths in
  `host_independent_paths` of `scripts/ci/platform_test_profiles.json` (Lean
  sources, Bazel build files and CI task code that only the Linux checks
  read) skips the macOS, Windows and codegen swap jobs: the plan sets its
  `native` output to `none`, the jobs report as skipped, and `Platform
  validation complete` accepts that, so the CI gate does not wait for them.
  Add a path to that list only when no macOS or Windows job builds or runs it. The run tests `refs/pull/<n>/merge`,
  as pull request runs did, and reports both required checks on the head
  commit; until then they show as expected and the pull request cannot
  merge. A new push starts over when its own acceptance check goes green. To
  start them by hand, run Platforms from the Actions tab on the branch with
  profile `pr`, `checkout_ref` `refs/pull/<n>/merge` and `pull_request`
  `<n>`.

The native executable cases are shared with `aspect acceptance test-native-host`;
Use `aspect ci test-native-executables` on macOS. Windows CI runs
`scripts/windows/test-native-executables.ps1` with the Cargo-built compiler.
Linux retains general source-macro, formatting, proof, and workspace tests.
The native lanes no longer compile or run the entire workspace, Lean proofs,
Clippy, generic acceptance scripts, or doctests. Tests for other host-sensitive
features must be added explicitly to these lanes when needed; platform-neutral
coverage on Linux does not prove those features work on other systems.

PR, scheduled, manual, and release-candidate platform runs use the same native
OS selection. The release workflow still requires the two Linux statuses and
successful native checks for the same immutable SHA; `full` identifies the
release workflow profile, not a full workspace rerun on each native OS. The
workflow publishes nothing. A planning failure, failed test, or wrong checkout
fails the corresponding required check.

## Runner disk

BuildBuddy reuses workflow runners between runs, disk included. Tests write
their scratch roots under `/tmp` (Bazel sets no `TMPDIR` for tests), and the
replay job builds the Logos42 checker there. A killed or failed run can
leave those files behind. Each BuildBuddy action runs
`aspect ci reclaim-disk`, which removes earlier runs' temporary files
and runs `bazel clean` when less than 20 GB is free. The Bazel test steps log
free space every two minutes. The replay step removes its temporary
checker when it exits.

## PR test tiers

`Test all targets` builds the workspace and runs the tests, Clippy and
rustfmt on every run, except the corpus differentials (`test/self_host_*`,
tagged `self_host` by `tools/bazel/defs.bzl`): since together they passed
BuildBuddy's one-hour limit (#1519), the codegen swap point and backend
differentials (also tagged `self_host_codegen`, by the name prefixes in
`_SELF_HOST_CODEGEN`) run as the `Self-host codegen differentials` check (the ones in
`_SELF_HOST_CODEGEN2`, tagged `self_host_codegen2`, as `Self-host codegen
differentials 2`, since one check took 3397 s on 2026-12-08; on a GitHub
runner the checks took 59 to 88 minutes (#6803), so `native_walk*` and
`walk_state` (`_SELF_HOST_CODEGEN4`, tag `self_host_codegen4`) run as `Self-host
codegen differentials 4` and the `codegen_*` tests of
`crates/vesper-codegen-swap-test` (`_SELF_HOST_CODEGEN3`, tag
`self_host_codegen3`) as `Self-host codegen differentials 3`),
those tagged `self_host_part2` (by the prefixes in `_SELF_HOST_PART2`) as
`Self-host differentials 2` (#1882), those tagged `self_host_part3` (the
`ir_*`, proof, verify, Lean extraction and Stage 2 input differentials, by the
prefixes in `_SELF_HOST_PART3`) as `Self-host differentials 3`, except
`self_host_proof_lens` (tagged `self_host_part4`, by `_SELF_HOST_PART4`), which
runs nightly in `self-host-scheduled.yml` (it outgrew an hour of its own, even with eight shards, on 2026-12-07; no BuildBuddy check runs it), `check_pact`, `check_effects`,
`check_data`, `check_fip` and `checked_*` (tagged `self_host_part6`, by
`_SELF_HOST_PART6`) as `Self-host differentials 6`, the `lsp_*`, `native_*` and
`place_ir*` ones (tagged `self_host_part5`, by `_SELF_HOST_PART5`) as
`Self-host differentials 5` (part 4 is the nightly, so the numbers skip it), and
the rest as `Self-host differentials`, each on its own runner. The tests of `crates/vesper-hybrid` and
`crates/vesper-cli-tests` (tag `hybrid_tests`) run as `Hybrid driver tests`: they
wait for the `hybrid_driver` compile and were the tail that took `Test all
targets` past the hour (#5809). `crates/vesper-aura-gtk` runs as `Aura GTK
tests`: Bazel builds GTK 4 from source for it, which was 25 minutes of tail
after every other test of `Test all targets` had finished, so that check leaves
the crate out. The self-host checks print every
target's time (`--test_summary=short`); rebalance the four non-codegen checks
by moving prefixes between `_SELF_HOST_PART2`, `_SELF_HOST_PART3`,
`_SELF_HOST_PART4`, `_SELF_HOST_PART5` and `_SELF_HOST_PART6`. The Stage 2 port builder
differential (`test/stage2_builder`, tagged `stage2_builder`) alone ran past 50
minutes, so its six shards run as `Stage 2 builder differentials` and
`Test all targets` leaves them out (#5809). That check skips `hybrid_driver`
(`VESPER_PORT_SKIP`), whose two Stage 2 builds (the gate builds each port twice
and compares them, with no Rust compiler, S5 of #6801) take about an hour or
more together; `stage2-builder-scheduled.yml` runs it nightly (#6318). The Stage 2 gate
(`crates/vesper-stage2-gate`, tag `stage2_gate`) runs as `Stage 2 gate tests`,
its `seed_runner` (tag `stage2_runner`) as `Stage 2 runner tests`, and the port
harness's `stage2_executable` (tag `stage2_executable`) as `Stage 2 executable
test`: their memory reservations ran them one at a time after the rest of `Test
all targets` and took it past the hour, and each of the two long runs needs most
of an hour on its own runner. The one Rust compile that outgrows
a BuildBuddy executor, `hybrid_driver` (about 11 GB resident), is built in each
check's own VM (`heavy` in `vesper_port_object`), where it used to be killed
on the executors. `Test all targets` downloads remote outputs as local actions need
them and excludes the Bazel test targets tagged `lean_replay` from its
build and test selection. `Native and acceptance
scripts` runs the acceptance scripts, the Lean model audit and, when
selected, the tagged replay tests on its own runner.
It builds `//:vesper_shipped` with
`--//tools/bazel:stage2_default_objects=false`: the ports of
`STAGE2_OBJECTS` come from `//:bin/vesper`, byte-identical to the Stage 2
port builder's objects, which `Stage 2 builder differentials` checks. Built by
the Stage 2 chain, the 77 or more objects (each 2 to 4 minutes, behind a
bootstrap that queued for up to 15 minutes) took this check past the hour on
`#5718` (#5809). Both status checks
remain required for merge and release.

The BuildBuddy checks run on pull requests and on a schedule (`17 */2 * * *`
UTC, against the newest main commit), not on every push to main. Main takes
about 8 merges an hour and each merge started seven workflows of up to an hour,
so main runs queued every other check behind them on the shared executors
(#5809); the cancel-on-push setting that came first left main with no finished
run at all while merges kept landing. A main commit has a BuildBuddy result only
when a scheduled run lands on it; release validation reads these statuses on the exact
candidate SHA, so cut a release from a commit a scheduled run has checked. A newer push still cancels the older BuildBuddy
run of the same action on every pull request branch
(`allow_concurrent_runs_on_branches: []` in each action).

The serial Stage 2 chain (`Stage2Self`, `Stage2SelfB`, `WasmtimePrecompile`,
`Stage2PortBuilder`, `WacPlug`) runs in the check's VM under `rbe_build`
(`.bazelrc`), not on the executors: six remote hops in a row each queued for 400
to 940 s on 2026-12-05 and took every check that builds a Stage 2 port object
past the hour (#5847). The per-port `VesperLibStage2` actions stay remote.
Cargo build scripts (`CargoBuildScriptRun`) run there too: one build script sat
unscheduled behind the executor queue for over 1000 s while nothing else was
left, and the cap killed Native (#5893). They link and compare a prebuilt
object, so they take seconds.
Draft pull requests don't start the BuildBuddy checks (`skip_drafts`); marking
one ready does.

A `heavy` Vesper object (`hybrid_driver`, a 12 GiB compile of about 1000 s) is
built once, in the exec configuration, and forwarded by `vesper_exec_object`
(`tools/bazel/vesper_port.bzl`). The Cargo build script of `vesper-hybrid` needs
it there, and the binary and tests need it in the target configuration, so
before #5901 "Test all targets" compiled it twice, one after the other: the
18 GiB local budget fits one 12 GiB action at a time.
The divergent `hybrid_driver` object, a second such compile that no test reads, is
tagged `hybrid_tests` and built by `//crates/vesper-hybrid:divergent_objects_build`
in "Hybrid driver tests", so "Test all targets" does not build it (#5905).

The Lean replay has a BuildBuddy check of its own, "Lean replay" (#6216): the
model validation (`ci check-lean-models`), the certificate replays and the Lean
replay tests, which "Native and acceptance scripts" used to run after its
acceptance tasks. On 2026-12-06 they did not fit the 30 minutes Native had left:
four replay tests were still running at the one-hour cap on every scheduled main
run and on every pull request touching a replay trigger. "Lean replay" runs on
the same triggers and Bazel flags as Native, and is part of release validation
and of the BuildBuddy checks that must not fail before Platforms starts. A
ruleset that requires checks by name needs "Lean replay" added.

A cold "Lean replay" (replay tests missing from the remote cache) hit the cap on
#6171's head with 6 of 20 tests done: each Lean audit needs about 6 GiB, so the
28GB VM's 18 GiB `ci_tests` budget ran three at a time. The hosted tier caps a
runner at 32 GiB, so the replay is split over two checks, "Lean replay" and
"Lean replay 2". `VESPER_REPLAY_PART` (`1/2`, `2/2`) makes `ci test-lean-replay`
run every other target of the sorted list, and `VESPER_REPLAY_LOCAL_RESOURCES`
(`memory=24576`) lifts its budget after `--config=ci_tests` to four 6 GiB slots
on the 32GB VM. "Lean replay" also runs the model validation, the receipt export
and the certificate replay (18 minutes cold), and "Lean replay 2" the other half
of the tests. A ruleset that requires checks by name needs both names. The
reservations themselves are unchanged. The slow targets `lean_ir_ast` and
`oracle42_acceptance` are pinned to part 1 (`_TWO_PART_PINS` in
`.aspect/logos-ci.axl`); on the first split the interleave put the three slow
targets in part 1, which hit the hour with 6 of 10 tests done.

The five `generator_state_certificate` Lean checks once each outlasted the hour,
even with all five shards running at once (#6256), and ran only in a nightly
GitHub Actions job. Since their source proofs stopped lexing with `cbv` (#6358)
they take about 84 s together in one shard, and they are back in the regular
Lean replay checks.

The Lean/Logos replay tests include `lean4lean_*42`, `logos42_acceptance`,
`oracle42_acceptance`, `resource_oracle42` (those three in
`crates/vesper-oracles`) and `resource_model42`. They run on every scheduled `main` run and on pull requests
that touch paths in `.aspect/lean-replay-scope.axl`. Put `[ci full]` in a
PR commit message to force a replay. The replay step queries the tagged
test labels and builds only those targets and their dependencies.

If the scope script cannot read the diff, it runs the replay suite. A
regression in a skipped replay test shows up on the next `main` run; treat it
like any red main. When you add a test that reads new Lean-facing inputs, tag
it `lean_replay` only if those inputs are in the trigger list.

## The CI gate

Branch protection requires one status, `CI gate` (#6189). The `CI gate`
workflow (`.github/workflows/ci-gate.yml`, `aspect ci gate` in
`.aspect/ci-gate.axl`) runs on every commit status and every finished
run of a workflow that checks a pull request, and posts `CI gate` on the
commit:

- It waits for every GitHub Actions run of the commit started by a
  `pull_request` or `push` event, and for Platforms runs dispatched for it.
  `Linux checks` is one of them, so a pull request that adds, splits or
  removes a Linux job changes what its gate waits for, with no ruleset change.
  Only the newest run of each workflow counts, so a rerun replaces a
  cancelled run.
- A commit from before BuildBuddy was retired (#6781) still has a
  `buildbuddy.yaml`; the gate also waits for each of its actions, which report
  commit statuses. A commit without the file expects none.
- It fails as soon as any of them fails, stays pending while any is unfinished,
  and passes when all have passed. Its description names the checks it is
  waiting for or that failed.

It runs from main's copy of the workflow and task, and reads a legacy commit's
`buildbuddy.yaml` only as data. `workflow_run` must name the workflows it
follows. Add a new workflow with a `pull_request` or `push` trigger to that
list; `aspect ci tests workflows` fails until you do. Release validation
requires `CI gate` on the candidate SHA. A run reports as one workflow, so the
gate stays pending until every job of `Linux checks` has finished; each job's
own check run shows its result sooner.

## Linux checks on GitHub runners

The Linux test checks run in `.github/workflows/linux-checks.yml` on
GitHub-hosted `ubuntu-24.04` runners (#6781). They ran on BuildBuddy Workflows
until its hosted runner quota ran out and its self-hosted executors went
offline (#6759), and each job keeps its BuildBuddy action's name:
`Test all targets`, the `Self-host differentials` and `Self-host codegen
differentials` splits, the `Stage 2` checks, `Hybrid driver tests`, `Aura GTK
tests`, `Lean replay` and `Lean replay 2`, and `Native and acceptance scripts`.

- A runner has 4 vCPUs and 16 GB, against 8 vCPUs, 25 to 32 GB and remote
  execution on BuildBuddy, so `--config=gha` gives local tests 4 CPUs and
  11 GiB and nothing runs remotely. `aspect ci prepare-runner` frees about
  30 GB of disk and swaps the image's 4 GB swap file for one as large as `/mnt`
  holds (about 13 GB), so a test that peaks past 11 GiB pages instead of being
  killed. A test that reserves more than 11 GiB runs alone.
- A job may run 6 hours, GitHub's cap, where BuildBuddy cut a run at one hour.
  Per-target times print with `--test_summary=short`; split a job when it
  nears the cap.
- Bazel reads and writes BuildBuddy's remote cache when the repository secret
  `BUILDBUDDY_API_KEY` is set, and falls back to the GitHub Actions disk
  cache without it (`.github/actions/bazel`). Nothing executes on BuildBuddy.
- The merge gate is the first step of every job: a pull request that cannot
  merge yet runs no CI. Drafts do not run; marking one ready does. Main is
  checked every two hours, not per merge. A newer push cancels the older run.
- `Native and acceptance scripts` ends by starting Platforms (macOS and
  Windows) for the pull request, as `Native platform checks` did from BuildBuddy
  statuses (#1479): once acceptance passes and no other Linux job has failed.

## Affected targets on pull requests

On a pull request branch, each Linux test job (`aspect ci bazel-tests`,
`.aspect/affected-tests.axl`) runs only the targets in its patterns that
depend on a file the branch changed, found with `bazel query rdeps` from
the merge base with `origin/main`. The lane's tag filters still apply. A lane
with nothing affected passes without running Bazel. A selection that holds
no test the lane runs passes too: Bazel's exit 4, no tests found, counts as
a pass.

The whole lane runs instead:

- on main and scheduled runs;
- when a commit message on the branch has `[ci full]`;
- when the branch changes something every target can see: `MODULE.bazel`,
  a `.bazelrc`, any `.bzl` file, `tools/bazel/`, a `Cargo.toml` or
  `Cargo.lock`, `linux-checks.yml`, `lean-toolchain`, or the runner's own
  tasks (`_EVERYTHING_FILES` in `.aspect/affected-tests.axl`);
- when the selection cannot be worked out: no merge base, a failed query, or
  a changed BUILD file whose package does not load.

A changed BUILD file, or a deleted file, starts the query from every rule of
its package. A test that reads a file outside its Bazel inputs is invisible
to the query. Declare the file in `data`, or put `[ci full]` in the commit
message.

## Narrow integration and Anvil container lanes

Anvil (`@vesper/anvil`, manuscript Chapter 26) runs black-box wire-compatibility
suites against real third-party protocol containers (such as Apache Kafka KRaft,
PostgreSQL 17, NATS JetStream, and Lavapipe/Vulkan software ICDs) only in the
dedicated narrow integration workflows rather than in default pull-request unit
shards:

- Container images must be pinned by immutable OCI `sha256` manifest digest in
  `Loom.toml` (`[[test.anvil.service]]`); mutable floating tags (`:latest`) are
  rejected before container startup.
- On rootless Linux runners (`ubuntu-24.04` with Podman or Docker Engine), each
  Anvil fixture group allocates an isolated bridge namespace or distinct host
  ephemeral loopback ports (`ServiceGroup::endpoint`) and waits on the declared
  readiness probe (`tcp_Banner` or HTTP health endpoint) before test workers
  start.
- Bazel sandboxes disable outbound network fetches during test execution; CI
  workflows pre-load or mirror pinned OCI tarballs into the runner's local image
  store before invoking `vesper test --anvil`, and `Cargo.toml`/`Cargo.lock`-only
  pull requests skip these lanes until merge to `main`.
