// AuraSwiftHost: the Swift 6 slot host of manuscript §40.3 (`AuraSwiftUi`).
//
// Vesper owns every decision: it validates and reconciles view trees with
// @vesper/aura, stages each plan against a shadow recorder, and replays only
// accepted plans here through the @_cdecl functions below (bound in
// ../swiftui-macos.vsys). This file keeps the retained model SwiftUI renders:
// widgets, their child lists and their bound slots, each an @Observable
// object, so a slot write invalidates only the leaf views that read that slot
// instead of rebuilding an AnyView hierarchy.
//
// All entry points run on the main thread (MainActor.assumeIsolated traps
// otherwise). Identities are the plan's widget, slot and subscription serials.
// Every mutating call returns HOST_OK or a nonzero HostStatus; Vesper treats a
// nonzero status after its shadow accepted the plan as a desynchronization.

import AppKit
import Observation
import SwiftUI

// Codes shared with @vesper/aura (crates/vesper-aura/vesper/src/codes.ves).
enum WidgetKind: UInt64 { case container, text, button, input }
enum Prop: UInt64 { case text, value, enabled, visible, width }
enum EventKind: UInt64 { case click, changed, focused }

enum HostStatus: Int32 {
  case ok = 0
  case unknownWidget = 1
  case unknownSlot = 2
  case unknownSubscription = 3
  case duplicate = 4
  case badPosition = 5
  case badCode = 6
  case attached = 7
  case badText = 8
}

let NO_EVENT: UInt64 = 0
let WINDOW_WIDTH: CGFloat = 320
let WINDOW_HEIGHT: CGFloat = 240
let RUN_LOOP_SLICE: TimeInterval = 0.01

enum SlotValue: Equatable {
  case text(String)
  case bool(Bool)
  case int(Int64)
}

@Observable final class Slot {
  var value: SlotValue
  init(_ value: SlotValue) { self.value = value }
}

@Observable final class Widget {
  let id: UInt64
  let kind: WidgetKind
  var children: [Widget] = []
  var slots: [Prop: Slot] = [:]
  var subscriptions: [EventKind: UInt64] = [:]
  @ObservationIgnored weak var parent: Widget?
  @ObservationIgnored var bodies: UInt64 = 0
  @ObservationIgnored var attachedToRoot = false

  init(id: UInt64, kind: WidgetKind) {
    self.id = id
    self.kind = kind
  }

  func text(_ prop: Prop) -> String {
    if case .text(let t)? = slots[prop]?.value { return t }
    return ""
  }

  func flag(_ prop: Prop) -> Bool {
    if case .bool(let b)? = slots[prop]?.value { return b }
    return true
  }

  func width() -> CGFloat? {
    if case .int(let w)? = slots[.width]?.value { return CGFloat(w) }
    return nil
  }
}

@Observable final class Root {
  var widget: Widget?
}

struct PendingEvent {
  let subscription: UInt64
  let text: [UInt8]
}

@MainActor final class Host {
  let root = Root()
  var widgets: [UInt64: Widget] = [:]
  var slots: [UInt64: (widget: Widget, prop: Prop, slot: Slot)] = [:]
  var subscriptions: [UInt64: (widget: Widget, event: EventKind)] = [:]
  var events: [PendingEvent] = []
  var current: PendingEvent?
  var window: NSWindow?
  var hosting: NSHostingView<RootView>?

  func emit(_ widget: Widget, _ event: EventKind, text: String = "") {
    guard let sub = widget.subscriptions[event] else { return }
    events.append(PendingEvent(subscription: sub, text: Array(text.utf8)))
  }

  /// A user edit of an Input: show it now and route it; Vesper decides
  /// whether the Value slot follows.
  func edit(_ widget: Widget, _ text: String) {
    widget.slots[.value]?.value = .text(text)
    emit(widget, .changed, text: text)
  }

  func present() {
    if hosting != nil { return }
    _ = NSApplication.shared
    let view = NSHostingView(rootView: RootView(host: self, root: root))
    let window = NSWindow(
      contentRect: NSRect(x: 0, y: 0, width: WINDOW_WIDTH, height: WINDOW_HEIGHT),
      styleMask: [.titled, .closable], backing: .buffered, defer: true)
    window.title = "Vesper Aura"
    window.isReleasedWhenClosed = false
    window.contentView = view
    self.window = window
    self.hosting = view
  }

  func settle() {
    RunLoop.main.run(until: Date().addingTimeInterval(RUN_LOOP_SLICE))
    hosting?.layoutSubtreeIfNeeded()
  }
}

// ------------------------------------------------------------------ views

struct RootView: View {
  let host: Host
  let root: Root
  var body: some View {
    if let widget = root.widget {
      NodeView(host: host, widget: widget)
    }
  }
}

struct NodeView: View {
  let host: Host
  let widget: Widget
  @FocusState private var focused: Bool

  var body: some View {
    let _ = widget.bodies &+= 1
    if widget.flag(.visible) {
      content
        .disabled(!widget.flag(.enabled))
        .frame(width: widget.width())
    }
  }

  @ViewBuilder var content: some View {
    switch widget.kind {
    case .container:
      VStack(alignment: .leading, spacing: 0) {
        ForEach(widget.children, id: \.id) { child in
          NodeView(host: host, widget: child)
        }
      }
    case .text:
      Text(widget.text(.text))
    case .button:
      Button(widget.text(.text)) { host.emit(widget, .click) }
        .focused($focused)
        .onChange(of: focused) { _, now in if now { host.emit(widget, .focused) } }
    case .input:
      TextField(
        widget.text(.text),
        text: Binding(
          get: { widget.text(.value) },
          set: { host.edit(widget, $0) })
      )
      .accessibilityLabel(widget.text(.text))
      .focused($focused)
      .onChange(of: focused) { _, now in if now { host.emit(widget, .focused) } }
    }
  }
}

// ---------------------------------------------------------------- C ABI

func host(_ handle: UInt64) -> Host {
  Unmanaged<Host>.fromOpaque(UnsafeRawPointer(bitPattern: UInt(handle))!).takeUnretainedValue()
}

func run(_ handle: UInt64, _ body: @MainActor (Host) -> HostStatus) -> Int32 {
  MainActor.assumeIsolated { body(host(handle)).rawValue }
}

func decode(_ bytes: UnsafePointer<UInt8>?, _ length: UInt64) -> String? {
  guard length > 0 else { return "" }
  guard let bytes else { return nil }
  let buffer = UnsafeBufferPointer(start: bytes, count: Int(length))
  return String(validating: buffer, as: UTF8.self)
}

@_cdecl("aura_swift_host_new")
public func aura_swift_host_new() -> UInt64 {
  MainActor.assumeIsolated {
    UInt64(UInt(bitPattern: Unmanaged.passRetained(Host()).toOpaque()))
  }
}

@_cdecl("aura_swift_host_free")
public func aura_swift_host_free(_ handle: UInt64) {
  MainActor.assumeIsolated {
    let h = host(handle)
    h.window?.close()
    h.window = nil
    h.hosting = nil
    Unmanaged<Host>.fromOpaque(UnsafeRawPointer(bitPattern: UInt(handle))!).release()
  }
}

@_cdecl("aura_swift_set_root")
public func aura_swift_set_root(_ handle: UInt64, _ present: UInt64, _ widget: UInt64) -> Int32 {
  run(handle) { h in
    guard present != 0 else {
      h.root.widget?.attachedToRoot = false
      h.root.widget = nil
      return .ok
    }
    guard let w = h.widgets[widget] else { return .unknownWidget }
    if w.parent != nil { return .attached }
    h.root.widget?.attachedToRoot = false
    w.attachedToRoot = true
    h.root.widget = w
    return .ok
  }
}

@_cdecl("aura_swift_create")
public func aura_swift_create(_ handle: UInt64, _ widget: UInt64, _ kind: UInt64) -> Int32 {
  run(handle) { h in
    guard let k = WidgetKind(rawValue: kind) else { return .badCode }
    if h.widgets[widget] != nil { return .duplicate }
    h.widgets[widget] = Widget(id: widget, kind: k)
    return .ok
  }
}

@_cdecl("aura_swift_destroy")
public func aura_swift_destroy(_ handle: UInt64, _ widget: UInt64) -> Int32 {
  run(handle) { h in
    guard let w = h.widgets[widget] else { return .unknownWidget }
    if w.parent != nil || w.attachedToRoot || !w.children.isEmpty
      || !w.slots.isEmpty || !w.subscriptions.isEmpty
    {
      return .attached
    }
    h.widgets[widget] = nil
    return .ok
  }
}

@_cdecl("aura_swift_bind_slot")
public func aura_swift_bind_slot(
  _ handle: UInt64, _ widget: UInt64, _ prop: UInt64, _ slot: UInt64
) -> Int32 {
  run(handle) { h in
    guard let w = h.widgets[widget] else { return .unknownWidget }
    guard let p = Prop(rawValue: prop) else { return .badCode }
    if h.slots[slot] != nil || w.slots[p] != nil { return .duplicate }
    // Bound with its type's unset value; the plan writes the real value next.
    let initial: SlotValue =
      switch p {
      case .text, .value: .text("")
      case .enabled, .visible: .bool(true)
      case .width: .int(0)
      }
    let s = Slot(initial)
    h.slots[slot] = (w, p, s)
    w.slots[p] = s
    return .ok
  }
}

@_cdecl("aura_swift_unbind_slot")
public func aura_swift_unbind_slot(_ handle: UInt64, _ slot: UInt64) -> Int32 {
  run(handle) { h in
    guard let entry = h.slots.removeValue(forKey: slot) else { return .unknownSlot }
    entry.widget.slots[entry.prop] = nil
    return .ok
  }
}

func write(_ handle: UInt64, _ slot: UInt64, _ value: SlotValue) -> Int32 {
  run(handle) { h in
    guard let entry = h.slots[slot] else { return .unknownSlot }
    // Only an actual change reaches the ObservationRegistrar.
    if entry.slot.value != value { entry.slot.value = value }
    return .ok
  }
}

@_cdecl("aura_swift_write_i64_slot")
public func aura_swift_write_i64_slot(_ handle: UInt64, _ slot: UInt64, _ bits: UInt64) -> Int32 {
  write(handle, slot, .int(Int64(bitPattern: bits)))
}

@_cdecl("aura_swift_write_bool_slot")
public func aura_swift_write_bool_slot(_ handle: UInt64, _ slot: UInt64, _ value: UInt64) -> Int32 {
  write(handle, slot, .bool(value != 0))
}

@_cdecl("aura_swift_write_utf8_slot")
public func aura_swift_write_utf8_slot(
  _ handle: UInt64, _ slot: UInt64, _ bytes: UnsafePointer<UInt8>?, _ length: UInt64
) -> Int32 {
  guard let text = decode(bytes, length) else { return HostStatus.badText.rawValue }
  return write(handle, slot, .text(text))
}

@_cdecl("aura_swift_subscribe")
public func aura_swift_subscribe(
  _ handle: UInt64, _ widget: UInt64, _ event: UInt64, _ subscription: UInt64
) -> Int32 {
  run(handle) { h in
    guard let w = h.widgets[widget] else { return .unknownWidget }
    guard let e = EventKind(rawValue: event) else { return .badCode }
    if h.subscriptions[subscription] != nil || w.subscriptions[e] != nil { return .duplicate }
    h.subscriptions[subscription] = (w, e)
    w.subscriptions[e] = subscription
    return .ok
  }
}

@_cdecl("aura_swift_disconnect")
public func aura_swift_disconnect(_ handle: UInt64, _ subscription: UInt64) -> Int32 {
  run(handle) { h in
    guard let entry = h.subscriptions.removeValue(forKey: subscription) else {
      return .unknownSubscription
    }
    entry.widget.subscriptions[entry.event] = nil
    // Queued events of a disconnected registration are never delivered.
    h.events.removeAll { $0.subscription == subscription }
    return .ok
  }
}

@_cdecl("aura_swift_insert_child")
public func aura_swift_insert_child(
  _ handle: UInt64, _ parent: UInt64, _ child: UInt64, _ index: UInt64
) -> Int32 {
  run(handle) { h in
    guard let p = h.widgets[parent], let c = h.widgets[child] else { return .unknownWidget }
    if c.parent != nil || c.attachedToRoot { return .attached }
    guard p.kind == .container, index <= UInt64(p.children.count) else { return .badPosition }
    p.children.insert(c, at: Int(index))
    c.parent = p
    return .ok
  }
}

@_cdecl("aura_swift_remove_child")
public func aura_swift_remove_child(
  _ handle: UInt64, _ parent: UInt64, _ child: UInt64, _ index: UInt64
) -> Int32 {
  run(handle) { h in
    guard let p = h.widgets[parent], let c = h.widgets[child] else { return .unknownWidget }
    guard index < UInt64(p.children.count), p.children[Int(index)] === c else {
      return .badPosition
    }
    p.children.remove(at: Int(index))
    c.parent = nil
    return .ok
  }
}

@_cdecl("aura_swift_move_child")
public func aura_swift_move_child(
  _ handle: UInt64, _ parent: UInt64, _ child: UInt64, _ from: UInt64, _ to: UInt64
) -> Int32 {
  run(handle) { h in
    guard let p = h.widgets[parent], let c = h.widgets[child] else { return .unknownWidget }
    let count = UInt64(p.children.count)
    guard from < count, to < count, p.children[Int(from)] === c else { return .badPosition }
    var children = p.children
    children.remove(at: Int(from))
    children.insert(c, at: Int(to))
    p.children = children
    return .ok
  }
}

// ------------------------------------------------- rendering and events

@_cdecl("aura_swift_present")
public func aura_swift_present(_ handle: UInt64) {
  MainActor.assumeIsolated { host(handle).present() }
}

@_cdecl("aura_swift_settle")
public func aura_swift_settle(_ handle: UInt64) {
  MainActor.assumeIsolated { host(handle).settle() }
}

/// The subscription serial plus one of the next routed event, or NO_EVENT.
/// Its text stays readable through aura_swift_event_text_* until the next poll.
@_cdecl("aura_swift_poll_event")
public func aura_swift_poll_event(_ handle: UInt64) -> UInt64 {
  MainActor.assumeIsolated {
    let h = host(handle)
    guard !h.events.isEmpty else {
      h.current = nil
      return NO_EVENT
    }
    let next = h.events.removeFirst()
    h.current = next
    return next.subscription &+ 1
  }
}

@_cdecl("aura_swift_event_text_len")
public func aura_swift_event_text_len(_ handle: UInt64) -> UInt64 {
  MainActor.assumeIsolated { UInt64(host(handle).current?.text.count ?? 0) }
}

/// Copy at most `capacity` bytes of the current event's text into `out`;
/// returns the number of bytes copied.
@_cdecl("aura_swift_event_text_copy")
public func aura_swift_event_text_copy(
  _ handle: UInt64, _ out: UnsafeMutablePointer<UInt8>?, _ capacity: UInt64
) -> UInt64 {
  let text = MainActor.assumeIsolated { host(handle).current?.text } ?? []
  guard let out else { return 0 }
  let n = min(Int(capacity), text.count)
  text.withUnsafeBufferPointer { out.update(from: $0.baseAddress!, count: n) }
  return UInt64(n)
}

// --------------------------------------------------------------- readback

@_cdecl("aura_swift_root")
public func aura_swift_root(_ handle: UInt64) -> UInt64 {
  MainActor.assumeIsolated { host(handle).root.widget.map { $0.id &+ 1 } ?? 0 }
}

@_cdecl("aura_swift_live_widgets")
public func aura_swift_live_widgets(_ handle: UInt64) -> UInt64 {
  MainActor.assumeIsolated { UInt64(host(handle).widgets.count) }
}

@_cdecl("aura_swift_kind")
public func aura_swift_kind(_ handle: UInt64, _ widget: UInt64) -> UInt64 {
  MainActor.assumeIsolated { host(handle).widgets[widget]?.kind.rawValue ?? UInt64.max }
}

@_cdecl("aura_swift_child_count")
public func aura_swift_child_count(_ handle: UInt64, _ widget: UInt64) -> UInt64 {
  MainActor.assumeIsolated { UInt64(host(handle).widgets[widget]?.children.count ?? 0) }
}

@_cdecl("aura_swift_child_at")
public func aura_swift_child_at(_ handle: UInt64, _ widget: UInt64, _ index: UInt64) -> UInt64 {
  MainActor.assumeIsolated {
    guard let w = host(handle).widgets[widget], index < UInt64(w.children.count) else {
      return UInt64.max
    }
    return w.children[Int(index)].id
  }
}

/// How many times SwiftUI evaluated this widget's body since it was created.
@_cdecl("aura_swift_body_count")
public func aura_swift_body_count(_ handle: UInt64, _ widget: UInt64) -> UInt64 {
  MainActor.assumeIsolated { host(handle).widgets[widget]?.bodies ?? 0 }
}

/// Run the action a user gesture runs: a Button's action (Click), a
/// TextField's binding setter with `text` (Changed) or a focus change
/// (Focused). This drives the same closures SwiftUI calls, not a synthesized
/// NSEvent: SwiftUI builds its accessibility tree only for an attached
/// assistive client, so headless tests cannot press through it.
@_cdecl("aura_swift_activate")
public func aura_swift_activate(
  _ handle: UInt64, _ widget: UInt64, _ event: UInt64,
  _ bytes: UnsafePointer<UInt8>?, _ length: UInt64
) -> Int32 {
  guard let text = decode(bytes, length) else { return HostStatus.badText.rawValue }
  return run(handle) { h in
    guard let w = h.widgets[widget] else { return .unknownWidget }
    switch (w.kind, EventKind(rawValue: event)) {
    case (.button, .click?): h.emit(w, .click)
    case (.input, .changed?): h.edit(w, text)
    case (.button, .focused?), (.input, .focused?): h.emit(w, .focused)
    default: return .badCode
    }
    return .ok
  }
}
