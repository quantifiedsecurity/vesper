# @vesper/loom-os

What the package client asks of the operating system beyond files: sockets, name resolution, clocks and root certificates for `@vesper/loom-fetch`, and locks, owners and paths for `@vesper/loom-tuf`.

`src` is for Linux and macOS and calls the C library. `src-windows` calls Winsock, `crypt32` and `kernel32`. Both have the same public functions, and the bindings are in `sys`.

## Windows

* The roots are the certificates of the `ROOT` store that the TLS client can use. Windows adds some roots to that store only when something first asks for them.
* Files have no owner number or permission bits, so every file reads as the current user's.

## Tests

`tests/executable/loom-fetch`, `loom-tuf` and `loom-sync` cover the package on Linux and macOS.
