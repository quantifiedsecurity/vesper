# @vesper/loom-sync

The registry client behind `vesper fetch` (manuscript section 11.3). `sync`
takes a root manifest, the current lockfile and a state directory, and returns a
catalog of the manifest's `path` packages and every registry release they can
reach, with a `releases` row for each. It also lists the source archives of the
releases the lockfile holds, which `fetch_sources` downloads, checks against
their `source_id`, keeps in the content store (`@vesper/cas-store`) and unpacks
(`@vesper/loom-vpkg`) into the workspace's `.vesper/sources`, where
`@vesper/loom-verify` checks them again before a build reads them.

A release is refused unless the registry countersigned its index record, the
transparency log holds it under a checkpoint the witness policy accepts, and,
unless it is tombstoned, the package's signed TUF role lists its `source_id` and
`interface_id`.

A registry delegates one TUF role to each package. The client fetches only the
roles of the packages it resolves, and accepts repositories with up to 32,768
of them.

## State

The state directory holds one directory per pinned root, with the trusted TUF
metadata and the last accepted log head, and a `cache` of tagged HTTP answers.
The client refuses metadata older than what it holds, and a log that is shorter
than the remembered head or does not extend it.

## Test

`tests/executable/loom-sync` serves a signed tree from a loopback server and
copies of it that the client must refuse. `aspect acceptance test-goldens --
tests/executable/loom-sync` runs it.
