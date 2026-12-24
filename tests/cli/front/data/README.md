# Front-end command replay

The package in `tests/cli/front` runs the compiler named by `$VESPER` on the repository named by
`$VESPER_REPO` and compares what it answers with the files here.

```sh
vesper build tests/cli/front -o /tmp/front-replay
VESPER=$(command -v vesper) VESPER_REPO=$PWD WASMTIME_BIN=$(command -v wasmtime) /tmp/front-replay
```

`aspect acceptance test-goldens` builds and runs it. When `$WASMTIME_BIN` names a Wasmtime CLI it
also runs the component cases, and compares the parse tables that `tests/wasmtime/front-tables`
writes when built natively and as a component.

## Contents

- `answers/<family>.golden`: the recorded answers. The first line is `#vesper-answers v1`, then
  comments, then one row per case: the case, the exit status, stdout and stderr, separated by
  tabs. A stream is `=` and its text, with `\\`, `\t`, `\n`, `\r` and `\xNN` escapes, or
  `blake3:<digest>:<length>` when it is longer than 1,024 bytes or is not UTF-8. The scratch
  directory reads `$DIR`, the repository `$REPO` and a measured time `0`.
- `options.txt`: command lines with no source, one a line, arguments separated by tabs.
- `scratch/`: input files, copied into the scratch directory without their `.in` ending.
- `routes/cases.txt`: cases with their own sources. A row is the files the case needs as
  `name=stem` pairs, then the arguments, separated by tabs. `routes/files/<stem>.in` holds each
  file. An argument `{x:N}` stands for `N` letters.
- `listed/cases.txt`: cases run in `scratch/listed`. A row is the family of its answer, then the
  arguments, separated by tabs; `$REPO` stands for the repository. A case of a family ending in
  `-expected` may not be declined. The replay states the answers of `test-expected` itself.
- `packages.txt`: the directories of `packages/` that no probe of
  `tests/wasm-probes/compiler-packages` builds, one a line. The replay fails when a directory of
  `packages/` is in neither, or in both, so a new package gets a probe or a line here.
- `front-tables.digests`: the digests of `@vesper/front`'s parse tables for the examples and its
  own sources. A row is the file, the digest of its source and of its tables, and binds only a
  file that still has that source.
- `components/steps.txt`: the component builds and runs, one step a line, with the files of
  `components/files/`.

Some checks state their own expectations instead of replaying an answer: `src/package_lint.ves`
writes small packages in the scratch directory and reads the report of `vesper lint --json` on
them and on two files of the repository's packages. `src/package_check.ves` writes small programs
that hold a generator, each as a package and as a source file, and reads what
`vesper check` answers for them.

## Native objects

`aspect acceptance test-native-objects` checks the native objects of Stage 2. It builds
`packages/vesper-stage2-native` and `tests/fixtures/native_backend_readonly` from the committed
seed, then runs this package with `$VESPER_NATIVE_COMPILER`, `$VESPER_NATIVE_READONLY` and
`$VESPER_NATIVE_STORAGE_ROOT` set and no `$VESPER`. The cases are in `native-objects/`:

- `steps.txt`: tab-separated steps in order. A `source`, `repo` or `rewrite` row writes a package
  from `sources/`, from a file of the repository, or from such a file with one line replaced. A
  `compile` row compiles one entry for one target; with `keep`, a compile that fails must leave
  the file at its output as it is. A `readonly` row writes the read-only constant object of a
  target. A `link` row links objects with the C callers of `drivers/`, and a `run` row runs the
  result and states its exit status and stderr.
- `corpus.txt`: fixtures compiled for every target. A `required` one must compile, and each
  object is relocatable and exports the entry.
- `answers/objects.golden`: for each `compile` and `readonly` row, the status, the diagnostic and,
  for an object, what `llvm-readobj` says of its sections, symbols and relocations without their
  offsets. A failed compile records whether the output was `kept`, `absent`, `written` or
  `changed`.

The hosted sequence runtime object of each target must export the sequence ABI and import only C
library calls.

## Recording

`VESPER_GOLDEN_BLESS=1` rewrites the rows whose answer differs, adds the rows of new cases and
removes the rows of cases that are gone. Review the difference before committing it. A case that
`vesper` declines as not yet supported is not recorded.
