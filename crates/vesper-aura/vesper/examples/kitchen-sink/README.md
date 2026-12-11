# Aura Kitchen Sink

The demo runs in a native WinUI 3 window. It requires Windows x64 and the Windows App SDK Runtime 1.8.

From the repository root, build and launch it in PowerShell.

```powershell
vesper build crates/vesper-aura/vesper/examples/kitchen-sink -o aura-kitchen-sink.exe
Start-Process .\aura-kitchen-sink.exe -Wait
```

- **Increment** updates the count. **Disable counter** disables the nested counter button.
- **Swap retained labels** changes the order of the existing labels.
- **Hide details** toggles label visibility. **Widen input** changes the text box width.
- Focus or edit the text box to see the latest Aura event. The typed text stays in the control as the view updates.
- Resize the window to see action rows stack on narrow layouts. The text box fits the available width and restores its selected size when there is room.
- Use **Close demo** or the window’s Close button to exit.

The example uses the same WinUI host as the crate’s [automated smoke checks](../../winui-probe).
