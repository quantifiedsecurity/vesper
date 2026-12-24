# @vesper/tool-fetch

`vesper-fetch`, which `vesper fetch` runs when it is on `PATH`. It runs on Linux
and macOS.

```
vesper fetch [Loom.toml] [-o Loom.catalog.json] [--lockfile Loom.lock] [--state DIR] [--store DIR]
vesper resolve --catalog Loom.catalog.json -o Loom.lock
vesper fetch
```

`vesper fetch` reads the manifest's `[registries]`, verifies what they serve
with `@vesper/loom-sync` and writes the catalog that `vesper resolve --catalog`
selects from. A yanked release is in the catalog only when the lockfile holds
it. The state directory defaults to `$HOME/.vesper/registry`.

For each release the lockfile holds, it also downloads the source archive from
the registry's `cas_url`, which is why `vesper fetch` runs again after a first
`vesper resolve`. An archive that does not hash to the signed `source_id` is
refused. The store defaults to `$HOME/.vesper/store`, and holds each archive
once for every workspace.

The sources a build reads are beside the manifest, at
`.vesper/sources/<first two digits>/<digest>/`, with the archive at
`<digest>.vpkg` next to each. `vesper check`, `run`, `jit`, `build` and `emit`
read them without the network, after checking them against `Loom.lock`. A
source that a build refuses as changed is replaced by the next `vesper fetch`.
