# @vesper/loom-tlog

The transparency log of a package registry, in the [C2SP](https://c2sp.org) formats: `signed-note`, `tlog-checkpoint`, `tlog-cosignature` (`cosignature/v1`) and `tlog-tiles`. Signatures are Ed25519 and hashes are SHA-256, both from `@vesper/crypto`. The package does no input or output: the caller fetches the checkpoint and the tiles it names.

## Verifying

* `new_policy(origin, log_vkey, threshold)` and `add_witness(inout policy, vkey, operator_group)` say which checkpoints count. Keys are verifier key strings, `<name>+<8 hex key id>+<base64(type || key)>`, with type `0x01` for the log and `0x04` for a witness.
* `open_checkpoint(note, policy)` gives the `Checkpoint` (origin, size and root) of a note that the log signed and that witnesses of at least `threshold` operator groups cosigned. Witnesses of one operator group count once, through `@vesper/loom-quorum`.
* `inclusion_tiles(index, size)` and `consistency_tiles(old_size, new_size)` name the tiles a proof needs, and `tile_path` gives each tile's path below the log's URL. `add_tile` collects the fetched bytes in a `TileSet`.
* `verify_inclusion(checkpoint, index, entry, tiles)` checks that `entry` is entry number `index` of the checkpoint's tree.
* `verify_consistency(old_size, old_root, checkpoint, tiles)` checks that the checkpoint's tree extends the one the caller trusted last. The caller keeps that size and root.

Every refusal raises `Fail[TlogError]`.

## Appending

`MemoryLog` holds a log in memory for a test registry: `append` adds an entry of at most 65,535 bytes, `log_tile` and `log_entry_bundle` give the bytes of `tile/<L>/<N>` and `tile/entries/<N>`, `sign_checkpoint` writes a signed checkpoint and `cosign_checkpoint` adds a witness's cosignature. `seed_vkey` gives the verifier key of a 32-byte seed.

## Limits

* Key names are printable ASCII without spaces or `+`, at most 200 bytes.
* A note is at most 65,536 bytes with at most 128 signature lines.
* A policy holds at most 64 witnesses, each with its own public key.
* ML-DSA cosignatures and ECDSA log keys are not read: their signature lines are ignored like those of any unknown key.

## Tests

`tests/executable/loom-tlog` checks roots, proofs, tile paths and a cosigned checkpoint against values from Go's `golang.org/x/mod/sumdb` packages, and lists mutants in `mutants.json`.
