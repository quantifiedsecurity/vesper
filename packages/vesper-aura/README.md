# @vesper/aura

Bounded keyed Aura view reconciliation and the transactional retained-backend
contract (manuscript §40.3), as a Vesper package. A view is a flat keyed tree
of `Container`, `Text`, `Button` and `Input` nodes with typed properties and
event subscriptions. The package validates it against budgets (nodes, children,
depth, properties, subscriptions, text, patches), plans a sparse patch list
against the mounted tree, and keeps widget, property-slot and subscription
identities stable across reorder and reparent. A change of kind replaces the
widget.

| Module | Contents |
| --- | --- |
| `src/view.ves` | Tree decoding and validation, budgets and faults |
| `src/plan.ves` | The patch planner over the old and new trees |
| `src/session.ves` | `Reconciler`: revision, identities, close state, commit checks |
| `src/recording.ves`, `src/apply.ves` | `Recorder`, a deterministic retained backend that applies patches to widget, slot and subscription state, with injected rejection |
| `src/sim.ves` | Simulated focus order, event dispatch and the WCAG audit |
| `src/slots.ves`, `src/widgets.ves`, `src/codes.ves`, `src/util.ves` | Slot tables, widget kinds, codes shared with the native backends |
| `src/winui.ves` | The WinUI 3 projection, shown by `examples/kitchen-sink` |

Native backends built on this core:

- GTK 4: [`@vesper/aura-gtk`](../vesper-aura-gtk/README.md).
- SwiftUI on macOS: [`@vesper/aura-swiftui`](../vesper-aura-swiftui/README.md).
- WinUI 3 on Windows: `winui-probe` and `examples/kitchen-sink` in this
  package.

`tests/goldens/aura` holds recorded calls into the package with the results each
must return, and `mutants.json` beside it lists the source edits the replay must
catch. Run it with `aspect acceptance test-goldens`.
