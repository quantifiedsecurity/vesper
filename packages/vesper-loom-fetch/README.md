# @vesper/loom-fetch

GET over HTTP/1.1, plain or in TLS 1.3, written in Vesper. It is how the Loom packages read files from a server.

The fetcher authenticates the server and nothing else. A caller verifies what the bytes say, as `@vesper/loom-tuf` does with TUF metadata.

Linux x86-64, Linux AArch64, macOS AArch64 and Windows x86-64 are supported. A program using the package links, through [`@vesper/loom-os`](../vesper-loom-os/README.md), the C library on Linux and macOS and Winsock and `crypt32` on Windows (sockets, name resolution, the clock, the roots), `@vesper/crypto` (`vesper_crypto_sys`) and, through `@vesper/flux-tls`, the `vesper_warp_keys` library of `@vesper/warp-tls`.

## API

* `parse_url(text)` accepts `http[s]://host[:port]/path` and refuses credentials, a query and a fragment. `url_text(url)` is its canonical form.
* `fetch(url, roots, agent, etag, limits)` sends one request on a connection of its own. A non-empty `etag` sends `If-None-Match`. On Windows, when the roots are the system's and do not reach a server's chain, `fetch` asks Windows' own chain check for the root and, if Windows accepts the chain, sends the request again on a second connection that trusts it. `exchange` sends the request over a connected descriptor the caller owns, with the roots it is given.
* The `Response` holds the status, and for 200 the body and the entity tag. Any other status, redirects included, carries neither.
* `fetch_cached(url, roots, agent, directory, limits)` keeps each tagged 200 response in `directory` and answers a 304 from it.
* `Limits` holds the largest body, the time one connection attempt may take and the time one wait for the server may take.
* `system_roots()` reads the operating system's certificate bundle, or on Windows the certificates of the `ROOT` store, `roots_from_pem(pem)` takes another, and `no_roots()` serves `http`.

## Behavior

* An `https` server must present a chain that leads to one of the roots, for the URL's host name or IP address.
* A body ends at its `Content-Length`, at its last chunk or where the connection closes. A TLS connection that closes without `close_notify` does not end a body.
* Response headers, the body and the entity tag are all bounded. A connection serves one request.
* A cache entry names its URL and the SHA-256 of its body. An entry that does not match is ignored, and the file is fetched again.

## Tests

`tests/executable/loom-fetch` runs canned replies over a socket pair, and loopback servers over TCP and TLS with ECDSA, Ed25519 and RSA certificates. It lists planted bugs in `mutants.json`.
