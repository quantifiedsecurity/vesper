# Checking `sys module` files against C headers

`vesper check` and `vesper build` never run a C compiler, so a `sys module` `.vsys` file can
disagree with the C headers it describes. `vesper vsys verify-headers` finds that out:

```sh
vesper vsys verify-headers [PACKAGE] [--target <triple>] [--cc <path>] [--cc-arg <arg>] [--print]
```

`PACKAGE` is a directory with a `Loom.toml`, or the `@scope/name` of the current package or one
of its path dependencies. The default is `.`.

The command checks each `[vsys.<name>]` table that names headers:

```toml
[vsys.os]
path = "sys/os.vsys"
headers = ["fcntl.h", "sys/stat.h", "unistd.h"]
```

For each one it writes a C11 probe of `_Static_assert` checks for the target and has the C
compiler parse it with `-fsyntax-only`. Nothing runs, so a cross target works when the compiler
has that target's headers; pass `--cc-arg --sysroot=<dir>` or similar to point it at them. The
default compiler is `clang`; another one must take the same options, and `cc` serves the host
when `--target` is not given. `--print` writes the probes to standard output and compiles
nothing. The command fails when no table names headers.

## What is checked

| Declaration | Checks |
| --- | --- |
| `const`, `enum` and `flags` values | The value |
| `c struct`, `c union` | Size, alignment, and each field's offset and size |
| `opaque c struct` | Size and alignment |
| `type` and `extern resource` with a `@link_name` | Size, and a `type`'s signedness |
| `fn`, including `dynload` entries | The whole signature |

A field whose name starts with `_` is padding and is not looked for in C. The methods of a COM
`interface` are reached through a vtable and are not checked.

A signature is compared type for type, so the `.vsys` types need to say what the header says:
`c_long` and `i64` are different C types of one width, `ForeignPtr[T]` is `T const *` and
`ForeignMutPtr[T]` is `T *`, and a `@len_bytes` slice is `void *`. A function with no result
and no error contract accepts whatever C returns, and a `CStr` result accepts `char *` and
`char const *`.

## Naming the C side

`@link_name("...")` gives the C name where it differs from the Vesper one:

```
@link_name("struct stat")
c struct Stat { st_dev: u64 }

flags OpenFlags: u32 {
    @link_name("O_CREAT") CREAT = 0x40,
}
```

It applies to constants, variants, `enum` and `flags` types, structs, unions, fields (a member
path such as `u.first`), opaque types, resources, `type` aliases, `fnptr` and `callback` types,
and parameters. On a function it names the symbol. On a parameter it is the parameter's C type,
for a type `.vsys` cannot spell, such as `@link_name("char *const *") in argv: CStrArray`; the
probe also checks that the width matches.

`@vesper_only` marks a declaration C has no counterpart of, such as a helper constant. The
command lists what it did not check.
