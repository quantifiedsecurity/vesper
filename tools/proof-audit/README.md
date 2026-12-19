# Trusted Lean artifact audit helper

`Audit.lean` is the trusted Lean-side implementation for the local
`vesper proof-audit` driver ([`@vesper/proof-audit`](../../packages/vesper-proof-audit)).
`ModelAudit.lean` reuses it in CI to audit fresh model artifacts, including
the dependencies of every logical declaration, and `GuardReplay.lean` checks
source agreement for the standalone Boolean certificate guards. It does not compile package source files. The driver elaborates this
helper with only the pinned toolchain's library on `LEAN_PATH`, then passes one
JSON request to its `main` function:

```json
{
  "schema_version": 1,
  "root": "/absolute/private/artifact-snapshot",
  "toolchain_prefix": "/absolute/pinned/lean-prefix",
  "module": "Package.Model",
  "theorems": ["Package.Model.property"]
}
```

For direct development testing:

```sh
LEAN_PATH="$prefix/lib/lean" "$lean" --run tools/proof-audit/Audit.lean request.json
```

The helper sets an exact runtime search path, with the toolchain first. It loads
target artifacts without plugins or environment-extension initialization and
constructs an independent kernel environment containing only toolchain imports.
It excludes compiler recursion companions whose safe owners and mutual groups
match their metadata in the same imported module. It replays the remaining
artifact declarations through the kernel and rejects references to the excluded
companions. Other unsafe and partial declarations, toolchain declaration
shadowing, missing or non-theorem requests, and incomplete or changed replay
results cause the audit to fail. Requested theorems must belong to the artifact.

One successful line begins with `VESPER_PROOF_AUDIT_V1:` and contains JSON with
`kernel_replayed`, theorem names/types and actual transitive axiom lists, the
number of checked constants, and resolved imported module paths. Axiom policy
and file and toolchain fingerprinting belong to the driver. A successful helper
result does not mean every axiom is permitted by that policy.

The driver must also reject any Lean `PANIC` output, even if Lean exits
successfully: a broad replay of standard-library differences can print a panic
and still return success, so the process exit status alone is insufficient.
The separate trusted base avoids replaying toolchain constants, but does not
make ignoring panics safe.

This is a bounded local artifact check, not an OS sandbox, authenticated package
certificate, or proof of Vesper compiler preservation. The driver must pin the
executable and toolchain, snapshot and bound artifact inputs, reject symlinks and
unexpected paths, bound process resources/output, and bind the result to the
actual module/toolchain bytes. Plain `#print axioms` or `--trust=0` import alone
does not validate untrusted serialized theorem bodies.
