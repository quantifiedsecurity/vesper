# Verified artifact page reads

On Linux x86-64, `vesper-port` routes the snapshot map's CAS reads to
`@vesper/aether-artifact`. The Rust caller supplies the object path as
raw Unix bytes, the validated length and page offset, the blob budget
and the 32-byte artifact digest. It owns the output buffer. The default
build and other platforms retain the Rust reader.

`read_artifact_page` opens the final path component with `O_NOFOLLOW`,
`O_NONBLOCK` and `O_CLOEXEC`. It checks the same descriptor before and
after reading. Both checks require a regular file with exactly one link,
no write permission bits and the declared length. The Linux x86-64
descriptor includes the native `st_nlink` field, which the portable
`@vesper-std/fs` file identity omits.

The reader checks for premature EOF and one extra byte. It hashes the
entire owned buffer with the artifact-blob domain of
`@vesper/loom-cas-codec`, using Loom's existing BLAKE3 implementation.
Only then does it copy the requested 4 KiB to the caller. Failed calls
leave the output unchanged. The descriptor closes on every return path
after open. The allocation ceiling is 16 MiB plus the EOF probe.

## Verification

Set `VESPER_PORT_COMPILER` to the compiler under test. The native tests
link the static BLAKE3 objects used by Loom. The evaluator cannot load
those objects.

```
vesper check crates/vesper-aether/vesper/artifact
cargo +1.100.0 test --locked -p vesper-aether --features vesper-port --lib snapshot_port::artifact_tests
cargo +1.100.0 test --locked -p vesper-aether --features vesper-port --test snapshot
bazel test --config=stage2-ports //crates/vesper-aether:port_snapshot_test
```

The ABBA workload opens and verifies the same warm 64 KiB blob each
time and copies its final page. Both implementations use the same Loom
hash routine. Creating the blob is outside the timed windows.

```
taskset -c 6 cargo +1.100.0 test --release --locked -p vesper-aether --features vesper-port,uffd --lib abba_artifact_page -- --ignored --nocapture --test-threads=1
```
