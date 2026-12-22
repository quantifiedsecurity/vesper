# CI platform lanes

CI has three parts:

- **Linux checks** (`.github/workflows/linux-checks.yml`) run the workspace
  tests, lints, Lean replays and acceptance tasks on GitHub-hosted Linux
  runners.
- **Platforms** (`.github/workflows/platforms.yml`) runs host-specific tests
  on macOS AArch64 and Windows x86_64 MSVC, and the port harness on Linux.
- **CI gate** (`.github/workflows/ci-gate.yml`) sums every result for a
  commit into one status, `CI gate`, which branch protection requires.

Narrow integration workflows (Anvil, Kafka, Vulkan and GPU on lavapipe, Aura
GTK under Xvfb, scalable vectors under QEMU, the website and others) run
alongside them.

Every workflow run that tests or builds anything [waits for a manual
approval](#manual-approval) before it takes a runner.

## Manual approval

Each workflow starts with an `approval` job that calls
`.github/workflows/ci-approval.yml`, and every other job needs it. That job
belongs to the `ci-approval` GitHub environment, so GitHub holds the run,
without a runner, until a reviewer approves it: open the run and choose
**Review deployments**. One approval releases every job of the run. Each
workflow is a run of its own, so a pull request push needs one approval per
workflow it starts, and Platforms, which Linux checks start, needs another.

Matt approves runs. Claude may approve the runs of a pull request that is ready
to land, and no other run.

The environment is a repository setting, under [Settings,
Environments](https://github.com/robot-head/vesper/settings/environments):
`ci-approval` with **Required reviewers** set and **Prevent self-review** off,
since the reviewer also starts runs. The approval job reads the setting and
fails the run when the environment requires no reviewer.

- A run that nobody approves keeps `CI gate` pending, never passed. A rejected
  run fails it. GitHub fails a run that waits 30 days.
- Merging without CI takes the administrator bypass of the `main` ruleset
  (`gh pr merge --admin`).
- A newer push to a pull request cancels its waiting runs. On main, a waiting
  run holds its workflow's concurrency group, where there is one, so later
  runs queue behind it; cancel it to test a newer commit.
- `CI gate` needs no approval, because it only reports. Release validation,
  which is dispatched by hand, asks for approval where it calls Platforms.

## Linux checks

Each job runs on an `ubuntu-24.04` runner (4 vCPUs, 16 GB). Its first steps
are the merge gate, then `.github/actions/linux-check`, which runs
`aspect ci prepare-runner` (frees about 30 GB of disk and adds a large swap
file, so a test that peaks past 11 GiB pages instead of being killed) and
`aspect ci reclaim-disk`. Bazel uses `--config=gha`: local tests share 4 CPUs
and 11,264 MiB, and nothing executes remotely. A job may run 6 hours.

| Job | What it runs |
| --- | --- |
| Test all targets | Build-file sync check, Cranelift dependency checks, `aspect ci check-sh7-compiler`, and every Bazel test except the tags the other jobs own |
| Self-host differentials | Tests tagged `self_host` |
| Stage 2 gate tests | `aspect ci tests wasm-probes`, `aspect acceptance test-wasm-probes`, `aspect acceptance test-stage2-fixed-point`, `aspect acceptance test-stage2-runner --seed`, `aspect acceptance test-native-objects`, and tests tagged `stage2_gate` |
| Hybrid driver tests | Tests tagged `hybrid_tests` |
| Lean replay | `aspect ci check-lean-models`, the source receipt export, `aspect ci test-certificate-replay`, and half of `aspect ci test-lean-replay` |
| Lean replay 2 | The other half of `aspect ci test-lean-replay` |
| Native and acceptance scripts | The acceptance tasks (`aspect acceptance test-*`), the certificate line budget and `aspect ci verify-native-source`; then it starts Platforms for the pull request |

The test jobs run `aspect ci bazel-tests` with `--test_summary=short`, which
prints each target's time; split a job when it nears the limit.

Linux checks run on pull requests (not drafts; marking one ready starts them)
and every two hours on main. A newer push to a pull request cancels its older
run.

### The merge gate

`.github/actions/merge-gate` (`aspect ci merge-gate`) is the first step of
every job that runs on pull requests. A pull request that cannot merge yet
gets no CI: when its base is not `main`, its branch carries another open pull
request's commits, or it conflicts with `main`, the gate cancels every Actions
run for that push and fails with the reason. Push again once the parent has
merged.

The gate also rejects a pull request that changes the generated
`docs/maintenance/rust-census.md` together with anything else. Status changes
go in `.aspect/rust-census.axl`, and the report is regenerated with
`aspect maintenance rust-census` in a pull request of its own.

### Affected targets on pull requests

On a pull request, each Bazel job (`aspect ci bazel-tests`,
`.aspect/affected-tests.axl`) runs only the targets in its patterns that
depend on a file the branch changed, found with `bazel query rdeps` from the
merge base with `origin/main`. The job's tag filters still apply. A job with
nothing affected passes without running Bazel, and so does one whose selection
holds no test it runs.

The whole job runs instead:

- on main and scheduled runs;
- when a commit message on the branch has `[ci full]`;
- when the branch changes something every target can see: `MODULE.bazel`, a
  `.bazelrc`, any `.bzl` file, `tools/bazel/`, a `Cargo.toml` or `Cargo.lock`,
  `linux-checks.yml`, `lean-toolchain`, or the runner's own tasks
  (`_EVERYTHING_FILES` in `.aspect/affected-tests.axl`);
- when the selection cannot be worked out: no merge base, a failed query, or
  a changed BUILD file whose package does not load.

A changed BUILD file, or a deleted file, starts the query from every rule of
its package. A test that reads a file outside its Bazel inputs is invisible to
the query: declare the file in `data`, or put `[ci full]` in the commit
message.

### Lean replays

The Lean and Logos replay tests (tagged `lean_replay`, including
`lean4lean_*42`, `logos42_acceptance`, `oracle42_acceptance`,
`resource_oracle42` and `resource_model42`) run on every scheduled main run
and on pull requests that touch a path in `.aspect/lean-replay-scope.axl`.
Put `[ci full]` in a commit message to force them. If the scope task cannot
read the diff, it runs the replays.

Each Lean audit needs about 6 GiB. `VESPER_REPLAY_PART` (`1/2`, `2/2`) makes
`aspect ci test-lean-replay` run every other target of the sorted list, so the
two jobs split the work; `_TWO_PART_PINS` in `.aspect/logos-ci.axl` pins the
slowest targets to part 1. When you add a test that reads new Lean-facing
inputs, tag it `lean_replay` only if those inputs are in the scope list.

## Platforms

Platforms runs on pushes to main, nightly, on merge queue groups and by
dispatch. Pull requests do not trigger it directly: once
`Native and acceptance scripts` passes and no other Linux job has failed, that
job dispatches Platforms on the branch with `pull_request` set, and the macOS
and Windows jobs report on the pull request head. Never start Platforms by
hand (`AGENTS.md`); leave hand dispatches to a maintainer.

| Job | What it does |
| --- | --- |
| Plan platform coverage | `aspect ci plan-platform-workflow` and `aspect ci choose-platform-ports` decide which native jobs and port shards run |
| Stage 2 vesper object (Linux for macOS / Windows) | Builds the arm64 Mach-O or x64 COFF object of `packages/vesper-cli` on Linux with the Stage 2 exe builder (`.github/actions/stage2-cli-object`, `aspect ci build-stage2-cli-object`) |
| macOS (AArch64) | Links `target/stage2/vesper` (`aspect ci link-stage2-cli`), then runs the host-specific tests |
| Windows (x86_64 MSVC) | Links `target/stage2/vesper.exe` (`scripts/windows/link-vesper-exe.ps1`, static CRT), then runs the host-specific tests |
| Vesper ports compiler | Builds `//:vesper_shipped_compiler` once for the shards (`.github/actions/shipped-compiler`) |
| Vesper ports (Linux n/N) | The port harness (`aspect acceptance test-port-harness`), sharded by `scripts/port-harness-plan.json` |
| Platform validation complete | Requires the jobs above, accepting the ones the plan skipped |

The native jobs run only host-specific coverage, with Cargo and the linked
`vesper`:

- macOS: the direct-fiber ABI tests, the Pulse runtime and its kqueue
  host-driver and pool tests, the host replay of `@vesper/loom-tuf` (snapshots
  under the system symlinks of the temporary directory, sockets, locks), and
  Mach-O executables built and run on Apple silicon
  (`aspect ci test-native-executables`).
- Windows: the direct-fiber and IOCP suites, the Pulse runtime and its IOCP
  host-driver and pool tests, and COFF
  executables linked with MSVC (`scripts/windows/test-native-executables.ps1`).
- Both: the Quarry store's disk bindings (`tests/platform/quarry-device`): the
  directory lock, reads, writes, length changes, durable flushes and the
  recovery of a committed record through `@vesper/quarry-durable`.
- Both: the `@vesper/mapfile` file mappings (`tests/platform/mapfile`), built
  and run with the linked `vesper`.
- Both: the export ABI tier from `scripts/port-abi-plan.json`, which links
  Vesper-compiled Mach-O or COFF objects into Rust, so it depends on the
  host's object format and calling convention.

Every step after the link sees the linked `vesper` as `VESPER_PORT_COMPILER`
and runs it as `VESPER_NATIVE_BINARY` for the executable checks.

A failed check does not skip the ones after it. Each step after `vesper`
starts runs while the job is not cancelled and the link succeeded, and the job
fails if any step fails, so one approved run reports every check.

A pull request that changes only documentation, or only paths listed in
`host_independent_paths` of `scripts/ci/platform_test_profiles.json`, skips
the macOS and Windows jobs. Add a path to that list only when no macOS or
Windows job builds or runs it.

The port shards run on main, nightly and manual runs. A dispatch for a pull
request sets the plan's ports to `none`, and the shard jobs are skipped. On a
manual `pr`-profile run, `aspect ci port-harness-selection` picks the ports a
change can affect: a change inside crates outside the compiler's dependency
closure runs only those crates' blocks and their dependents', and any other
change runs every port. When a shard passes about 35 minutes, move a shard
boundary or add a shard in `scripts/port-harness-plan.json`.

Main runs of Platforms are never cancelled and run one at a time. A newer
dispatch for a pull request branch cancels the older one.

## The CI gate

The `CI gate` workflow (`aspect ci gate`, `.aspect/ci-gate.axl`) runs on every
finished run, unless it was cancelled, of a workflow that checks a pull
request, and posts `CI gate` on the commit:

- It waits for every GitHub Actions run of the commit started by a
  `pull_request` or `push` event, and for Platforms runs dispatched for it.
  Only the newest run of each workflow counts, so a rerun replaces a cancelled
  run.
- It fails as soon as any of them fails, stays pending while any is
  unfinished, waiting for approval or skipped as a whole (Linux checks on a
  draft), and passes when all have passed. Its description names the checks it
  is waiting for or that failed.

`workflow_run` in `ci-gate.yml` must name every workflow it follows. Add a new
workflow with a `pull_request` or `push` trigger to that list;
`aspect ci tests workflows` fails until you do. Release validation requires
`CI gate` on the candidate SHA.
