# @vesper/loom-tuf

A bounded TUF target verifier written entirely in Vesper. It verifies one target of a TUF repository, read from a local directory pair or fetched over HTTP or HTTPS, and can keep the authenticated checkpoint in a private on-disk store between runs.

Linux x86-64, Linux AArch64, macOS AArch64 and Windows x86-64 are supported. Network fetches go through [`@vesper/loom-fetch`](../vesper-loom-fetch/README.md), whose link requirements a program using this package shares. The package takes its lock, clock and file owners from [`@vesper/loom-os`](../vesper-loom-os/README.md) and uses `@vesper/crypto` for SHA-256 and Ed25519. A state directory must belong to the current user with no group or other access. Windows has no owner number or permission bits to check, so there the directory's access control list is what protects it.

## API

* `verify(request, source)` runs one verification and reports the result. It writes nothing.
* `update(request, source, store)` is the durable form. It loads the checkpoint from the `Store`, verifies, commits the authenticated progress of every step and releases the lock when it returns. A failure part way through keeps the valid prefix; a failed commit returns no target bytes.
* A `Request` names the repository id, the bootstrap root, the target and the `Limits` (file, total and tree sizes, directory and JSON depth, role count, root updates, checkpoint size). `default_limits()` gives the usual ceilings.
* A network verification reads every delegated role the targets lead to. With `Limits.delegations_on_demand` set, it fetches only the roles the search for the target enters, in the order the search enters them, so a repository with a role for every package of a registry costs the same few requests per target. The snapshot and `targets.json` are still read whole, and rollback protection covers every role the snapshot lists.
* A `Source` is `source_local(metadata_dir, targets_dir)`, `source_network(metadata_base, targets_base, connect_ms, io_ms)` or, for tests, `source_script(script)`, which answers a list of expected requests in order.
* A network source's base URLs come from `parse_base_url`, which takes `http` and `https`. An `https` server is verified against the operating system's root certificates, or against the roots `source_trust(source, roots)` sets.
* `Store` is `store_create`, `store_open`, `store_load`, `store_commit` and `store_close`. The directory must be owned by the caller with no group or world access. Opening takes the exclusive lock, which lasts until `store_close` or the end of the process. Commits write a private temporary file, sync it, rename it over the checkpoint and sync the directory.
* The `tuf_*` functions are the pure pieces the loop is built from: the fetch plan, the HTTP framing, RFC 3339 parsing, canonical JSON, role and delegation checks, the checkpoint wire form.

## Behavior

* A local source is copied once into memory: metadata files are kept, target files are counted and the selected target is read again with a ceiling. Links, special files, unsafe names and anything past the limits are refused. A directory ancestor that is a link is refused unless it is a system link: owned by root, in a root-owned directory closed to the group and others (macOS `/var`, `/tmp`).
* A network source resolves the host, connects with a timeout and reads responses bounded by the request limits (`Content-Length` and chunked bodies, no redirects). TLS is 1.3 only.
* A durable network update takes its progress from the store only; a caller-supplied checkpoint is refused.
* The update runs in the calling thread.

## Tests

`tests/executable/loom-tuf` runs 186 recorded verifications (local trees rebuilt on disk with their links and FIFOs, network answers scripted, and the network cases served again over loopback sockets, plain and TLS), each also through the durable path, plus checks of the base URL parser, the store lock, permissions, write failures, process exit and working-directory changes. `tests/executable/loom-tuf-exports` replays 1,241 recorded calls of the pure `tuf_*` functions. Both list mutants in `mutants.json`.
