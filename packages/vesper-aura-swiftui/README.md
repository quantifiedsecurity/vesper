# @vesper/aura-swiftui

The macOS SwiftUI backend of Aura ([manuscript §40.3](../../docs/manuscript/README.md), `AuraSwiftUi`), written in Vesper.

`src/lib.ves` owns a `SwiftUi` session: it plans every update with
`@vesper/aura`, stages the whole plan on a shadow recorder, and replays it
into the Swift host only once the shadow accepts it. A rejected update
leaves the native tree untouched. If the host disagrees during replay, the
session is poisoned.

`swift/AuraSwiftHost.swift` is the Swift 6 slot host bound through
`swiftui-macos.vsys`. Each widget and each bound slot is an `@Observable`
object. A `SetSlot` writes one value in place, and SwiftUI re-evaluates only
the views that read it; no `AnyView` tree is rebuilt.

| Aura kind | SwiftUI view | `Text` | `Value` | Events |
| --- | --- | --- | --- | --- |
| Container | `VStack` | – | – | – |
| Text | `Text` | text | – | – |
| Button | `Button` | label | – | Click, Focused |
| Input | `TextField` | placeholder and accessibility label | text | Changed, Focused |

`Enabled` maps to `.disabled`, `Visible` hides the view, and `Width` sets
`.frame(width:)`.

AppKit needs the process's main thread, and `vesper test` runs FFI on a
worker thread. The checks are therefore a native probe (`probe/`), which
mounts into a real `NSHostingView` and checks the following:

- The Swift tree matches the plan.
- A label update re-evaluates only the label's body.
- A reorder is applied.
- Click and edit gestures reach their handlers with the text.
- A rejected tree changes nothing.
- An unmount releases every widget.

Run it with:

```sh
aspect ci test-swiftui-anvil -- [--compiler path/to/vesper]
```

Gestures run the closures SwiftUI's controls call, not synthesized
`NSEvent`s: SwiftUI builds its accessibility tree only when an assistive
client is attached.
