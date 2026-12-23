# Certificate checker fuzzing

A differential fuzzer for the certificate checker component,
`tools/receipt-component/vesper-receipt-checker.wasm`. It is run by hand, and no
CI job runs it.

Each case is a manifest, a receipt and a list of trusted pins. The same bytes go
to three checkers:

- `checkBytes` from `lean/KernelReceiptMain.lean`, compiled to native code;
- the component's `check` export, through the Wasmtime C API;
- the component's `run` command, as `vesper verify` calls it.

A case that either Wasm entry point accepts and the native checker rejects is a
wrong acceptance. The run also reports a `run` command that accepts without
echoing the bytes it was given, a well-formed certificate that the native
checker does not accept, and any other difference in how the three answer.

The reference is the checker's own Lean definition, so the fuzzer tests the
translation to Wasm, the C bridge, the component boundary and the host, not the
checker's rules.

## Run it

Linux x86-64, with the Lean release that `lean-toolchain` names and the Wasmtime
release that `tools/bazel/wasmtime.bzl` pins:

```sh
aspect verify fuzz-certificates --seed 1 --rounds 500 --large 7
```

The task prints where it keeps findings. `--work DIR` chooses the directory,
`--component FILE` fuzzes another build of the component, `--compiler FILE`
builds the tool with another `vesper`, and `--fresh` gives every case a new
component instance in place of reusing one.

## Kinds and classes

The kinds are the ten obligation kinds the checker accepts: `goal`,
`refutation`, `model`, `word-refutation`, `word-model`, `integer`,
`integer-model`, `mixed`, `datatype` and `datatype-model`. Every round builds one
case of each kind in each of these classes:

| Class | Input |
| --- | --- |
| `valid` | A certificate from the writers in `@vesper/coma`. |
| `damaged-receipt` | Byte and record edits to the receipt. |
| `damaged-manifest` | Edits to numbers, values and kind names in the manifest. |
| `damaged-pins` | Edits to the pins. |
| `wrong-obligation` | Another obligation's record under this obligation's key. |
| `malformed` | Broken JSON, text encodings and schema fields, and random bytes. |
| `large` | Many copies, long numbers, deep nesting and inputs at the size limits. |

`--large N` adds the `large` class to the first `N` rounds, one of its seven
shapes per round.

## Reading a result

The run ends with a table of cases per kind and class, then a count of each sort
of finding. It exits with status 1 on a wrong acceptance or a bad echo. A
finding's line carries `only=KIND,CLASS,ROUND`; the same `--seed` with `--only`
builds that case again. The first ten inputs of each sort of finding are saved
under `findings` in the work directory.

Some manifests end the checker instead of being rejected. None of them is
accepted by any of the three.

| Manifest | Native checker | `check` | `run` | Reported as |
| --- | --- | --- | --- | --- |
| Nested some thousands of levels deep | Rejects | Exhausts its stack and traps | Traps | `native-and-wasm-fail-differently` |
| A number with an exponent of about 20 digits, such as `1e18446744073709551616` | Dies in the Lean runtime | Traps | Exits as for a rejection | `entry-points-fail-differently` |

A number with an exponent in the millions, such as `1e10000000`, keeps the
component busy for minutes, while the native checker rejects it at once. The
fuzzer does not build this case.

## Layout

| Path | Contents |
| --- | --- |
| `generator/` | Builds cases, compares the answers and reports. |
| `host/` | Calls the component's `check` export for a batch of cases. |
| `wire/` | The batch format the two programs share. |
| `oracle/Batch.lean` | The batch reader compiled with the Lean checker. |
