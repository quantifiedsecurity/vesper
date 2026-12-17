# Portable process calls

Use methods on `ProcCommand` and `ProcChild` when targeting multiple operating
systems. The compiler picks the borrow required by the selected platform.
For example, `command.process_group()` configures a process group on native
hosts. On WASI the command remains unchanged and spawning returns an error.

Call `child.wait()` to wait for a child without consuming the handle. The
caller must still call `release(sink child)` on every path, including when
waiting fails.

The free functions remain available. Their first argument must use the
mode shown below for the selected target. For example, native callers
can continue to use `wait(inout child)`. On WASI the signature takes
`in child` because WASI cannot create or reap a process. Use `child.wait()`
in shared code.

| Method | Linux and macOS | Windows | WASI |
| --- | --- | --- | --- |
| `command.process_group()`, `command.capture_limit(bytes)`, `command.pipe_input()` | `inout` | `inout` | `in` |
| `command.hide_window()` | `in` | `inout` | `in` |
| `child.wait()`, `child.wait_timeout(millis)`, `child.kill_tree()`, `child.close_input()` | `inout` | `inout` | `in` |
| `child.send_input(in bytes, millis)` | `inout` | `in` | `in` |

The borrow describes changes to the handle itself. For example, on Windows
`send_input` still writes bytes to the child through its existing input handle.
