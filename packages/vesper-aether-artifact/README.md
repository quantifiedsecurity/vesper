# Verified artifact page reads

`@vesper/aether-artifact` reads one 4 KiB page of a content-addressed
artifact on Linux, macOS and Windows. The caller supplies the raw path,
the validated length, the page offset, the blob budget and the 32-byte
artifact digest, and owns the output buffer. The host calls are in
[`@vesper/aether-artifact-host`](../vesper-aether-artifact-host/Loom.toml).

On Linux and macOS, `read_artifact_page` opens the final path component with
`O_NOFOLLOW`,
`O_NONBLOCK` and `O_CLOEXEC`. It checks the same descriptor before and
after reading. Both checks require a regular file with exactly one link,
no write permission bits and the declared length. The host package reads the
link count from the target's `struct stat`, which the portable
`@vesper-std/fs` file identity omits.

On Windows it opens a reparse point as itself with a share mode that admits no
writer, and requires a file with exactly one link, the read-only attribute and
the declared length.
[`tests/executable/aether-artifact`](../../tests/executable/aether-artifact/src/main.ves)
checks these refusals on each host.

The reader checks for premature EOF and one extra byte. It hashes the
entire owned buffer with the artifact-blob domain of
`@vesper/loom-cas-codec`, using Loom's existing BLAKE3 implementation.
Only then does it copy the requested 4 KiB to the caller. Failed calls
leave the output unchanged. The descriptor closes on every return path
after open. The allocation ceiling is 16 MiB plus the EOF probe.

## Verification

The reader links the static BLAKE3 objects used by Loom, which the
evaluator cannot load, so its check is an executable.

```
vesper check packages/vesper-aether-artifact
vesper build tests/executable/aether-artifact -o aether-artifact
./aether-artifact
```
