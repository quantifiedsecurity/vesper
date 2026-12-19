# @vesper/codegen-freestanding

Freestanding images (`vesper build --target riscv64imac-unknown-none-elf` and
`aarch64-unknown-none`) and the Windows object handling that needs no code
emission. `@vesper/native-backend` also uses its byte, ELF and object helpers.

| File | Contents |
|---|---|
| `src/stub.ves` | The entry stubs and their assembler (labels, fixups, literals), `exit_stack_bytes` |
| `src/obj.ves` | Relocatable ELF64 reads (`parse_object`, relocation chains) and `write_stub_object`, with a suffix-sorted, tail-merged string table |
| `src/link.ves` | The static linker (`Linker`), the trap-table fill and `compare_code` |
| `src/elf.ves` | `write_executable`, `read_executable` |
| `src/script.ves` | `linker_script` |
| `src/windows.ves` | `coff_inspect` (entry `freestanding_coff_inspect`) |
| `src/windows_link.ves` | `link_command` (entry `freestanding_windows_link_command`): the Windows linker command line |
| `src/utf8.ves` | `check_utf8`, for COFF long section names |
| `src/codes.ves` | The ELF64 constants the modules share |
| `src/error.ves` | Error codes and fields of a result |
| `src/util.ves` | Byte reads and writes, the request reader |
| `src/lib.ves` | The entries |

Each entry takes one request buffer (little-endian words and length-prefixed
strings) and returns one result buffer: a status word (0 for success, else an
error code from `error.ves` followed by the error's fields), then the entry's
fields.

## Runtime object

The sub-package [`runtime/`](runtime) (`@vesper/codegen-freestanding-runtime`,
entry `freestanding_runtime`) emits the image's runtime object through
`@vesper/cranelift-native`. The runtime request accepts an optional
little-endian word after the trap entries. A value of `1` requests formatted
Cranelift IR; otherwise the length-prefixed CLIF field in the response is
empty.

## Limitations

The floating-point check and Silicon's stack and interrupt analysis of an
image, the `.xdata`/`.pdata` writer over unwind records, the target checks,
and finding and running the Windows linker and assemblers are not in this
package.
