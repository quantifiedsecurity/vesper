# @vesper/loom-os

What the package client asks of the operating system beyond files: sockets, name resolution, clocks and root certificates for `@vesper/loom-fetch`, and locks, owners and paths for `@vesper/loom-tuf`.

`src` is for Linux and macOS and calls the C library. `src-windows` calls Winsock, `crypt32` and `kernel32`. Both have the same public functions, and the bindings are in `sys`.

## Windows

* The roots are the certificates of the `ROOT` store that the TLS client can use.
* Windows adds some roots to that store only when something asks for them. `system_root_for(der, spans, host, limit, pem)` puts a server's chain to Windows' own chain check, which downloads such a root, and names the root only when Windows accepts the chain for that host.
* Files have no owner number or permission bits, so every file reads as the current user's.

## Tests

`tests/executable/loom-fetch`, `loom-tuf` and `loom-sync` cover the package on Linux and macOS. `tests/executable/loom-roots` checks that `system_root_for` names no root for a chain from a private CA or an expired chain.
