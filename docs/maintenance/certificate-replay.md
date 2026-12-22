# Checking a verification receipt

To check the recorded obligations for a Vesper source file, run the following command from the workspace root. It uses the pinned Lean toolchain and the Vesper Stage 2 compiler.

```text
aspect verify source-receipts -- path/to/source.ves
```

Pass `--out NEW_DIRECTORY` to keep the checked manifest and raw evidence. Use `--component FUNCTION` for the cache object containing that declaration, or omit it for a whole-file stream. `--budget SEARCH_FUEL` reproduces the search budget in the cache key. Pass `--receipt path/to/receipt.bin` to check an existing stream against the obligations regenerated from this file. Pass `--allow-trusted DIGEST` for each source axiom you admit. The source verifier checks the declaration digest. The independent checker checks the recorded digests against the caller's own allowlist. With the default empty allowlist an admitted source axiom fails the audit.

For a caller that already has an independently obtained obligation manifest and receipt, use:

```text
aspect verify replay-certificate -- obligations.json receipt.bin
```

The manifest is the statement being checked. It supplies the original clauses or goal, theory declarations, and expected record order and keys. Keep this input under the control of the verification client. A different manifest can ask a different question. The receipt supplies proof evidence or model assignments. A matching hash only selects a record. Acceptance still checks the evidence against its corresponding manifest entry and requires complete consumption of the stream.

## What acceptance establishes

The Lean entry point checks every requested record. For a Boolean goal it checks the exact regenerated clauses for the expression DAG, its root and its explicitly declared axiom roots. Its theorem states that every assignment satisfying those roots satisfies the requested root. For word queries the checker binds the compressed CNF to the original AND/inversion graph and signed root. For an integer obligation it establishes infeasibility of the supplied inequalities. Mixed and datatype obligations check each additional theory clause against the supplied term and atom tables before propositional replay. A model record establishes satisfaction of the supplied formula and cannot discharge a refutation request.

The independent checker is executable and its soundness proof is universal over the receipt bytes. CI audits the transitive axiom dependencies of the acceptance theorems against `propext`, `Classical.choice` and `Quot.sound`. Receipt generation, SAT search and hash collision resistance are absent from the logical argument. Applying the result to Vesper source still relies on elaboration and verification-condition generation. Ordinary `vesper verify` collects the obligation manifest during the same source walk that produces or replays the evidence. It sends each populated stream and the caller's axiom pins to the independent checker before reporting `verified`. A cache hit must pass the same check as a fresh proof. A stream marked incomplete, a missing checker, a rejected record or a verification run with no checked records yields `uncertified`. A package succeeds only after every contracted module succeeds and at least one module supplies checked evidence. The source parser can classify a module as a namespace containing only logic definitions when it has no selected goals, proof functions or admitted axioms. Those definitions are part of the trusted lowering for the modules that use them. Stability mode checks the ordinary baseline before comparing the seeded trials.

The coverage decision is part of trusted source lowering. For example, a native stack-ceiling calculation without a receipt leaves the enclosing run uncertified even if a neighboring Boolean goal has a valid proof. The standalone receipt audit continues to establish exactly the claims in the supplied manifest. Both entry points trust the construction of the source obligations and faithful execution of the Lean checker.

An early return from nested arenas can produce checked evidence for its return value. A loop in the same function can still require native range reasoning. In the `early_arena_return.ves` acceptance fixture, the native verifier preserves `remaining <= n` after a guarded wrapping decrement. The ordinary command reports `uncertified` because the induction step has no independent receipt. The mutation that returns the wrong value is refuted.

## Installed checker

Build the installed native layout with `bazel build //:vesper_shipped` or `aspect ci shipped-compiler -- DIRECTORY`. Keep the sibling runtime and checker with the executable when copying the installation. The packaged WASI CLI calls the certificate component with the manifest, receipt and allowed digest bytes. The native installation runs the same component with the sibling `vesper-receipt-runtime` and `vesper-receipt-checker.wasm` files. The native parent compares the bytes echoed after successful replay with the original in-memory request. A staging file that changes between write and replay cannot certify a different request.

The component has two Lean entry points, each with a soundness theorem. The packaged WASI CLI calls the `check` export, covered by [`Vesper.Kernel.CLI.checkBytes_sound`](../../lean/KernelReceiptMain.lean). The native installation runs the component as a command, which enters at `main`. [`main_sound`](../../lean/KernelReceiptEntry.lean) states that exit status zero means every obligation in the manifest read from the named file is valid and every source axiom it declares is pinned on the command line. [`Vesper.Kernel.CLI.run_sound`](../../lean/KernelReceiptEntry.lean) adds that the checker decides on the values it reads from the two files and that echo mode writes those same values to standard output.

The theorems take file reads and writes to be what Lean's `IO` primitives report. Deployment additionally trusts those primitives, the delivery of arguments and exit status, Lean code generation and its runtime, Lasm's WASI toolchain, the C canonical ABI bridge behind the `check` export, component linking, the installed Wasmtime runtime and the native parent's comparison of the echoed bytes. The native Vesper line inventory excludes these dependencies. The rebuild task pins the toolchain inputs used to generate the distributed component. [Component sources](../../tools/receipt-component/) · [Rebuild task](../../.aspect/receipt-component.axl)

## Reproduction

Use `--coverage complete` with `aspect verify source-receipts` to reproduce an ordinary stream, including obligations normally discharged by native shortcuts. The default `--coverage recorded` also reads earlier cache streams. Complete coverage sends constant bit-vector queries, scoped word assertions and word proof functions through the same model or refutation checks as other word contracts.

For scalar linear integers the model receipt contains the signed coordinates of a point. The kernel checks each original row at that point with unbounded integer arithmetic. For algebraic datatypes the model receipt assigns original terms to a finite table of ground constructor values. The kernel checks argument sorts and result sorts against the independently supplied constructor declarations, checks that children precede parents, and checks all premise clauses at the resulting assignment.

In complete coverage mode, guarded record and `errdefer` contracts record an integer model for the entry assumptions and integer refutations for checked arithmetic and each lowered postcondition inequality on each matching exit. A clause with no matching exit or no lowered inequalities leaves the stream incomplete.

Some source checks still use a native decision without independent evidence. These include structural collection patterns outside the checked update/readback lowering, stack ceilings, ghost ownership, Boolean loop annotations, ring calculations, and integer feasibility involving products or sequence observations. They mark the affected stream incomplete. An unconstrained generic sort needs a declared inhabitant for the ground datatype model to check.

The generic slice fallback used by BTree `at` emits a receipt. Its lowering checks the typed `try_get` operation and both match arms. It assigns an arbitrary Boolean observation to each distinct value origin, including the selected element, and uses the stated index bound to select an arm. The checker replays a model for the bound and a proof that the returned origin agrees with the claimed argument for every observation. Returning a different argument on that arm refutes the postcondition at the Boolean instantiation.

The lowering code determines which source obligations exist. Each checked Boolean or integer postcondition and each datatype branch claim requires a new refutation record. Word verification requires a refutation for every lowered failure condition and records successful allocation bounds as well as failures. Model records and records from earlier clauses do not satisfy these coverage checks. Recognizing a source construct, constructing its obligations and relating the resulting formulas to the source semantics remain trusted.

```text
aspect ci test-certificate-replay
aspect ci verify-source-receipt-export
aspect ci verify-native-source
aspect maintenance certificate-inventory -- --functions
```

The replay test exercises record tags 1 to 7 and changes the expected root, premises, theory inputs or record bytes to check rejection. The source test also covers the integer and datatype model tags, checks cold and cached streams, and checks explicit trust admission. The native source gate checks contracts and rejects mutations of production kernel code. The [trusted-code inventory](certificate-kernel-inventory.md) records the trusted boundary and its line budget.
