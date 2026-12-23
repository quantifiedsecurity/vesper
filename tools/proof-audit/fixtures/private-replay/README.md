# Distinct private names in kernel replay

Fixed, handwritten, standalone controls for the proof-audit backend.
`PrivateReplayLeft` and `PrivateReplayRight` each declare
`private theorem ProofAuditPrivateReplay.shared : True` in their own module.
Lean assigns the two declarations different private full names, although
`privateToUserName` gives the same user spelling. The public roots
`ProofAuditPrivateReplay.left` and `ProofAuditPrivateReplay.right` each
reference their own private theorem. `PrivateReplayBoth` imports both modules.

Both private declarations must stay distinct and must be kernel-checked.
Normalizing them to one user name during replay loses a valid environment
identity; checking only the public roots' common proposition `True` would miss
that error. No recursion, unsafe or partial declaration, project axiom,
expected-result input, or generated source template is involved.

[The private replay test](../../../../tests/cli/lean-models/src/audit_private.ves) compiles the fixed
sources, runs the metadata probe below, and audits both public roots through
`vesper proof-audit`. The compiled modules
contain four declarations (two from Left, two from Right, none from Both):
`_private.PrivateReplayLeft.0.ProofAuditPrivateReplay.shared` and
`_private.PrivateReplayRight.0.ProofAuditPrivateReplay.shared` have the same
user spelling `ProofAuditPrivateReplay.shared`, neither is unsafe or partial,
and each public root references its own private declaration.

## Metadata probe

`PrivateReplayMetadata.lean` is a fixed handwritten probe. Run it from a
separate source directory with `LEAN_PATH` pointing to the three-module
artifact root, using `lean --run`, without producing its `.olean` in that
root. It is not part of the audited fixture import closure.

The probe prints a `VESPER_PRIVATE_REPLAY_METADATA_V1:` JSON record with
`schema_version: 1`, `declaration_count`, `modules`, `private_declarations` and
`public_roots`. Counts, full and normalized names, safety flags and each public
proof's private dependency come from the imported `ConstantInfo` records and
proof bodies. It checks that the private full names are distinct, the user
spelling is equal, and each public root depends on a different private
declaration. It does not supply expected answers to the auditor.
