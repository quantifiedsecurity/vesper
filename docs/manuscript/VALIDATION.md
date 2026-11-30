# Manuscript publication checks

The checked-in PDF was regenerated from the under-review manuscript using Typst 0.15.1 and bundled fonts. The current review status and outstanding technical findings are recorded in [REVIEW-STATUS.md](REVIEW-STATUS.md).

`verify.py` passed for the 16 November 2026 editorial revision: 223 pages, Parts I–VIII, Chapters 1–42, Appendices A and B, 294 bookmarks, 530 links, 160 preserved code blocks, and seven embedded font subsets. It found no missing text glyphs, checked-margin overflows, or sparse body pages under its current line-count and height thresholds. The verifier also checked that named theorems in explicitly cited Lean listings exist, without checking their signatures or proofs.

These are publication checks, not an audit of language rules, examples, proofs, implementations, security claims, or the completeness of spill-page detection.

## Surface syntax revision, 29 November 2026

Typst 0.15.1 compiled the revised manuscript with bundled fonts. The local Aspect publication check verified 267 pages, 43 chapters, 334 bookmarks, 672 links, 182 preserved code blocks and eight embedded font subsets. It reported no layout errors. Section 2.3 records proposed language changes for owner review.

The rebuilt PDF passed the same publication checks after Section 2.2 was updated for integer bitwise compound assignment and omitted handler return clauses.

After the core `while` grammar was added, the PDF passed publication checks with 267 pages, 334 bookmarks, 671 links and 182 preserved code blocks.

The `if let` and `while let` revision kept the same publication counts and reported no layout errors.

The `.vsys` revision for `@link_name`, omitted function results and named wire field lengths kept the same publication counts and reported no layout errors.

The `<<=` and `>>=` grammar revision passed the same publication checks.

The Boolean negation revision kept the same publication counts and reported no layout errors.

After the scripting chapter and the raw and indented multiline string rules were combined, the PDF passed publication checks with 273 pages, 348 bookmarks, 678 links and 186 preserved code blocks.

The `.vsys` target-condition revision kept those publication counts and reported no layout errors.

The shared escape grammar kept the same publication counts and reported no layout errors.

The wrapping addition, subtraction and multiplication grammar passed publication checks with the same counts.

The named region capacity grammar kept the same publication counts and reported no layout errors.

The wrapping shift grammar passed publication checks with the same counts.

The lossless, modular and checked cast grammar passed publication checks with 274 pages, 348 bookmarks, 678 links and 186 preserved code blocks.

The saturating arithmetic grammar passed publication checks with the same counts.
## Anvil insertion

Chapter 26 adds Anvil integration planning and black-box testing. Typst 0.15.1 produced a 272-page PDF with 44 chapters, 341 bookmarks, 700 links, and 187 code blocks. The Aspect verifier reported no layout errors. The insertion preserved all existing listings, manuscript anchors, and website guide URLs.

The Vesper planner and black-box suites passed 20 tests. Separate consumer packages ran the planner example and exercised live subprocess truncation and timeout cleanup on Linux.

The standalone Anvil runner discovered and executed a public-API consumer package, continued after a failed suite, and gave distinct unsupported and required-service failure statuses. The Vesper OCI verifier accepted the pinned byte sequence and rejected a changed byte sequence.

A loose integration suite used a development-only process dependency. The staged consumer rejected a private import with `E0112`, ran the next file, and removed its staging directories. The production manifest was byte-for-byte unchanged.

Six container adapter tests passed. A Vesper mock of the Podman CLI exercised service acquisition, health-check failure, loopback port export to a real consumer test, cleanup after a suite failure, and refusal of rootful operation. Podman was unavailable in the verification workspace.

The Aspect Anvil regression passed 29 package tests and ran both public consumer suites. The checked-in Podman fixture verified digest mismatch rejection, rootful refusal, service cleanup on success and failure, and strict CI refusal when a service runtime is unavailable. The strict integration command also passed for the Anvil package.

The Anvil regression emitted eight JUnit reports with valid XML and matching case counts. The reports distinguished suite failures, readiness failures, a local unsupported service, and a missing service in strict CI. A strict run continued to a successful project after an invalid project and emitted one report for each.

Anvil captured service logs before removing containers after a failed suite, health check, and startup in the compiled Podman fixture. A separate run with rootless Podman 5.4.2 and a locally built pinned image emitted a JUnit failure and the startup stderr, then removed the container. The workspace does not delegate cgroups to the rootless user, so the memory-limited service could not start.

The Vesper verdict-key tests checked the effect of each identity field, OCI digest order and count, and rejection of host-loopback, unverified isolation, and hardware-counter runs. An evaluator test and a compiled consumer matched a reference vector computed with `b3sum`. The current runner continues to disable verdict caching.

The strict Aspect command rejected a two-service plan requiring 18,433 MiB against its default 18,432 MiB ceiling and reported both values in JUnit. The compiled Podman fixture checked rejection before any runtime call, invalid budget handling, and admission of a 320 MiB project under a 320 MiB ceiling.

The compiled service fixture exercised the legacy port and two named ports, a 1,250-millicore quota, rejection of ambiguous endpoint names, and cleanup after a non-loopback mapping. Rootless Podman accepted the CPU quota and created both loopback mappings. The workspace cgroup restriction still prevents live service startup.

The native Vesper TCP probe connected to a loopback listener and matched a banner split across reads. The runner admitted a live banner, timed out a silent listener, and removed the mock container lease. The Aspect regression exercised the selected named port, missing probe, invalid port name, and failed readiness cleanup.

The Anvil fixture reaped a dead runner lease before creating services and preserved live and foreign leases. A separate rootless Podman test used an owner process terminated with SIGKILL and verified that only its tagged container was removed. The host still blocks startup of memory-limited rootless services.

The Linux watchdog survived SIGKILL of the runner process group and reaped the fixture container before another run. A separate rootless Podman test verified removal of the dead owner’s tagged container while preserving the live owner’s container.

Both Anvil planning commands produced parseable JSON without a container runtime. A two-service plan reported 1,344 MiB and `resources:memory:1344`, while malformed service port configuration produced an error and no plan.

Anvil path selection followed local transitive, development, and consumer package dependencies, including a dependency cycle and a deleted path. In a two-project Git fixture, a shared dependency change ran only its consumer. A separate root `Cargo.lock`-only commit selected no projects.

Anvil preserved two failing suites’ same-named replay capsules, their keys, and their original suite paths after staging cleanup. An unchanged capsule from a manifested suite was excluded. `vesper replay` authenticated an archived capsule and replayed all three retained records.

A staged Anvil consumer passed the compiler’s differential engine check. The direct runner and strict Aspect task both killed a mutation in a project-relative production dependency. A weaker fixture let the mutation survive and returned failure without changing the production file. Anvil rejected conflicting execution modes before project startup.

A staged Vesper consumer observed only loopback in a fresh Linux user and network namespace. A connection that succeeded in the host namespace was refused inside the launcher. Its effective and bounding capability sets were empty and `NoNewPrivs` was set. The regression also rejected missing or unconfirmed launchers and prevented Podman from starting services in this profile.

Anvil included a 32 MiB scratch quota in its 288 MiB resource plan. The workspace denied rootless tmpfs mounting. Both host-loopback and isolated-network runs failed before invoking the compiler and removed their staging directories. The regression includes an oversized-write check for hosts that allow the mount.

A compiled Anvil artifact consumer matched `b3sum` for a symlinked fixture larger than one read chunk and for the 918,404,072-byte compiler executable. The artifact API resolves an explicit binding and reports a digest for the contents it read.

A staged Anvil suite resolved absolute and project-relative artifact bindings to the same canonical executable, including a symlink and paths containing spaces. The runner rejected reserved or malformed names, missing executables, and directories before starting suites.

The Anvil verdict cache round-tripped a passing record, distinguished an absent key, and rejected a truncated entry. Eight concurrent publishers and eight readers observed complete records in a compiled Linux fixture. Linux lookup also rejected a symlink to a valid record.

A staged Vesper suite ran under Bubblewrap filesystem and network isolation. It read its declared input and could neither write it nor see an undeclared neighboring file. Its private tmpfs rejected a 2 MiB write with a 1 MiB quota. A launcher that emitted no sandbox confirmation failed before the suite ran.

A loose failure and a manifested failure produced fresh replay capsules under Bubblewrap. `vesper replay` authenticated both archives with their preserved keys. The manifested suite’s existing target symlink and stale output stayed intact. A passing suite left no replay archive.

The compiled OCI verifier accepted empty, multi-chunk, and 16,000,001-byte blobs against reference SHA-256 digests. It rejected a wrong size, tampered bytes, an invalid digest path, and a symlink at the blob path. Split SHA-256 updates matched an independent reference across a block boundary.

Anvil verified a directly pinned OCI manifest with a JSON config and tar and gzip layers in manifest order. Independent same-size changes to the config and second layer returned separate digest errors. The regression also checks duplicate required fields, a wrong layer size, and an index supplied in place of an image manifest.

The compiled Anvil bundle API ran rootless umoci inside Bubblewrap on tar and gzip layers. It applied ordinary and opaque whiteouts, released read-only tree entries, and rejected a same-size layer mutation without leaving its staging workspace.

The compiled Anvil launcher ran a pinned BusyBox command with its OCI environment and working directory. A separate Bubblewrap probe checked numeric user and group mapping and rejected a write to the image root. The launcher timed out an eight-second image command at a 150 ms deadline and released its workspace.

A compiled consumer collected a pinned BusyBox command through a running bundle lease and explicitly stopped an eight-second command. A rejected relative launcher returned its idle bundle. The three paths left no bundle workspace or BusyBox process.

A zero-wait poll observed a running BusyBox process, and repeated polls preserved a completed process's exit status. A compiled black-box consumer drained 100,000 output lines while retaining its 32-byte capture limit, then collected the already exited child.

The compiled pod launcher preserved the caller's numeric UID and GID in a separate Linux network namespace. Its child saw only active loopback, empty effective, permitted, bounding, and ambient capability sets, and `NoNewPrivs` enabled. A relative supervisor path was rejected before launch.

A compiled consumer rejected an OCI pod launch on the outside network and released its idle bundle. Two pinned BusyBox images exchanged an HTTP response across separate root filesystems on the verified private loopback. Collecting the client and stopping the server removed both bundle workspaces.

An OCI pod fixture passed TCP connection readiness, timed out waiting for an absent banner, and rejected an invalid probe path. A short-lived service reported its early exit and remained available for collection. A separate high-output run reached its probe deadline and retained exactly the 65,536-byte capture limit. Both fixtures removed the service workspaces.

The pod supervisor started two pinned BusyBox HTTP services and collected both responses from one command on their private loopback. It also reported a command deadline and a second-service readiness deadline. The fixture left no service workspaces or BusyBox processes.

The standard Anvil runner selected the Linux backend for two pinned BusyBox services, exported both named ports, and reported a passing Vesper suite in JUnit XML. A strict run without the pod helper failed before invoking the suite. Killing a live supervisor stopped its compiler command and services, produced a failed suite report, and removed the staging directories, including read-only OCI entries.

A native pod suite fetched responses from two services with scratch alone and with both filesystem and scratch isolation. Both profiles rejected a 2 MiB write against a 1 MiB quota. The filesystem profile denied writes to a declared input and hid an undeclared input. A deliberately failing property archived a capsule that authenticated with `vesper replay`.

The native runner rejected requested CPU quotas with an unset delegation, a synthetic directory, or the real cgroup v2 mount without write delegation. In each case the suite stayed stopped. The successful delegation case requires a writable delegated subtree, which this workspace lacks. The regression can exercise that case through `ANVIL_TEST_CGROUP_ROOT`.

The standalone runner cached a passing isolated suite, reused it with a passing JUnit case, and executed the suite again after a dependency change. Two failures published no verdict. A fresh pass repaired a damaged record. A launcher that failed to confirm isolation could not reuse the verdict.

A two-service suite selected its common Linux namespace backend from different preference lists and reached both pinned services over private loopback. An Aether-only suite generated a resource plan and failed before launch because no Aether runtime was available. Duplicate backend entries were rejected.

Two suites configured with `per_suite_isolated_topic` each launched a private Linux pod and reached both pinned services. Anvil generated plans for `per_test_fresh` and `aether_snapshot_fork`. Strict execution rejected both before launching a substitute backend. An unknown reuse scope produced a manifest error.

A pure suite with two pinned services reused its native pod verdict without rerunning the test command. A same-size change to one service’s OCI config caused the cached run to fail. Restoring the original bytes allowed the verdict to be reused again.

Compiled black-box callbacks wrote scratch fixtures, confirmed the child’s working directory, and removed each private directory after return or an I/O error. The package test rejected both a traversal path and a duplicate fixture name.

A compiled Linux black-box client initialized and shut down `vesper lsp --stdio`. It also timed out on a blocked write to a sleeping child and reaped it. A separate native fixture round-tripped a 1 MiB frame and two consecutive frames, then closed stdin and observed a clean exit.

Three loose Boolean functions ran in three separately launched native pods with two pinned services. Anvil selected overlapping names independently and reported a single false return as one JUnit failure. The same cases retained filesystem isolation when requested. A case-row project was rejected before starting services.

Per-test Linux pods delegated Boolean, Unit, and Result verdicts to `vesper test`. Six pods ran one compiler test each. JUnit reported four passes and two failures, including the deliberate `Err`. The generated selector avoided an existing test with the default wrapper name.

Per-test rootless Podman runs created, started, and removed three separate leases with the compiled runtime mock. The runner retained endpoint bindings and failure logs and reported two passes and one deliberate failure in JUnit. A removal failure stopped the run after one lease, and an unsupported signature prevented container creation. A live two-service Linux namespace run preserved all six compiler verdicts. The Chapter 26 backend description is flagged for manuscript owner review.

The Anvil runner rejected a manifested suite whose ceiling exceeded the configured test ceiling. The regression covered an omitted consumer ceiling, exact foreign-interface names, compatible ceilings, legacy configurations without a test ceiling, and malformed declarations. The Chapter 26 capability description is flagged for manuscript owner review.

Four named Anvil rows used separate service lifecycles with the compiled Podman mock. Both case spellings preserved their original JUnit labels, including overlapping labels and one deliberate assertion failure. Duplicate labels failed before container creation. A live Linux namespace run launched eight separate pods for ordinary tests and named rows and reported five passes and three deliberate failures. The Chapter 26 case description is flagged for manuscript owner review.

Fresh manifested Anvil suites ran six isolated cases on the Podman mock and in live Linux namespace pods. The cases covered a root consumer, a nested consumer, and a loose file. A package-local dependency and fixture, a parent-relative dependency, the native source directory, and named row verdicts survived staging. Each backend recorded one deliberate failure. An excessive capability ceiling and a linked input both blocked service startup. The Chapter 26 staging description is flagged for manuscript owner review.

The Anvil fresh runner isolated bare `@test`, `@test()`, and `// @test` declarations and reported their original names. The Podman mock recorded three separate lifecycles and one deliberate failure. The Linux namespace regression ran eleven cases, including all three marker forms. Attribute options selecting another harness were rejected before service startup. The Chapter 26 marker description is flagged for manuscript owner review.

Anvil prewarming used the compiled Podman mock to check a cold pull, a cache hit, a rootful runtime, a failed pull, and a post-pull digest mismatch. A bad manifest for the second service blocked all runtime calls. An intact native OCI layout passed verification, while a same-size corrupt layer failed. A normal suite still used `--pull=never`. The Chapter 26 prewarming description is flagged for manuscript owner review.

Anvil CI distributed five project plans across two memory-balanced shards with stable path tie-breaking. Aliases, a path containing spaces, reversed input, an empty shard, and invalid plans were checked. The public Aspect command ran only the selected project and wrote a shard-specific JUnit report. The Podman mock and a live thirteen-pod Linux run enforced a marked case deadline and continued after cleanup. The Chapter 26 sharding and deadline descriptions are flagged for manuscript owner review.

The Anvil Build Event Protocol export passed the Aspect regression and decoded against Bazel 9.3.1's published protobuf descriptors for passing, failing, and incomplete runs. The decoded graph closed with the runner's actual exit status. The Chapter 26 reporting description is flagged for manuscript owner review.

Anvil disk reclamation measured real filesystem space at a mock Podman storage root. The regression checked pressure, sufficient space, a missing storage path, and a rootful runtime. Only the stale project lease was removed. The Chapter 26 reclamation description is flagged for manuscript owner review.

Anvil native workspace reclamation preserved live, locked, unrelated, differently delegated, and unconfirmed workspaces. A live rootless pod held its workspace during a sweep. After the fixture runner was killed, a later sweep removed the abandoned workspace. A partial cleanup preserved its lease, so a retry could finish. Normal native runs still released their workspaces and continued after an expired case. The Chapter 26 native reclamation description is flagged for manuscript owner review.

Local Bazel scheduling rejected a project above its memory budget before launching Bazel. Two 256 MiB fixtures ran sequentially under 256 MiB and overlapped under 512 MiB. A scheduled Podman fixture started and released its mock service. Mixed pass and fail and shard selection preserved Anvil JUnit and native Bazel build events. The Chapter 26 scheduling description is flagged for manuscript owner review.

Heavyweight interoperability routing used real Cargo workspace metadata and Git revisions. A transitive SIMD change selected Kafka, a Pulse change selected Vulkan and GTK, and documentation and root lockfile-only changes selected none. Passing captured paths to the selector worked without access to the original revisions. Missing metadata kept the lane eligible. Workflow policy checked the merge gate and the conditions on service setup and tests. The Chapter 26 routing description is flagged for manuscript owner review.

The Vesper Loom decoder matched all 280 tracked manifests byte-for-byte. Adding inline Anvil tables preserved the production JSON for all 279 accepted manifests. The Anvil regression compared inline and overlay memory plans, prepared pinned images from inline settings, checked affected test dependencies, and rejected ambiguous or malformed configuration. The default compiler rejected the disposable probe before a service started. A fixture using the Vesper decoder for preflight also ran a manifested service suite. The Chapter 26 configuration description is flagged for manuscript owner review.

The strict Anvil runner discovered a manifested black-box suite that invoked the selected compiler with an unconsumed linear binding. It observed exit status 1 and matched the `E0302` diagnostic and its scratch-normalized source location. The JUnit report recorded the suite as passing alongside the three existing consumers.

In a live Linux network namespace, the Anvil runner reused a passing verdict with `hardware_pmu = false`. With the declaration set to `true`, two successive runs executed the suite and left the verdict directory unchanged. A quoted Boolean failed before suite execution. The Chapter 26 cache policy description is flagged for manuscript owner review.

The compiler emitted byte-identical production interfaces with and without an Anvil overlay. The focused runner regression rejected an inline development dependency that tried to replace the owning package before any runtime call. A loose consumer imported a public function successfully, and the same runner rejected a private import with `E0112`. The Chapter 26 introduction's configuration summary is flagged for manuscript owner review.

`aspect ci verify-anvil-loom-test-table` extracts the matcher used by Loom's production manifest decoder. Lean verifies that it recognizes exactly `dev-dependencies`, `test-sandbox`, `test-containers`, and `test-artifacts`. Decoder regressions check that a quoted root test-table key leaves production JSON byte-identical and that scalars, nested tables, and unknown keys still fail. The proof from TOML parsing through the published capability projection remains open. This Chapter 26 validation update is flagged for manuscript owner review.

The compiled Podman mock recorded no runtime calls when a later service manifest failed its pin in either shared or fresh execution. The regression failed against the previous runner. A valid suite still started and released its service, and the prewarming regression passed. The Chapter 26 Podman description is flagged for manuscript owner review.

A live Linux namespace pod reported a later bundle's preparation error before waiting for the first service. The previous supervisor reported readiness failure in that fixture. The revised supervisor released prepared workspaces on preparation failure and after a separate readiness failure with a third bundle still pending. The Chapter 26 native pod description is flagged for manuscript owner review.

The live Linux regression collected service output from both native OCI containers in each of three failed fresh cases. A separate failing filesystem-isolated suite recorded the two BusyBox HTTP request lines. A passing suite produced no service log file. The Chapter 26 validation update is flagged for manuscript owner review.

The Anvil workflow policy test checks that OCI tools are provisioned after the merge gate and that the regression selects the live BusyBox fixture. A focused filesystem-isolated regression used a compiler separated from its companion, checked the Cargo build request, and verified the capsule using the real replay executable. The Chapter 26 workflow description is flagged for manuscript owner review.

The KVM host probe failed on a Linux host without `/dev/kvm`. The regression checked a local skip, strict failure, rejection of a non-Boolean setting, and absence of runtime calls in those cases. A focused check covered `ROLE=CI` and used a Vesper fixture to verify admission after the expected probe confirmation. The Chapter 26 KVM requirement is flagged for manuscript owner review.

The PMU host probe could not read counters on the Linux validation host. The focused regression checked a local skip, strict failure, `ROLE=CI` failure, and rejection of a non-Boolean requirement before any runtime calls. It checked JUnit and Bazel build events and used a Vesper fixture to verify admission and cleanup after a successful probe response. The Chapter 26 PMU requirement is flagged for manuscript owner review.

The binary black-box regression exchanged raw bytes through a real child process. It checked NUL and high bytes, preservation of partial reads after a timeout, the cumulative capture limit, and end-of-stream reporting. The same regression exercised the existing compiler LSP exchange and timed-out write cleanup. The Chapter 26 process transport description is flagged for manuscript owner review.

A separate Vesper probe exchanged `ApiVersions` and authenticated with SASL PLAIN over verified TLS against Apache Kafka 4.3.2. The probe encoded the wire requests directly after the compiler reported an `Overflow` declaration collision when importing both Flux and the black-box package.

The Vesper Anvil Kafka suite uses the Flux wire codecs and the same process lease API after separating the pure LSP framing dependency. The normal Aspect task started the SHA-512-checked Kafka 4.3.2 archive in a private Linux namespace. The suite verified the TLS peer and authenticated both clients, observed that an open transaction was invisible, rejected the stale producer's commit, and checked 128 committed successor records and the aborted predecessor batch. The task wrote JUnit and retained the broker log. The Chapter 26 Kafka workflow description is flagged for manuscript owner review.

The normal Vulkan Anvil task passed against Mesa lavapipe with Khronos validation. It submitted a buffer fill, synchronized it to the host, and verified every word of the 256-byte mapping. A separate run with no Khronos layer returned failure and reported the failed prerequisite. The Chapter 26 Vulkan workflow description is flagged for manuscript owner review.

The normal GTK Anvil task passed under Xvfb and a private D-Bus session. GTK exposed the checkbox role, activated the widget, and produced different Cairo pixels when checked. The session started the accessibility bus. The task emitted JUnit and rejected a run with no display session before building or running the probe. The Chapter 26 GTK workflow description is flagged for manuscript owner review.

The Kafka OCI task passed on x86-64 Linux with the pinned Temurin base and the SHA-512-checked Kafka 4.3.2 archive. Anvil admitted one 512 MiB service, verified the OCI layers, ran the SASL/TLS fencing and 128-record case, and removed the pod workspace. Prewarming rejected a same-size modification to the broker layer before startup. An intentionally failing consumer produced a failing JUnit report and preserved the broker startup log. The archive-backed task also passed. The Chapter 26 OCI Kafka description is flagged for manuscript owner review.

Direct `vesper anvil --engines all` runs compared a nullary test and a named row on every compiler engine, with one service lease and one JUnit entry per case. The checks exercised the Podman fixture and live Linux namespace pods with a pinned Kafka image. The normal Aspect integration task also passed both cases on native pods. The Podman fixture confirmed that a fresh mutation run fails before creating a container. The Chapter 26 engine parity description is flagged for manuscript owner review.

The fresh stack-budget run checked native code for three loose cases through the Podman fixture. It passed a 4096-byte budget, rejected a 1-byte budget, preserved a separate assertion failure after passing verification, and reported each case in JUnit. A live Linux pod with `filesystem_read = []` and `--engines all` passed verification and the ordinary test within one lease. These runs used the x86-64 Linux host target. The Chapter 26 stack-budget description is flagged for manuscript owner review.

Manifested stack-budget regressions passed in both the default `src/lib.ves` and the selected `src-linux/main.ves` root. The verifier checked the root function even when a named module declared a function with the same name. A stack annotation in a named module was rejected before container creation. A live Linux pod passed the manifested platform-root case under read-only filesystem isolation with `--engines all`. The Chapter 26 scope update is flagged for manuscript owner review.

The combined budget regression accepted `max_stack` and `timeout_ms` in either order and checked a trailing comma. A one-millisecond deadline failed the stack-budgeted case and released its Podman lease. Duplicate and unsupported options failed before service startup. The Chapter 26 deadline update is flagged for manuscript owner review.

Named-module stack tests resolved exactly one compiler entry through checked HIR. The Podman regression verified a re-exported name in the presence of a same-named root function. Live Linux pods passed both a private case and a re-exported case under read-only filesystem isolation. The symbol reader rejected absent and duplicate markers. The Chapter 26 named-module update is flagged for manuscript owner review.

The loose scalar regression measured zero allocations with the bound `vesper-bench` tool, combined the measurement with a stack limit and deadline, and preserved a separate failing assertion. Missing and silent artifacts failed before assertion execution and released their service leases. The normal Aspect integration command passed the combined gate on a live Linux pod with read-only filesystem isolation. The Chapter 26 allocation update is flagged for manuscript owner review.

The cycle-budget parser regression selected the maximum among four complete single-call PMU windows. It rejected missing or multiplexed counts, the wrong source or entry, and a missing allocation observation when requested. The focused runner regression failed a budgeted case when Linux denied counter access and verified that the assertion was skipped and the Podman service lease was released. With readable hardware counters, the same regression also runs an assertion under both a measured cycle limit and a zero-allocation limit. A live Kafka OCI pod under read-only filesystem isolation confirmed the missing-counter failure and emitted a failing JUnit case after stack verification. This host could not verify the passing hardware path. The Chapter 26 cycle-budget update is flagged for manuscript owner review.

`aspect ci verify-anvil-service-gate` extracts the Vesper service gate used by the runner and checks four theorems with Lean 4.35.0. They cover service readiness, missing services in CI under either local policy, and the two developer outcomes. The hosted Anvil workflow checks the gate before its OCI regression. The capability-projection and host lease correspondence proofs remain open. This Chapter 26 validation update is flagged for manuscript owner review.

`aspect ci verify-anvil-capability-bytes` checks the extracted comparator that Anvil uses to match published capability names. The Lean model accepts only identical byte arrays and accepts identical arrays with sufficient fuel, for lengths that fit in 64 bits. The Vesper comparator splits ranges to bound native recursion depth. The hosted Anvil workflow checks both theorems.

The same task also extracts Anvil's subset check. Lean proves that each published capability in an accepted set occurs byte-for-byte in the supplied ceiling. The runner applies the same check to declared consumer capabilities. A passing result in the model requires the computation to complete within its fuel. The Vesper subset check still returns the index of the first missing capability. The proof of how Loom derives the production ceiling and published projection from manifests remains open. This Chapter 26 validation update is flagged for manuscript owner review.

## Tempest insertion: 28 November 2026

Chapter 25 adds Tempest to Part IV, including the Nightmare Mode storage model in Section 25.6. The original code listings and anchors remain in place. Typst 0.15.1 produced a 265-page PDF with 43 chapters, 329 bookmarks, 670 links, and 182 preserved code blocks. The verifier reported no layout errors. The HTML reference and all 45 guide pages also generated successfully with existing guide URLs and PDF destinations preserved.

The Tempest package suite passed 29 tests on the Vesper evaluator. A separate consumer package ran the Section 25.5 example, and the compiler rejected a second sync using the same consumed dirty lease with `E0303`.

## Editorial revision: 16 November 2026

The revision clarifies the audience and reading paths, shortens part and chapter summaries, and revises selected dense body explanations. It distinguishes proposed contracts and performance targets from implementation evidence and model proofs. The continuation-fission comparison now states its assumptions and proposal status. These edits do not resolve the open technical findings in `REVIEW-STATUS.md`.

Comparison with the pre-edit source confirmed that all 160 fenced code blocks, 36 inference-rule blocks, 288 document anchors, and 43 external URL occurrences remain unchanged. The supplementary continuation-fission source remains provenance and was not edited. The edition date, normalized source hashes, and PDF metadata in `source-manifest.json` match the revised artifacts.

Typst 0.15.1 compiled the PDF with bundled fonts. Both `test_verify.py` tests passed, and the website build and checks passed with the regenerated PDF. Full-document contact sheets and full-size samples of the introduction, continuation-fission chapter, trait chapter, extraction chapter, and realtime chapter were visually inspected for layout defects. On Windows, the Python checks ran with `-X utf8` to read the Unicode sources consistently.

Integration on 17 November 2026 retained upstream manuscript additions through `b69383e3`, including float semantics, collections, strings, standard-library packages, and builtin-trait status. The combined PDF passed publication QA with 223 pages; all fenced code listings, inference rules, and anchors match the upstream source.

## Earlier implementation and model validation

The records below describe earlier work. The editorial revision did not rerun the compiler or Lean-model suites.

Formal-model validation: Lean 4.35.0 passed `scripts/ci/check-lean-models.sh`, including the repaired ADT and capsule models and new scalar-store strong-update model. The emitted axiom reports contain no `sorryAx`; these checks do not extend the models beyond their stated scope.

The strengthened Appendix A fragment proves evaluation existence, type preservation, fresh allocation IDs, and exactly-once consumption for closed copy-result programs. Lean 4.35.0 checked the new proofs with only `propext`, `Quot.sound`, and `Classical.choice` in their reported dependencies. This is not a proof for the full compiler or surface language.

Implementation regression checks: 18 core unit tests, 16 syntax unit tests, 108 language tests, 14 LSP navigation tests, and all four self-hosted checker suites passed. The self-hosted suites include native execution and repository-wide differential checking; the new explicit-linear scalar-field fixture is rejected by both checkers. These tests are conformance evidence for the change, not an end-to-end compiler proof.

The full Lean-model CI script also passed with `GhostErasure.lean` compiled against a freshly built `MetatheoryAppendix.olean`. Erasure equivalence, non-interference, ghost termination, leak rejection, and failure rejection were kernel-checked. Their reported dependencies are within the same three-axiom allowlist.

The larger operational developments (`MetatheoryFull`, `Metatheory/Closures`, `Metatheory/Polymorphism`, and `MetatheoryPlaces`) passed their Rust-driven Lean kernel checks and exhaustive per-theorem axiom audits. The first three now reject copy typing of scalar wrappers with explicit linear floors; progress, preservation, substitution, handler-state safety, escape prevention, and exhaustion remain checked. The CI model script now includes all four developments.

The finite `ResourceModel42` suite passed fresh compilation, projection and kernel replay of its artifact closure, exhaustive axiom-policy checking, and corrupt/missing/private-constructor/forbidden-axiom controls. The resource-oracle protocol suite passed all 18 tests across the initial run and the corrected fixture rerun; the affine-branch and dynamic-growth fixtures now use copy floors for scalar fields. These results validate the finite model and its proof transport, not a production compiler refinement.

The heap-field strong-update extension and `RefinementPlaces` bridge passed Lean 4.35.0. The latter connects the snapshot postcondition to the effect-place model's `patch`, including composed lenses. Regression theorems cover stale aliases, dependent sibling facts, exact reachable post-states, and physical disjointness. Allocation and linear payload ownership remain outside this proof.

Both `refinement_places_lean` tests passed with the pinned compiler: all theorem declarations in the new refinement modules are audited, imports are freshly compiled, and axiom reports stay within the standard allowlist. The heap model additionally proves execution existence and total correctness for its finite command language.

Upstream integration: pulled `origin/main` through `7783cf2d`, preserved the upstream parser changes and added Lean models, and extended the field-floor correction to the newly added generic `mode_cross` kinding API. Core and syntax unit/integration/doc tests, all 108 language tests, and the merged Lean-model CI script passed. A follow-up pull reported already up to date.

Clock/quotient admission: core tests passed, including six new regressions for delayed linear payloads, ghost forcing, recursive capture/effect restrictions, and exact public-operation proof-status coverage. The extension audit freshly compiled `ClockQuotientSafety.lean` and checked all ten theorem reports. Clocked forcing and rejected counterexamples use no axioms; quotient lifting uses `Quot.sound`. The Rust declaration helper validates caller-supplied statuses, not kernel certificates.

Contention refinement: the heap model now proves sound weakening under arbitrary interference outside immutable locations, stable retention obligations, and the disjunction rejection case. Both extension-audit tests passed after fresh compilation of the model and lens bridge; the revised PDF passed publication QA. These predicates are not yet implemented as a general source refinement checker.

Ordered contexts: the core suite passed with nine mode-crossing tests, including permission contraction, ordinary-context LIFO rejection, shared-linear views, and ordered aggregate fields. The updated unified Lean model and the new ordered trace model passed kernel checking; extension audits cover checker/typing equivalence, prefixes and per-identity conservation. The Rust `LifoState` helper and the Lean trace model still require source-event correspondence.

Capsule admission: the Rust helper requires supplied ownership/isolation facts and rejects ordered obligations. Lean checked all five rejection cases and the strengthened successful-admission theorem, preserving usage while producing portable, uncontended, unordered output. This is an admission check, not a heap graph analysis or a transfer implementation.

Upstream FIP integration: pulled through `e9c731af`, changed the generated `Box[T]` field to inherit its payload mode, and verified affine scalar boxes and linear token boxes. All six FIP tests, 108 language tests, core/syntax suites, and the full Lean-model script passed after integration and capsule changes.

Pulled through `d59349ed` and retained upstream Prism, output-slice, grade, ghost, and SemVer changes. Resolved the Lean CI list conflict by retaining all models. Core and SemVer suites passed after repairing ghost observation, permission splitting, presence separation, and erasure admission; exhaustive cases cover all modes, permissions and presences. The added upstream Prism model also passed Lean.

Resource grades: all 39 SemVer unit tests and nine release-policy integration tests passed, including exact-cost changes, weakening, removal, malformed grades, and serialization. The extension harness freshly compiled and audited all eleven `ResourceGrades` theorems alongside the other extensions. The finite call-tree model proves peak-stack bounds, exact-time non-interference, and preservation of caller cost contracts; it does not establish processor timing or graded-handler soundness. The revised PDF passed publication QA.

All 16 compiler interface-export tests passed after adding exact-grade metadata; ordinary source exports retain the default upper-bound relation. The ghost output-observation regression also passed for both runtime and ghost presences.

Operational ghost composition: both extension audit tests passed after freshly compiling the polymorphic calculus, Appendix A core, and ghost extension. All 20 bridge theorems have standard-only axiom reports. The bridge preserves runtime traces, safety, and per-kind exhaustion while proving finite ghost-only execution; examples cover recursion, stateful handlers, divergence, and rejected ghost leaks/aborts. The manuscript PDF was rebuilt and passed QA.

Typed place composition: both extension audit tests passed with all dependencies freshly built. All 17 `TypedPlaceRefinements` theorems use only the standard axiom allowlist. They connect snapshot postconditions to actual frame/stack writes, retain borrow invariants under the existing overlap premise, and account for every linear payload identity. Regression theorems reject overwriting a live linear root and treating an uninitialized path as a lawful initialized-value lens. PDF publication QA passed.

Simultaneous updates: the fresh extension audit passed with 27 typed-place and nine refinement-lens theorems. Disjoint paired lenses give a combined snapshot postcondition; swaps preserve all identity counts and freshness and match the actual frame setter and machine transition. A two-linear-handle example passes, and aliased paired lenses are rejected. The rebuilt PDF passed publication QA.

Bounded handler grades: the core suite passed (45 unit tests plus its integration suites), including checked additive handler composition and overflow rejection. Both extension audits passed with nine new `HandlerGrades` theorem reports. The finite one-shot handler evaluator agrees with the existing CPS encoding and supports positive operation-clause overhead, early stopping, and skipped post-resumption work on abort. Source inference and combined linear-state grading remain open. The updated PDF passed publication QA.

Proof admission: all 35 CLI unit tests, eight artifact-audit tests, six publication tests, and seven extraction tests passed with Lean 4.35.0. The native-decision regression checks actual generated `_native` axioms and explicit whitelist rejection. A valid unrelated artifact deliberately published under the current source's CAS derivation is rejected; ordinary fresh compilation and cache reuse pass. Cache hits now require fresh compilation and byte equality, followed by kernel replay of the fresh artifact closure. The revised Chapter 8 and rebuilt 212-page PDF passed publication QA. Expected source-contract signatures and native executable correspondence remain open.

Pulled through `db8c0ddd`, integrated upstream public-method parsing with explicit field-floor preservation, and retained benchmark and WAL additions. The syntax suite and both upstream WAL model tests passed; the WAL model is now included in the Lean CI script.

After upstream integration, all 108 language tests, six FIP tests, and 17 interface tests passed. The opening architecture summary now uses the same explicit proof boundaries as Appendix A; the rebuilt PDF passed QA again.

The final routine pull advanced to `dfd92c1f` with non-overlapping grammar framing and Ignis barrier changes. Both affected crate suites passed after integration.

Explicit contract admission: all 35 CLI unit tests, eight standalone audit tests, the private-declaration replay test, and nine extraction tests passed. `--contract-proof` requires complete emitted-contract coverage and kernel-checked wrappers with exact closed contract types. Regressions reject unrelated theorems, changed implementations, missing/unknown bindings, and hidden section-instance hypotheses. The trusted auditor checks Lean expression structure rather than printed type strings. The rebuilt PDF passed publication QA. These checks prove requested partial-correctness propositions of the extracted model under its reported axioms; they do not establish satisfiable preconditions, extraction correctness, or native-code correspondence.

Direct-backend composition: both extension audit tests passed with fresh dependencies and all 13 `CodegenComposition` theorem reports restricted to standard axioms. All three existing verified-codegen Lean/table tests passed, including comparison with the Rust selection table. The new simulation covers finite straight-line streams, abort propagation, and abstract hardware-fault exclusion under reachable-row operand conditions. Examples establish normal addition, overflow short-circuiting, and rejection of an ill-typed continuation. Rust lowering, static discharge of the conditions, control flow/calls, byte encodings, and physical hardware remain open. The PDF passed publication QA, and the routine pull reported already up to date.

Abstract control flow: both fresh extension audits passed, including all 16 `CodegenControlFlow` theorem reports. The interpreter executes branches and jumps from the actual selection table, preserves finite execution prefixes and terminal outcomes under an explicit invariant, excludes abstract faults, and preserves/reflects divergence. A checked infinite loop and an out-of-range branch counterexample exercise the result and its premise. Calls, physical control addresses, frame management, byte encodings, and compiler discharge of the invariant remain open. The PDF passed QA and the routine pull was already current.

Place/polymorphism correspondence: both fresh extension audits passed, including all 22 `PlacePolymorphismBridge` theorem reports with standard-only axioms. The representation preserves kinds and exact handle ownership, getters/setters commute with encoding, and exchange invokes the existing polymorphic preservation theorem directly and under evaluation contexts. A two-handle example and duplicate/uninitialized rejection cases pass. Heap-stored closures, captured borrows, allocation, and source elaboration remain open. The rebuilt PDF passed QA; the routine pull was already current.

Precondition admission: `cargo check --bin vesper`, 35 CLI unit tests, 11 extraction-model tests, and eight standalone audit tests passed. All 12 extraction CLI cases passed across the initial run and corrected test reruns. The new cases cover existential witnesses over multiple parameters, contradictory preconditions, a vacuous false-postcondition proof, unrelated witnesses, hidden section-instance assumptions, missing bindings, and custom-axiom rejection. Each explicit contract proof now requires an exact closed input witness under standard axioms; the general standalone auditor retains explicit custom policies. This establishes model input inhabitation alongside partial correctness, not termination or extraction/native correspondence. The trusted helper compiled with Lean 4.35.0, and the rebuilt 212-page PDF passed QA.

Executable backend validation: both fresh extension audits passed with all 22 `CodegenValidation` and 22 `CodegenFlowValidation` theorem reports restricted to standard axioms. The first validator establishes straight-line operand obligations by propagating and replacing range facts; the second checks finite per-row certificates across branches, jumps, and loop back edges and constructs the operational invariant. Checked examples include aliased writes, frame copies, overflow, a concrete branch result, and an infinite loop. Regressions reject stale facts, unknown operands, forged Boolean ranges, invalid back edges, and invalid branch arms. These are validators of the abstract IR models, not proof of production compiler integration, calls, physical addresses, or native encodings. The rebuilt 213-page PDF passed publication QA. Routine pulls after both chunks reported already current.

Remainder-range completion: both fresh extension audits passed with 25 straight-line validator and 22 control-flow validator theorem reports, all restricted to standard axioms. Successful remainder now preserves the result kind instead of dropping its range fact. The proof handles signed and unsigned bounds; checked pipelines cover aliased destinations and the signed minimum modulo minus one. The dependent control-flow proof remains checked, and the rebuilt 213-page PDF passed QA.

Continuation-fission insertion: the supplied chapter is Chapter 6 in Part I, followed by Pact/Forge as Chapter 7 and the compiler pipeline as Chapter 8. The verifier now requires `range(1, 43)` and the shifted Part boundaries. Source checks confirmed all 156 original code blocks and anchors are preserved and displayed cross-references agree with their target headings; three supplied code blocks were added. Typst 0.15.1 compilation, both verifier unit tests, and publication QA passed after replacing the unsupported `leadsto` symbol and splitting two overwide inference-rule premises. The missing ContinuationFission source citation is explicitly illustrative; no new formal soundness claim was validated by this publication work.

Chapter integration upstream check: pulled through `2e29cd2a`, reapplied the existing Box field-floor fix and regression without conflicts, and removed the task-owned stash after validation. All 11 FIP tests, 108 language tests, eight top CLI tests, and the Chrono package suite passed. The website build and checks also passed with the updated PDF.

Saturating casts: Typst publication verification passed with 274 pages, 348 bookmarks, 678 links, and 186 preserved code blocks. The cast syntax and clamping rules are flagged for manuscript owner review.

Result propagation: seven propagation tests and 32 Wasm tests passed, including lexical failure selection, early returns in functions and closures, and rejection when an early return would drop a linear value. Typst publication verification passed with 274 pages, 348 bookmarks, 678 links, and 186 preserved code blocks. The effect selection and early-return rules are flagged for manuscript owner review.

Let-else bindings: 16 control-flow tests passed, including single evaluation, mutable success bindings, visibility of the old binding in the failure block, and rejection of a failure block that completes. Typst publication verification passed with 274 pages, 348 bookmarks, 678 links, and 186 preserved code blocks. The grammar and scoping rules are flagged for manuscript owner review.

Character and byte literals: evaluator, JIT and both native object targets agreed on Unicode scalar values, exact byte escapes and typed patterns. The rebuilt manuscript passed publication verification with 274 pages, 348 bookmarks, 678 links, and 186 preserved code blocks. The literal grammar is flagged for manuscript owner review.

Numeric suffixes: all 18 integer-width tests passed. The self-hosted parser, AST and checker comparisons covered explicit widths, signed minima, out-of-range patterns and single-rounding binary32 literals. TextMate reported zero mismatches across 1,703 files. The rebuilt manuscript passed publication verification with 274 pages, 348 bookmarks, 678 links, and 186 preserved code blocks. The suffix grammar and rounding rules are flagged for manuscript owner review.

The inherent floating-point bit methods preserved signaling NaN payloads and signed zero in the evaluator and JIT. Both native object targets compiled the same tests. The self-hosted frontend, checker and Place IR comparisons passed. The rebuilt manuscript passed publication verification with 274 pages, 348 bookmarks, 678 links, and 186 preserved code blocks. The primitive path and method rules are flagged for manuscript owner review.

Byte-string tests passed in the evaluator, JIT and Vesper Wasm backend. Both native object targets compiled the tests. The checker rejected attempts to mutate static views, and the self-hosted frontend and typing comparisons passed. TextMate reported zero mismatches across 1,703 files. The rebuilt manuscript passed publication verification with 274 pages, 347 bookmarks, 678 links, and 186 preserved code blocks. The byte-string grammar and storage rules are flagged for manuscript owner review.

Option fallback operators passed evaluator, JIT and Wasm checks for lazy branching, plus native checks for lexical failure dispatch. All eight propagation tests and the self-hosted frontend and AST comparisons passed. Typst publication verification passed with 274 pages, 347 bookmarks, 678 links, and 186 preserved code blocks. The fallback grammar and propagation rules are flagged for manuscript owner review.

Checked indexing passed all 11 element-borrow tests and the Vesper Wasm execution comparison. The self-hosted frontend, AST and checker agreed with Rust. The rebuilt manuscript passed publication verification with 274 pages, 347 bookmarks, 678 links, and 186 preserved code blocks. The checked-index grammar and borrowing rules are flagged for manuscript owner review.

Scoped package paths passed all 14 package-path tests and the self-hosted AST comparison. TextMate reported zero mismatches across 1,703 files. The rebuilt manuscript passed publication verification with 274 pages, 347 bookmarks, 678 links, and 186 preserved code blocks. The package-root grammar and examples are flagged for manuscript owner review.

The optimized Stage 2 driver matched the host checker on the element-view flag for a checked read of a copy value and for a checked write. The Stage 2 package also passed source checking.

Module aliases passed the 14 package-path tests. The Rust and Vesper assemblers agreed on qualified calls, types, constructors and patterns, private access, and duplicate aliases. The rebuilt manuscript passed publication verification with 274 pages, 347 bookmarks, 678 links, and 186 preserved code blocks. The module alias rules are flagged for manuscript owner review.

Leading usage qualifiers passed all 68 backend tests, the bounded Stage 1 checker acceptance suite, and the frontend and AST comparisons. The checker rejected relaxing a linear function field to copy. The rebuilt manuscript passed publication verification with 274 pages, 347 bookmarks, 678 links, and 186 preserved code blocks. The qualifier grammar is flagged for manuscript owner review.

Implicit shared sequence views passed all eight slice tests, the Vesper typing and Wasm checks, and the OS-string view regression. Tests covered generic calls, sequence methods, overlapping loans, and mutation after the call returns. The rebuilt manuscript passed publication verification with 274 pages, 347 bookmarks, 678 links, and 186 preserved code blocks. The call-view rules are flagged for manuscript owner review.

Effect-row aliases passed the Rust syntax suite, both Vesper frontend comparisons, the AST comparison, and all nine propagation tests. The new runtime case exercised lexical dispatch in the evaluator, JIT, and native objects. The editor recovery case rebuilt a selected alias and its consuming function. The site passed its build and link checks, and the 274-page PDF passed publication verification. The effect-row grammar is flagged for manuscript owner review.

Bracketed associated types and lexical model scopes passed all 24 source-trait tests, both frontend comparisons, and the AST differential. The traits example formatted, checked, and returned its expected value under the JIT. The site checks and the 274-page PDF publication verification passed. The grammar and example changes are flagged for manuscript owner review.

Type-prefixed calls and explicit effect-row arguments passed all 112 language tests, both frontend comparisons, and the AST differential. The owner-argument example returned 42 under the JIT and emitted an AArch64 object. The rebuilt site and 274-page PDF passed publication checks. The call syntax changes are flagged for manuscript owner review.

The field-shorthand lint passed all 32 CLI tests and all 12 editor-action tests. The Rust and Vesper lint policies agreed on the focused cases and the repository manifest corpus. The fix preserved comments and an effect alias without a source mapping, and the edited example returned 42. The rebuilt site and 274-page PDF passed publication checks. The lint documentation is flagged for manuscript owner review.

Explicit value arguments passed all 10 tiled-sequence tests, 16 host vector tests, and 112 language tests. The bounded parser, both frontend comparisons, and the AST differential agreed on generic calls and ordinary indices. The standalone Stage 2 package passed source checking. The site and 274-page PDF passed publication checks. The generic-call rules are flagged for manuscript owner review.

Named-field pattern rests passed all 115 language tests, the Rust syntax suite, both frontend comparisons, and the AST differential. The evaluator and JIT preserved the borrowed linear field, the owned case discarded the omitted affine field, and both native object targets compiled the ownership case. The checker rejected an owned pattern that omitted a linear field. The standalone Stage 2 package passed source checking with its explicit syntax restriction. The rebuilt site and 275-page PDF passed publication checks. The rest-pattern rules are flagged for manuscript owner review.

Folded integer constant patterns passed all nine constant-item tests, all 15 value-enum tests, the AST differential, and the package-assembly comparison. The checks covered a constant imported from another package, an overflowing intermediate value, and a shift at the declared width. The rebuilt site and 275-page PDF passed publication checks. The constant pattern rules are flagged for manuscript owner review.

Explicit `in` on scalar and vector intrinsics passed all 20 integer-width tests, all 16 host vector tests, and the Rust and Vesper checker comparison. Exclusive and consuming operand markers still report `E0308`. The rebuilt site and 275-page PDF passed publication checks. The pass-mode documentation is flagged for manuscript owner review.

Mutable conditional patterns passed all 116 language tests, both frontend comparisons, and the AST differential. The evaluator and JIT both returned `(42, 7, 42)` for the branch and loop scope test. The rebuilt site and 275-page PDF passed publication checks. The conditional pattern rules are flagged for manuscript owner review.

The 28 migrated foreign manifests produced identical canonical bytes in all 112 before-and-after comparisons. The Rust and Vesper parsers agreed on the repository corpus and all 4,357 mutations. The filesystem, crypto and Cranelift packages passed source checks. The rebuilt site and 275-page PDF passed publication checks. The foreign declaration examples are flagged for manuscript owner review.

Constant initializer cycle diagnostics passed all 10 constant-item tests and all 15 value-enum tests. The checker rejected direct, indirect and cross-module cycles, including unused constants. The rebuilt site and 282-page PDF passed publication checks. The constant declaration rules are flagged for manuscript owner review.

Named case attributes passed their CLI execution, filtering, duplicate-label and formatter checks. Rust and Vesper agreed on discovery over 4,734 inputs and on 861,775 mutation sites across 12,512 runs. The frontend and AST comparisons and the Rust syntax suite passed. The site and 282-page PDF passed publication checks. The named case syntax is flagged for manuscript owner review.

The `@derive` attribute passed all 13 bounded-generics tests, including a generic struct instantiated in the evaluator, JIT, AArch64 object emitter and Lean extraction. Rust and Vesper agreed on the requests, diagnostics and lowered AST. The Stage 2 package passed source checking. The site and 282-page PDF passed publication checks. The derivation syntax is flagged for manuscript owner review.

Native export attributes passed all eight ABI v3 tests, the Rust syntax suite and the frontend and AST comparisons. The Rust and Vesper export readers agreed on 139 inputs. The foreign library fixture produced identical objects, interfaces and Rust bindings before and after switching to a formatted attribute. A generated Rust binding linked the native object and called the exported generic instance with 42. Both Vesper export packages passed source checks, and the site and 282-page PDF passed publication checks. The export syntax is flagged for manuscript owner review.

The Stage 2 seed runner returned 42 for a named rest that omitted a nested copy field. It rejected unknown fields, omitted linear fields, and a field with a copy qualifier and a linear payload. The rebuilt site and 282-page PDF passed publication checks. The Stage 2 rest-pattern rules are flagged for manuscript owner review.

The standalone Stage 2 compiler selected a named model through a generic call, restored canonical dispatch after the scope, and distinguished equal and unequal values through `@derive(Eq)`. An explicitly typed generic struct also passed Wasm probes for derived equality, ordering, and hashing. The updated seed rebuilt byte-for-byte, and the site and 282-page PDF passed publication checks. The Stage 2 model-scope wording is flagged for manuscript owner review.

The standalone Stage 2 Wasm probe verified that a canonical associated type makes `255 +% 3` wrap to 2 as a `u8`, while a scoped model makes the same expression return 258 as a `u64`. It also exercised unqualified projection in the local binding. The seed rebuilt byte-for-byte, and the updated site and 282-page PDF passed publication checks. The Stage 2 projection wording is flagged for manuscript owner review.

The model-method probe verified that a named model resolves the associated type in its return signature and local annotations through its own binding. The canonical method still used its own `u8` result. The updated site and 282-page PDF passed publication checks. The model-method projection wording is flagged for manuscript owner review.

Transparent type aliases matched between the Rust and Vesper ASTs and survived the word-format crossing. The host JIT and the refreshed Stage 2 seed returned 42 for nested aliases and an imported alias that uses a private type alias in its definition. Stage 2 rejected cycles, incorrect arity, and duplicate parameters. Its seed rebuilt byte-for-byte, and the site and 282-page PDF passed publication checks. The alias grammar is flagged for manuscript owner review.

The standalone Stage 2 Wasm probe returned 42 after reading escaped byte literals through immutable bindings, checked access, and a source helper with a shared slice parameter. The updated site and 282-page PDF passed publication checks. The Stage 2 read-only byte-string rules are flagged for manuscript owner review.

The schema code-generation addition compiled with Typst 0.15.1. A local Python/PyMuPDF check, adapted from the earlier publication verifier for the current 44-chapter structure, checked 290 pages, 364 bookmarks, 753 links, 196 code blocks and eight embedded font subsets, with no layout errors. The Aspect publication check was not run in this environment. The new section is flagged for manuscript owner review.

The standalone Stage 2 Wasm probe returned 42 for a generic call with an implicit shared sequence view and an exclusive argument from a separate field. Stage 2 rejected an exclusive conversion, overlapping arguments, and an exclusive sub-slice of the viewed sequence. The refreshed seed rebuilt byte-for-byte, and the site and 290-page PDF passed publication checks. The call-loan wording is flagged for manuscript owner review.

The Stage 2 borrowed-rest probe returned 42 after inspecting a copy field and then consuming the original object with its omitted linear field intact. Stage 2 rejected the same rest on an owned binding that shadowed the borrowed parameter. The refreshed seed rebuilt byte-for-byte, and the site and 290-page PDF passed publication checks. The borrowed-rest wording is flagged for manuscript owner review.

All 16 host array tests passed. The host and standalone Stage 2 probes returned 42 for a local constant length and for a nested array whose length came from another module. The Stage 2 regression rejected unknown and noninteger lengths and a nested array over the element limit. The refreshed seed rebuilt byte-for-byte, and the site and 290-page PDF passed publication checks. The symbolic array-length rules are flagged for manuscript owner review.
