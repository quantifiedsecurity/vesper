# Stage 2 wasm probes

Small programs that stage A (the current `@vesper/stage2`, built by the committed seed) builds to
a wasm component, and that the pinned Wasmtime CLI runs. Each directory groups the probes of one
area of Stage 2 (`seed-runner`, `package-io`, `compiler-packages`, ...).

Run them with `aspect acceptance test-wasm-probes` (`-- --only TEXT` selects by name,
`-- --stage2 FILE` reuses a built stage A). The reading and judging of the headers is
`.aspect/lib/wasm-probe.axl`, tested by `aspect ci tests wasm-probes`.

- A **file probe** is a `.probe` file that is the whole `src/lib.ves` of a package (it is not
  `.ves`, so `vesper fmt` and the lint leave the programs as they were written). Its first
  lines are `//` comments, and these say what is checked:
  - `// expect: N` builds, and `main` answers N (`expect: nonzero` accepts any answer above zero); `// expect: trap` builds, and `main` traps.
  - `// refused: TEXT` is refused by the build with a diagnostic that holds TEXT (repeat the line to require several texts).
  - `// package: PATH` builds the repository package at PATH instead of the probe's own package.
  - `// gap: #N` marks a known Stage 2 gap. The probe must still not give its expected result,
    and fails once it does (then remove the line).
  - `// heap: PAGES` builds with a Stage 2 heap of PAGES wasm pages (262144 gives the wide, memory64 layout).
  - `// fuel: N` runs `main` with N units of Wasmtime fuel instead of 200 million.
  - `// dir: GUEST` runs `main` with a fresh empty host directory preopened as GUEST (repeat the line for more
    preopens, in order); `// dir: GUEST = SUBDIR` preopens a copy of SUBDIR of the probe's directory (a directory probe) instead.
  - `// left: GUEST/PATH = TEXT` requires that file to hold exactly TEXT after the run (PATH ending in `/` must be a
    directory), and `// missing: GUEST/PATH` requires that nothing is there.
  - `// stdout: TEXT` and `// stderr: TEXT` require the guest to have written exactly TEXT (`\n` is a line feed) to its
    standard output (not counting the answer line Wasmtime prints last) and to its standard error.
  - `// same: PROBE` requires the probe to build to the same component bytes as the probe PROBE (a path under
    `tests/wasm-probes`, without `.probe`).
  - `// arg: TEXT` gives `main` the program arguments, one a line, the first being the program's name, and
    `// env: NAME = VALUE` sets an environment variable. A run has no other variables.
  - `// runs: GUEST/PATH = N` runs the component the probe's run left at PATH and requires its `main` to answer N.
  - `// deps: @vesper/NAME` makes `packages/vesper-NAME` a dependency, `@vesper-std/NAME` makes
    `packages/vesper-std/NAME` one, and `PACKAGE=PATH` names the directory of a package that is not
    called after it.
- A **directory probe** has a `probe.txt` (the same lines without the slashes) and a workspace
  whose root package is `wrap/`, with its dependencies beside it.

`aspect acceptance test-stage2-fixed-point` also uses the probes of `compiler-packages/`. It builds Stage 2 from the
committed seed (stage A, then stage B with A when the seed is stale), checks that the last stage rebuilds itself byte
for byte, and builds each of those probes with every stage of the chain, which must give the same bytes.

An expected answer is the recorded behaviour of the program. Change one only when the compiler's
behaviour changed on purpose.
