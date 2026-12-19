# Stage 2 wasm probes

Small programs that stage A (today's `@vesper/stage2`, built by the committed seed) builds to
a wasm component, and that the pinned Wasmtime CLI runs. They replace the Rust tests of
`crates/vesper-stage2-gate` that embedded Wasmtime (#8345; inventory in
`docs/maintenance/stage2-gate-conversion.md`).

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
  - `// deps: @vesper/NAME` makes `packages/vesper-NAME` a dependency, `@vesper-std/NAME` makes
    `packages/vesper-std/NAME` one, and `PACKAGE=PATH` names the directory of a package that is not
    called after it.
- A **directory probe** has a `probe.txt` (the same lines without the slashes) and a workspace
  whose root package is `wrap/`, with its dependencies beside it.

An answer is what a probe printed when it moved here, from a passing Rust test. Change one only
when the compiler's behaviour changed on purpose.
