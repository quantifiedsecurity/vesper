# Interface comparison and offline package resolution

These commands connect the checked compiler and the Loom libraries. The [manuscript](manuscript/README.md) defines the language and platform requirements.

## Checked source interfaces

```sh
vesper emit examples/interfaces/v1.ves --emit interface --package @example/receipts -o /tmp/receipts-v1.vhir
vesper emit examples/interfaces/v2.ves --emit interface --package @example/receipts -o /tmp/receipts-v2.vhir
vesper semver /tmp/receipts-v1.vhir /tmp/receipts-v2.vhir --json
```

The example strengthens `Receipt` from linear to copy and classifies as a compatible minor change. Export `v3-breaking.ves` with the same package namespace and compare against v2 to see an added `Fail[u32]` requirement classified as major. Breaking and unknown results exit nonzero; `--json` still writes the structured report to stdout. Caller witnesses are descriptions, not compiler-checked source snippets.

Export runs after parsing/checking and before optimization. Its deterministic JSON includes declared public contracts, not source spans, bodies or parameter/local names. Ordinary source declarations are public; `pub` is accepted explicitly for functions, methods, ordinary structs, enums, effects, and their fields. Private visibility and access enforcement are not implemented. Builtins retain reserved `std/core` identities. `--package` supplies an identity namespace, not authenticated namespace ownership.

The `.vhir` suffix here denotes an experimental schema/semantics-versioned source-contract DTO, not a binary ABI, MIF hash, artifact-cache key, proof certificate, or finalized interchange format. Named/latent capability scopes, effectful arrows, captured generic arrows and named enum payloads remain explicit Unsupported contracts; even identical unsupported exports cannot certify compatibility.

### Release-version policy

```sh
vesper semver /tmp/receipts-v1.vhir /tmp/receipts-v2.vhir --old-version 1.0.0 --new-version 1.1.0 --json
```

Supplying both version flags checks whether the proposed release bump covers the actual interface classification. Patch requires at least a patch increase, Minor at least a minor increase, and Major a numeric major increase. Larger bumps are allowed. Unknown interface comparisons always fail, including across a major bump. Without these flags, the command reports only the source-compatibility classification.

Release policy version 1 compares SemVer precedence, so changing build metadata alone is not an increase. It applies the same conservative numeric-component rules to `0.x`; there is no automatic exception for breaking pre-1.0 changes. Prerelease comparisons are explicitly unsupported by this policy. Invalid version strings and unpaired/duplicate flags are errors.

The versioned release report contains the comparison, required/actual bump, acceptance and policy issues. An accepted intentional major release may still require downstream migration: breaking witnesses and required reborrow adapters remain in the report. This does not make it source-compatible or publish the package, and it does not establish source identity, provenance or executable ABI compatibility.

## Package archives

```sh
vesper publish path/to/package --vpkg /tmp/package.vpkg
vesper publish path/to/package --store /tmp/cas -o /tmp/receipt.json --json
```

Given a directory, `vesper publish` reads its `Loom.toml`, runs `vesper check` on the package and builds its `.vpkg` source archive. It uploads nothing and needs no registry. `--vpkg` writes the archive, `--store` puts it into a local CAS directory as a source blob, and `-o` writes the receipt. The receipt has `status: "packaged"`, the package name and version, `source_id`, `archive_bytes`, the list of `files` and the `cas` record; the text output also lists every file, so read it to see what the archive holds.

With a release mode, a directory is also held to the SemVer gate:

```sh
vesper emit --emit interface path/to/package -o package.vhir
vesper publish path/to/package --initial
vesper publish path/to/package --baseline old-package.vhir --old-version 1.0.0
```

The interface holds the public items of the package's own modules and what its root module re-exports, not its dependencies' items. It names each item `<package>::<kind>::<name>`, with the module path in `<name>` as in `@scope/name::fn::module::item`, and a dependency's type under the dependency's package. The receipt adds `interface_id`, `interface_mif` and `semver_gate`, and `--store` also keeps the interface blob. The next release takes this release's `vesper emit --emit interface` output as its `--baseline`. A public trait, a conformance, a generator function, a declaration with a trait bound and any declaration the structured form cannot describe are listed with their written signature (`"declaration": "signature"`). Changing one needs a major release; adding one needs a minor release, except that a new conformance for every type to an existing trait needs a major release. The interface also marks each function that does not grow the heap, whether it writes `eff []` or the package's `capability_ceiling` omits `Alloc`, and letting one grow the heap needs a major release. A declaration whose signature holds a constant expression is listed as `unsupported`: the package can publish with `--initial`, and a later release with `--baseline` is rejected, because an unsupported entry cannot be compared. Private ones leave the interface as it is. With `--solution <Loom.lock>`, a directory's snapshot is checked against its `Loom.toml` and the receipt holds its CycloneDX SBOM in `gates.sbom`. `--advisories` with `--audit-policy` audits that snapshot, refuses a release with findings and puts the report in `gates.audit`. `--olean-root` with `--olean-module` and `--theorem` replays those theorems in the Lean kernel and puts the report in `gates.proof_audit`. `--expected` with `--policy` and `--bundle` checks the builder quorum and puts the report in `gates.attestation`. The expected identity's `source_tree` is the id that `vesper cas put-tree --domain source` gives the unpacked archive. A directory reads its own `Loom.toml` and refuses `--manifest`.

`--as-published` makes `vesper check` and `vesper emit --emit interface` read a package directory as a registry release, as whoever depends on it reads it: its `path` dependencies are not followed, `@vesper-std/` dependencies come from the compiler's catalog, and every other dependency is the release that `Loom.lock` selects under `.vesper/sources/`. A test registry uses it to export a release's interface from the uploaded archive.

The archive is a `ustar` tar stream compressed with zstd. Its entries are regular files in byte order of their paths, with mode `0644` and zero modification time, owner and group, so the same files give the same bytes. `source_id` is `b3v1:source:blob:` followed by the BLAKE3 object hash of those bytes. An archive is at most 4 MiB, and 64 MiB unpacked.

Every regular file under the directory goes in, except:

- files that a `.gitignore` file or the repository's `.git/info/exclude` leaves out, including the `.gitignore` files above the package up to the repository root;
- `.git`, `.hg`, `.jj`, `.svn`, `.lake`, `.vesper` and `.DS_Store` entries, and `*.vpkg` files;
- `target` and `buck-out` directories and `bazel-*` links at the package root;
- directories with a `Loom.toml` of their own, which are separate packages.

The ignore files decide this on their own: git's index and global excludes file are not read, so a file that git tracks in spite of an ignore rule is left out. POSIX character classes such as `[[:digit:]]` in a pattern are refused.

Packing fails on a symbolic link or special file that is not left out, on a path that is not portable (a reserved character or device name, or one too long for a `ustar` header), and on two paths that differ only in ASCII case.

`@vesper/loom-vpkg` also reads archives. `decode` accepts only the canonical form, and `unpack_into` writes it into a directory that does not exist yet, leaving nothing behind on failure. Neither one checks the `source_id`: the caller compares it with the one it expects.

## A test registry in a directory

`@vesper/loom-local` keeps a registry in a directory and serves it to the same machine, so that `vesper fetch`, publishing and yanking can be tried against it. Its signing seeds are fixed and public, the seed of its test identity provider among them: anyone can sign what it signs and sign in as anyone, so it is for testing only.

```sh
vesper build packages/vesper-loom-local -o loom-local --link-search <crypto> --link-search <warp-keys>
vesper build packages/vesper-tool-confine -o vesper-confine   # Linux; keep it beside the compiler
loom-local init /tmp/registry
loom-local publish /tmp/registry path/to/package
loom-local yank /tmp/registry @scope/name 1.0.0
loom-local serve /tmp/registry --port 8787
```

The build links `vesper_crypto_sys` and `vesper_warp_keys`, as [`@vesper/loom-fetch`](../packages/vesper-loom-fetch/README.md) does; `<crypto>` and `<warp-keys>` are the directories that hold them.

- `init` makes an empty registry.
- `publish` packs a package directory as `vesper publish` does, exports the release's interface from the archive, holds it to the SemVer gate, and signs the index record, the transparency log and the TUF metadata. It runs the compiler that `VESPER_COMPILER` names, or the `vesper` beside the program or on `PATH`, under the `vesper-confine` that `VESPER_CONFINE` names or that sits beside the compiler. `--unconfined` runs the compiler with your own rights instead.
- `yank` withdraws a release: it logs and indexes its record again as yanked. New resolutions pass it over, a lockfile that holds it still fetches it, and the version stays taken. There is no way to take a yank back.
- `serve` answers on 127.0.0.1, on port 8787 unless `--port` names another, and prints the `[registries.default]` table for a consumer's `Loom.toml`. A new publication shows without a restart.

The commands above change the directory itself and ask for no token. The tool runs on Linux and macOS and takes one request or command at a time. Only Linux can confine the compiler, so publishing elsewhere needs `--unconfined`. It refuses a release whose interface the compiler cannot export.

### Publishing through the server

A served registry also takes uploads and yanks from accounts that hold a package:

```sh
loom-local grant /tmp/registry alice @scope/name
loom-local serve /tmp/registry &
export VESPER_ID_TOKEN="$(loom-local login alice)"
loom-local upload http://127.0.0.1:8787 path/to/package
loom-local yank http://127.0.0.1:8787 @scope/name 1.0.0 "a bad build"
```

- `grant` lets an account publish and yank one package. It writes a line to the `accounts` file in the directory.
- `login` prints an identity token for an account, good for 10 minutes, signed by the test identity provider. It asks for no password.
- `upload` packs a package directory and publishes it through the server, which holds it to the same checks as `publish`.
- `yank` with a URL withdraws a release and keeps the reason beside the journal entry.

Both `upload` and `yank` make a key for the one run. They exchange the identity token for a capability token that allows one action on one package for 15 minutes and is bound to the key ([RFC 9449](https://www.rfc-editor.org/rfc/rfc9449) DPoP), and prove possession of the key on every request. A yank also carries its reason as a statement signed with the key. The clients speak only to `http://127.0.0.1`.

| Endpoint | Does |
| --- | --- |
| `POST /v1/auth/oidc/exchange` | Gives a capability token for an identity token |
| `POST /v1/publish/begin` | Opens an upload |
| `PUT /v1/publish/upload/:id` | Takes the archive |
| `POST /v1/publish/commit` | Publishes it: 201, 409 for a taken version, 422 for a refused release |
| `POST /v1/packages/@scope/name/version/yank` | Yanks a release |

The server remembers the proofs it has taken until it stops.

## Running a program confined

```sh
vesper-confine [--read PATH]... [--write PATH]... [--env NAME]... [--cpu SECONDS] -- PROGRAM [ARG]...
```

`vesper-confine` (`@vesper/tool-confine`) runs a program on input that a stranger wrote. The program and every process it starts can read and run only what is under the `--read` paths, change only what is under the `--write` paths, open no socket, reach into no other process and see only the environment variables that `--env` names. `--cpu` bounds the processor time of each process. `PROGRAM` is a path. If the program cannot be confined or started, the command exits with 125 and runs nothing.

It needs Linux with Landlock on x86-64 or AArch64. It does not bound memory or the number of processes, the program shares the host's kernel, and signals stay inside the confinement only on Linux 6.12 and later.

## Offline resolution

```sh
vesper resolve examples/loom/Loom.toml --catalog examples/loom/catalog.json -o /tmp/Loom.lock --json
```

The catalog supplies local manifest/version metadata; the command selects concrete versions and validates the returned solution with `@vesper/loom-calculus`. No registry queries, downloads, builds, macros or package code execute. The root manifest defaults to `Loom.toml`; `--catalog` is required. `--features a,b` requests root features and `--max-decisions N` bounds search. Only `-o` writes a lockfile; otherwise the command reports its result without writing one.

Successful JSON output is `{"status":"resolved","solution":...}`. Solver errors use `{"status":"error","error":...}` and exit nonzero. Search-budget exhaustion is distinct from an unsatisfiable graph. File/argument parsing errors are reported on stderr. The output lockfile is a schema-versioned exact `Solution` snapshot containing manifests, selected features and system versions. It is not a signed registry lockfile or a trusted artifact derivation.

Lockfiles are written via a temporary file and atomic replacement after successful resolution and serialization. Staging names have a fixed short prefix independent of the destination filename, so a valid maximum-length output name remains usable. A resolution or temporary-write failure leaves an existing lockfile intact. As with the standalone calculus, capability checks validate declared metadata, not actual compiler-body authority. Package-qualified authority analysis and provenance verification remain separate integration gates. Unsupported optimization/attestation/vetting policies fail closed rather than being reported as enforced.

The resolver uses bounded deterministic backtracking. It has no CDCL or Max-SMT engine, no performance targets and no external trust services.

## Read-only locked resolution

After creating a solution snapshot with `resolve -o`, check it without resolving again:

```sh
vesper resolve examples/loom/Loom.toml --catalog examples/loom/catalog.json --locked --lockfile /tmp/Loom.lock --json
```

`--locked` reads `Loom.lock` in the current working directory by default; `--lockfile` chooses another input path. It never writes or replaces the snapshot, and a missing snapshot is an error. It cannot be combined with `-o` or `--max-decisions`, and `--lockfile` requires `--locked`.

Validation checks the current root manifest and requested features, every selected manifest's exact metadata against the local catalog, native versions, and the complete dependency/capability graph. It recomputes the reachable feature closure from the request rather than trusting features embedded in the snapshot. Extra roots, unused packages/native selections and injected features are rejected. A valid older selection remains pinned when the catalog gains newer versions; no search is performed.

Successful JSON output is `{"status":"locked","solution":...}`. Invalid or stale snapshots return an error with kind `locked_mismatch`, distinct from a failed search's `unsatisfiable`. Invalid catalog/manifest inputs and unsupported policy remain `invalid_input` and `unsupported_policy`. Structured validation errors use the existing `{"status":"error","error":...}` envelope with zero search decisions. Argument, file and JSON parsing errors go to stderr. Failed validation leaves all files untouched.

Locked validation checks consistency with supplied local metadata. It does not authenticate that metadata, verify package source bytes, audit compiler authority, execute builds or establish provenance. The snapshot format is the experimental exact `Solution` DTO described above.

## Guarding declared permissions during resolution

```sh
vesper resolve examples/loom/Loom.toml --catalog examples/loom/catalog.json \
  --baseline /tmp/Loom.lock -o /tmp/Loom.lock --json
```

`--baseline` is an opt-in guard on a fresh resolution. The existing snapshot is read and validated first; the candidate is resolved normally, then compared before any output is written. Both graphs must have the same nonempty root identities. Successful guarded JSON includes `upgrade` alongside `status: "resolved"` and `solution`; ordinary resolution without the flag is unchanged. `--baseline` cannot be combined with `--locked`.

The guard rejects added required capabilities, widened package/dependency ceilings and relaxing `forbid_unsafe_ffi`, including grants on edges whose current target is pure. It compares each reachable package, so moving `Net` from one dependency to another is detected even if the root's total remains unchanged. Typed capability identities are compared exactly. Reductions and new pure dependencies are allowed; native-version changes alone do not count as authority changes. Unreachable selections do not grant authority, but both entire snapshots must still pass structural validation.

A rejected comparison exits nonzero, returns `capability_escalation` or `upgrade_mismatch` plus the structured upgrade report in JSON mode, and preserves existing output bytes. Invalid baseline graphs produce `invalid_baseline`; file/JSON parsing errors use stderr. The guard checks the proposed result rather than searching for an older alternative. It has no override flag.

This checks declared local metadata, not compiler-body authority, interface SemVer, source provenance, version progression or binary ABI. A caller-supplied baseline is not authenticated. The command performs no builds, package code or tests; it is not an automatic update or publish policy.

## Inspecting the package graph

```sh
vesper graph /tmp/Loom.lock
vesper graph /tmp/Loom.lock --package @example/math --invert --json
vesper graph /tmp/Loom.lock --dot > /tmp/loom.dot
```

`graph` reads `Loom.lock` by default and validates the entire snapshot before displaying it. No catalog, source compiler, search or build execution is involved. Use `resolve --locked` first when you need to check that the snapshot still agrees with a current manifest/catalog.

The default view includes all reachable packages and native requirements. `--package @org/name` follows that package's dependency closure; adding `--invert` follows its dependents instead. Cycles terminate and shared dependencies appear once. Native requirements of the displayed packages remain visible. Unknown or unreachable focus packages are errors. Unreachable package/native selections in an otherwise valid snapshot are reported separately and excluded from the graph.

Text output shows versions, features, declared ceilings, required capabilities and dependency constraints. Required capabilities are the calculus's conservative union of declared metadata across the complete reachable graph; filtering the view does not recalculate them over a smaller subgraph. They are not an audit of compiler-body authority.

`--json` emits a schema-versioned report with `status: "graph"`, `basis: "declared_metadata"`, the direction/focus, original snapshot roots, visible package/native nodes and edges, and unused selection lists. Dependency records retain their original `dependent`/`dependency` identities in both directions. `--dot` emits deterministic Graphviz DOT with distinct Vesper/native node identities; `--invert` reverses its arrows. The two output flags are mutually exclusive.

Invalid snapshots and unknown focus packages produce nonzero exits with structured errors in JSON mode. Arguments, file reads and JSON parsing errors use stderr. No output files are created or rewritten by this command; use shell redirection to save its output. Report schema 1 is an inspection format, not an interface fingerprint, authenticated SBOM or provenance certificate. Graph inspection does not enforce resolver trust or optimization policy.

## CycloneDX inventory export

```sh
vesper sbom /tmp/Loom.lock > /tmp/vesper-bom.json
```

`sbom` emits CycloneDX 1.6 JSON by default; its input defaults to `Loom.lock`. It validates the complete snapshot before producing any output and includes only reachable Vesper/native components and their direct dependencies. Shared dependencies appear once, cycles remain graph edges, and every dependency reference resolves to an emitted component. Valid unused selections are disclosed in metadata properties.

Deterministic generic Package URLs preserve Vesper namespaces, reserved `std/*` identities, native identity domains and SemVer build metadata. The document records active features, declared/required capability metadata, edge budgets, FFI policy and native requirements as namespaced properties. Free-form license text is preserved without claiming SPDX-expression validation. No random UUID, timestamp, fabricated source hash or installed-system inventory is added.

This is a standard-format inventory of supplied declarations, not an authenticated source SBOM, CVE scan, ABI check or compiler authority audit. Native identities still use the local catalog's SemVer model, not Debian/RPM versions. Generation performs no network calls, builds, code execution or file writes. Invalid snapshots, malformed JSON and option errors exit nonzero on stderr without a partial BOM. Use `resolve --locked` beforehand to check current manifest/catalog consistency.

Interface schema version 1 uses language-semantics version 2 for checked integer arithmetic (`vesper.arith.checked/1`). An export with language-semantics version 1 (wrapping arithmetic) compares as Unknown, even against another such export. Changing the version field does not change its semantics; export the source again.
