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

The independent checker is executable and its soundness proof is universal over the receipt bytes. CI audits the transitive axiom dependencies of the acceptance theorems against `propext`, `Classical.choice` and `Quot.sound`. Receipt generation, SAT search and hash collision resistance are absent from the logical argument. Applying the result to Vesper source still relies on elaboration and verification-condition generation. Source operations that discharge a check without emitting a receipt fall outside the stream theorem. The normal native verifier also has a Vesper replay implementation. Its checked source fragments and differential tests cover parts of that implementation. An equivalence proof for every native return path remains open.

## Reproduction

```text
aspect ci test-certificate-replay
aspect ci verify-source-receipt-export
aspect ci verify-native-source
aspect maintenance certificate-inventory -- --functions
```

The replay test uses the production writer for all seven tags and changes the expected root, premises, theory inputs, or record bytes to check rejection. The source test regenerates manifest entries on actual source verification, exercises cached receipts and checks explicit trust admission. The native source gate checks contracts and rejects mutations of production kernel code. The [trusted-code inventory](certificate-kernel-inventory.md) records the boundary and the result of the original under-2,000-line target.
