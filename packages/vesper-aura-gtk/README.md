# @vesper/aura-gtk

The GTK 4 backend for the `vesper-aura` transactional `Backend` contract
([manuscript §40.3](../../docs/manuscript/README.md)). It creates, updates,
reorders and tears down real GTK 4 widgets from Aura reconciliation plans and
routes GTK signals back to the host by handler key. The package calls GTK 4,
GLib, GObject, GIO and libc directly through `.vsys` bindings
(`gtk-linux.vsys`, `glib-linux.vsys`, `gobject-linux.vsys`, `gio-linux.vsys`,
`libc-linux.vsys`), with no Rust or C in between.

## Layout

| Path | Contents |
| --- | --- |
| `src/lib.ves` | Window, tree reconcile, events, layouts, CSS classes, close requests, virtual lists, screenshots and the AT-SPI audit |
| `src/dispatch.ves` | Bounded cross-thread `Dispatcher` and UI-thread `Inbox` over a `GAsyncQueue` |
| `src/mainloop.ves` | The Pulse co-scheduler and worker (below) |
| `src/atspi.ves` | Accessibility trees over GIO D-Bus (`org.a11y.atspi.Accessible`) |
| `src/image.ves` | RGBA8 images, PNG encode and decode, and golden comparison under a `Tolerance` |
| `goldens/` | Screenshot goldens |
| `probe/` | The executable that runs every case against real widgets |
| `anvil/` | The Anvil GTK activation and rendering suite |

## Mapping

| Aura kind | GTK widget | `Text` | `Value` | Events |
| --- | --- | --- | --- | --- |
| Container | `GtkBox` (vertical) | – | – | – |
| Text | `GtkLabel` | `label` | – | – |
| Button | `GtkButton` | `label` | – | Click → `clicked`, Focused → focus controller enter |
| Input | `GtkEntry` | `placeholder-text` | `text` | Changed → `changed`, Focused |

`Enabled` maps to `sensitive`, `Visible` to `visible` and `Width` to
`width-request`. Values above `i32::MAX` and text containing NUL are rejected
before any change. Unbinding a property restores the GTK default. The mounted
root is the child of one `GtkWindow` the backend owns.

## Transactions, host state and teardown

A transaction is validated in full before it touches GTK, so a rejection
leaves the native tree untouched. `audit` reads the tree back through GTK's own
accessors and compares it with the expected tree, including layouts, grid
cells, CSS classes and virtual list row counts.

Programmatic `Value` updates block the entry's `changed` registration, so only
user edits are routed. Signals queued for a handler that was disconnected
before the drain are counted as stale and never delivered. The window's close
request is reported and stopped; the host answers it with `resolve_close`.

`set_style` applies a container `Layout` (`VStack`, `HStack` or `Grid`) and
validated CSS classes; `load_css` loads a stylesheet at user priority and
rejects the whole sheet on any parse error. `set_virtual_list` puts a
`GtkListView` over a string model in an empty container; row widgets exist
only for the visible window and are recycled while scrolling, and row text is
requested from the host at bind time (`next_row_request`, `supply_row`).

`close` destroys the window and reports how many of the GTK objects it created
are still alive.

## Pulse sessions

`mainloop.ves` runs `CoTask` coroutines on the GTK thread. `co_dispatch`
resumes at most `CoSchedule.slice` tasks per turn, polls the descriptors that
tasks wait on with `poll(2)`, and `co_turn` drains the GLib main context
between slices, backing off on a bounded schedule while only I/O is in flight.
`co_worker_run` runs the same scheduler on a worker thread and posts each
result through a `Dispatcher`; closing the inbox stops it even while its I/O is
pending.

## Running the probe

```sh
sudo apt-get install libgtk-4-dev xvfb dbus-daemon at-spi2-core
dbus-run-session -- xvfb-run -a aspect ci test-gtk-aura
```

The task builds `probe/` with the shipped `vesper`, runs it against
`goldens/`, and checks the success marker. `VESPER_UPDATE_GOLDENS=1` rewrites
the goldens from the screenshots. GTK 4.12 or newer is required; Ubuntu 24.04
ships 4.14. CI: `.github/workflows/aura-gtk.yml`.
