# Chapter 1 review

**Owner review required** for the [Typst specification](content.typ), its evidence table in Appendix A.1 and these review notes. [Tracking issue](https://github.com/robot-head/vesper/issues/7802) · [Validation requirements](VALIDATION.md)

An open item requires additional implementation or proof. A recheck requires independent verification. A checked item has evidence for the stated criterion. Publication and whole-program claims require separate verification.

| Gap | Status | Evidence and outstanding requirement |
| --- | --- | --- |
| 1 | Open | Connect aggregate and inherited restrictions to parser output, scope operations, method resolution and every crossing. |
| 2 | Open | Relate disjoint path lenses and joined loans to machine bounds and byte offsets on every path. |
| 3 | Open | Derive scoped access coverage and independence through layout, lowering and scheduling on every backend. |
| 4 | Open | Extend handler and CPS correspondence to arbitrary captures, state and scheduler cancellation. |
| 5 | Open | Verify target allocation, evidence spills, aliases and unwind paths against the actual switch images. |
| 6 | Open | Establish general qualifier inference, source encoding and translation to circuits beyond ground calls. |
| 7 | Open | Derive exchange authorization, path accuracy and representation from dependent calls and heap permissions. |
| 8 | Open | Prove checked ghost relevance, termination and trace preservation through each backend. |
| 9 | Open | Connect the monadic extractor and lawful lifting lemmas to arbitrary accepted programs. |
| 10 | Open | `graph_local_iteration` connects decoding, binding, spill state, drop registration and field-tree copying through the next local index. `spill_allocation` and `spill_start_report` reach the zeroing loop and prove slot descriptor alignment and preservation of earlier slots. The concrete stores, address binding and physical placement remain open. `single_build_agreement` proves agreement between direct and general straight-line construction. Compose all allocator, register and builder paths through lowering for arbitrary requests, including dynamic ones, preserving results, charges and alignment. |
| 11 | Checked | §1.1 identifies the borrowed idea for each of six research streams and links primary sources, including independent mutable values and lexical handler capabilities. |
| 12 | Open | Relate all return, failure and cancellation edges to scheduler arrivals with the actual operation, scope and owners. |
| 13 | Open | Establish complete capture and owner resolution at every suspension, including aliases into mutable state. |
| 14 | Checked | Stage 2 runs the inferred callback with disjoint projections (42) and rejects the overlapping metrics loan with E0301. |
| 15 | Open | Derive Forge grant tables and host transitions across transitive builds, macros, editors and execution. |
| 16 | Checked | §1.2 distinguishes forgetting, destructor panic, pinning and disjoint field loans. The Aeneas comparison identifies backward functions and the point at which updates become visible. |
| 17 | Checked | §1.3 restricts Theorem 2 to typed terminal runs with a copy result and no exposed user effects. The open model treats returned obligations separately. |
| 18 | Open | Prove linear exhaustion for compiled programs with general indices, latent effects and actual execution evidence. |
| 19 | Checked | §§1.3–1.4 distinguish owned obligations, stationary loans, typed reapers and caught failure with matching ownership at the join. |
| 20 | Open | Show that schedulers and drivers supply valid frames, leases and completions on every supported target. |
| 21 | Open | The lookup, parser, event, editor, infix and cast proofs cover extraction and field updates. The negation check still needs correspondence to integer classification. Prove full grammar, contextual token and recovery equivalence through the reference parser, export and execution. |
| 22 | Open | Derive the effect graph and coverage for compiled bindings, callbacks, host imports and downstream effects. |
| 23 | Open | `scheduled_snapshot` links the generated visit queue to the committed graph for decoded inputs with valid storage. Authenticate layouts and identities, establish release coverage and prove emitted ABI correspondence. |
| 24 | Open | Establish self-hosting and executable refinement across all release artifacts. |
| 25 | Checked | The executable WAL entry returns zero only if all seven cases pass. The generated `emitted_examples` proof and the Stage 2 probe both check that result. |
| 26 | Checked | Stage 2 rejects `examples/rejected/error_unwind.ves` and the lost local owner with E0402. The outer ticket survives a caught failure (42). Skipping its move fails at the join with E0309. E0301 identifies the overlapping loan. |
| 27 | Checked | `append_contract` and `emitted_append` cover definite flush failure. Abort consumes the transaction, releases the page and recycles the payload. |
| 28 | Checked | The maximum count refuses the write before flush. Its predecessor increments successfully. `append_contract` proves the increment over natural numbers. |
| 29 | Checked | `append_contract` preserves the prior index and count on all modeled errors. Only success publishes the payload and increments the count. |
| 30 | Checked | The §1.4 listing matches the executable source. Kernel replay checked `crc_correspondence`, `append_contract`, `emitted_append`, `emitted_handler` and `emitted_examples` against freshly extracted Lean. Machine-code correspondence remains open under 18 and 24. |
