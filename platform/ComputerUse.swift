import AppKit
import ApplicationServices
import CryptoKit

struct Request: Decodable {
  let app, action, owner, model: String
  let offset: Int?
  let token, value, direction, approvedLabel: String?
}
struct Item: Encodable {
  let token, role, label: String
  let actions: [String]
}
struct Page: Encodable {
  let window: String
  var items = [Item]()
  var nextOffset: Int?
}

@Sendable func fail(_ message: String) -> Never {
  FileHandle.standardError.write(Data(message.utf8))
  exit(1)
}
func attribute(_ node: AXUIElement, _ key: String) -> CFTypeRef? {
  var result: CFTypeRef?
  guard AXUIElementCopyAttributeValue(node, key as CFString, &result) == .success else {
    return nil
  }
  return result
}
func text(_ node: AXUIElement, _ key: String) -> String {
  return attribute(node, key) as? String ?? ""
}
func child(_ node: AXUIElement, _ key: String) -> AXUIElement? {
  guard let value = attribute(node, key), CFGetTypeID(value) == AXUIElementGetTypeID() else {
    return nil
  }
  return (value as! AXUIElement)
}
func writable(_ node: AXUIElement) -> Bool {
  var ok = DarwinBoolean(false)
  return AXUIElementIsAttributeSettable(node, "AXValue" as CFString, &ok) == .success
    && ok.boolValue
}
func clean(_ label: String) -> String {
  String(
    label.prefix(200).split(whereSeparator: { $0.isWhitespace }).joined(separator: " ").prefix(100))
}
func digest(_ parts: [String]) -> String {
  let bytes = try! JSONEncoder().encode(parts)
  return Data(SHA256.hash(data: bytes)).base64EncodedString()
}
func reply(_ page: Page) -> Never {
  guard let data = try? JSONEncoder().encode(page) else { fail("Cannot read the window.") }
  // Make even a fast approved action visible before the helper exits.
  let remaining = 0.65 - (ProcessInfo.processInfo.systemUptime - start)
  if remaining > 0 { Thread.sleep(forTimeInterval: remaining) }
  FileHandle.standardOutput.write(data)
  exit(0)
}

// The helper displays this panel only after approval. It never takes
// focus or receives input. Use logical points per millimetre on each display.
final class PointerGlow: NSView {
  override var isOpaque: Bool { false }
  override func draw(_ dirtyRect: NSRect) {
    guard let context = NSGraphicsContext.current?.cgContext else { return }
    let radius = bounds.width / 2
    let center = CGPoint(x: bounds.midX, y: bounds.midY)
    let red = NSColor(srgbRed: 1, green: 0.08, blue: 0.10, alpha: 1)
    let gold = NSColor(srgbRed: 1, green: 0.74, blue: 0.04, alpha: 1)
    let colors = [0.84, 0.62, 0.36, 0.15, 0.0].map { gold.withAlphaComponent($0).cgColor }
    if let gradient = CGGradient(colorsSpace: CGColorSpace(name: CGColorSpace.sRGB),
      colors: colors as CFArray, locations: [0, 0.16, 0.44, 0.74, 1]) {
      context.drawRadialGradient(gradient, startCenter: center, startRadius: 0,
        endCenter: center, endRadius: radius, options: [])
    }
    let r = min(13, max(8, radius * 0.08))
    let dot = NSBezierPath(ovalIn: NSRect(x: center.x - r, y: center.y - r, width: 2 * r, height: 2 * r))
    red.setFill()
    dot.fill()
    NSColor.white.withAlphaComponent(0.95).setStroke()
    dot.lineWidth = 1.5
    dot.stroke()
  }
}

final class GlowPanel: NSPanel {
  private var display: NSScreen?
  private static let defaultDiameter: CGFloat = 270
  private var diameter = GlowPanel.defaultDiameter
  override var canBecomeKey: Bool { false }
  override var canBecomeMain: Bool { false }
  init() {
    super.init(contentRect: .zero, styleMask: [.borderless, .nonactivatingPanel],
               backing: .buffered, defer: false)
    backgroundColor = .clear
    isOpaque = false
    hasShadow = false
    ignoresMouseEvents = true
    hidesOnDeactivate = false
    level = .screenSaver
    collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary, .ignoresCycle, .transient]
    contentView = PointerGlow(frame: .zero)
    follow()
    orderFrontRegardless()
  }
  func follow() {
    let point = NSEvent.mouseLocation
    if let screen = NSScreen.screens.first(where: { $0.frame.contains(point) }), display !== screen {
      display = screen
      diameter = Self.defaultDiameter
      if let id = screen.deviceDescription[NSDeviceDescriptionKey("NSScreenNumber")] as? NSNumber {
        let mm = CGDisplayScreenSize(id.uint32Value).width
        if mm > 0 {
          diameter = min(720, max(96, (76.2 * screen.frame.width / mm).rounded()))
        }
      }
    }
    let rect = NSRect(x: point.x - diameter/2, y: point.y - diameter/2, width: diameter, height: diameter)
    if frame != rect { setFrame(rect, display: true) }
  }
}

// The signed helper is private to the host app. A script or terminal must not
// be able to launch it independently of Koala's local confirmation dialog.
#if KOALA_PACKAGED
guard let parent = NSRunningApplication(processIdentifier: getppid()),
  parent.bundleIdentifier == "io.github.koala.desktop",
  let executable = parent.executableURL,
  executable.deletingLastPathComponent().appendingPathComponent("KoalaComputerUse")
    .standardizedFileURL.path == URL(fileURLWithPath: CommandLine.arguments[0]).standardizedFileURL.path
else { fail("Request Computer Use in Koala.") }
#endif

guard
  let request = try? JSONDecoder().decode(
    Request.self, from: FileHandle.standardInput.readDataToEndOfFile()),
  ["inspect", "fill", "press", "scroll"].contains(request.action)
else { fail("Invalid Computer Use request.") }
func record(_ status: String) {
  let time = Int64(Date().timeIntervalSince1970 * 1000)
  FileHandle.standardOutput.write(Data("\(status) \(time)\n".utf8))
}
@Sendable func deny() -> Never { fail("Computer Use was not approved. No action ran.") }
@Sendable func confirmParent() {
  #if KOALA_PACKAGED
  guard parent.processIdentifier == getppid(), !parent.isTerminated, !parent.isHidden else { deny() }
  #endif
}

confirmParent()
let application = NSApplication.shared
application.setActivationPolicy(.accessory)
let question = NSAlert()
question.messageText = "Allow Computer Use for one action?"
func display(_ text: String) -> String {
  String(text.unicodeScalars.filter {
    !CharacterSet.controlCharacters.contains($0) && !CharacterSet.newlines.contains($0)
  }.prefix(320))
}
var details = [display(request.owner), "App " + request.app]
if request.action == "inspect" {
  details.append("Read the focused window and its controls.")
} else {
  guard let label = request.approvedLabel else { fail("Inspect the app first.") }
  details.append("Window and control " + display(label))
  switch request.action {
  case "fill":
    guard let value = request.value, !value.isEmpty, value.utf16.count <= 240,
          display(value) == value else { fail("Invalid field value.") }
    details.append("Replace the field contents with " + String(reflecting: value))
  case "scroll":
    guard let direction = request.direction, ["up", "down"].contains(direction)
      else { fail("Choose up or down.") }
    details.append("Scroll " + direction)
  default: details.append("Press the control.")
  }
}
details.append("Koala saves the result and sends it to the selected model " + display(request.model) + ".")
question.informativeText = details.joined(separator: "\n")
let denyButton = question.addButton(withTitle: "Deny")
question.addButton(withTitle: "Allow once")
// An NSButton can have only one key equivalent. Giving Deny Escape
// directly would remove the default Return binding.
denyButton.keyEquivalent = "\r"
question.window.defaultButtonCell = denyButton.cell as? NSButtonCell
let denialMonitor = NSEvent.addLocalMonitorForEvents(matching: .keyDown) { event in
  // Keep Escape, Return and keypad Enter safe even if AppKit reassigns
  // the default button when the dialog becomes active.
  if [53, 36, 76].contains(event.keyCode) && NSApp.modalWindow === question.window {
    NSApp.abortModal()
    return nil
  }
  return event
}
application.activate(ignoringOtherApps: true)
record("requested")
let choice = question.runModal()
if let monitor = denialMonitor { NSEvent.removeMonitor(monitor) }
guard choice == .alertSecondButtonReturn else {
  record("denied")
  deny()
}
confirmParent()
record("approved")
let apps = NSRunningApplication.runningApplications(withBundleIdentifier: request.app)
guard apps.count == 1, let app = apps.first, app.processIdentifier != getppid(),
  app.activationPolicy == .regular, !app.isHidden, !app.isTerminated,
  app.bundleIdentifier == request.app
else { fail("Open one visible instance of the requested app and try again.") }
guard AXIsProcessTrusted() else {
  fail(
    "Computer Use needs macOS Accessibility permission. In System Settings, open Privacy & Security, then Accessibility. Allow Koala and try again."
  )
}
let root = AXUIElementCreateApplication(app.processIdentifier)
AXUIElementSetMessagingTimeout(root, 1)
guard let window = child(root, "AXFocusedWindow"),
  attribute(window, "AXMinimized") as? Bool != true,
  attribute(window, "AXModal") as? Bool != true
else { fail("Select an app window without a dialog.") }

let title = text(window, "AXTitle")
let scope = [
  request.app, String(app.processIdentifier), String(describing: app.launchDate),
  title, text(window, "AXIdentifier"), text(window, "AXDocument"),
]
var page = Page(window: clean(title))
let offset = request.offset ?? 0
var seen = 0
var visited = 0
let inspecting = request.action == "inspect"

func visit(_ node: AXUIElement, path: String, depth: Int) {
  guard depth <= 32, visited < 1500, page.nextOffset == nil else { return }
  visited += 1
  let role = text(node, "AXRole")
  guard !role.isEmpty, !["AXSheet", "AXDialog", "AXSecureTextField"].contains(role),
    text(node, "AXSubrole") != "AXSecureTextField"
  else { return }
  let name = text(node, "AXTitle")
  let label = name.isEmpty ? text(node, "AXDescription") : name
  let field = ["AXTextField", "AXTextArea", "AXComboBox", "AXSearchField"].contains(role)
  let description = label.isEmpty && field ? text(node, "AXPlaceholderValue") : label
  if field
    && description.range(
      of: "password|passcode|secret|verification code|one.time code|credit card|security code",
      options: [.caseInsensitive, .regularExpression]) != nil
  {
    return
  }
  var actions = [String]()
  var bar: AXUIElement?
  if attribute(node, "AXEnabled") as? Bool != false {
    if field && writable(node) { actions.append("fill") }
    if !clean(description).isEmpty, [
      "AXButton", "AXLink", "AXCheckBox", "AXRadioButton", "AXPopUpButton", "AXDisclosureTriangle",
    ].contains(role) {
      var list: CFArray?
      if AXUIElementCopyActionNames(node, &list) == .success,
        (list as? [String])?.contains("AXPress") == true
      {
        actions.append("press")
      }
    }
    if role == "AXScrollArea", let scroll = child(node, "AXVerticalScrollBar"), writable(scroll) {
      bar = scroll
      actions.append("scroll")
    }
  }
  let content = role == "AXStaticText" && description.isEmpty ? text(node, "AXValue") : description
  if !actions.isEmpty || !content.isEmpty {
    let token = digest(
      scope + [
        path, role, content, text(node, "AXIdentifier"),
        String(describing: attribute(node, "AXURL")),
        field || !actions.isEmpty ? text(node, "AXValue") : "",
      ])
    if inspecting {
      if seen >= offset {
        if page.items.count >= 50 {
          if seen <= 1000 { page.nextOffset = seen }
          return
        }
        page.items.append(Item(token: token, role: role, label: clean(content), actions: actions))
      }
      seen += 1
    } else if token == request.token && actions.contains(request.action) {
      guard !app.isTerminated, !app.isHidden, let current = child(root, "AXFocusedWindow"),
        CFEqual(window, current), text(current, "AXTitle") == title
      else { fail("The window changed. Inspect it again.") }
      let result: AXError
      confirmParent()
      switch request.action {
      case "press":
        result = AXUIElementPerformAction(node, "AXPress" as CFString)
      case "fill":
        guard let value = request.value, !value.isEmpty, value.utf16.count <= 240,
          value.rangeOfCharacter(from: .controlCharacters) == nil
        else { fail("Invalid field value.") }
        result = AXUIElementSetAttributeValue(node, "AXValue" as CFString, value as CFString)
      case "scroll":
        guard let scroll = bar, let value = attribute(scroll, "AXValue") as? Double,
          let direction = request.direction, ["up", "down"].contains(direction)
        else { fail("Cannot scroll this area.") }
        let to = min(1.0, max(0.0, value + (direction == "up" ? -0.15 : 0.15)))
        guard to != value else { fail("The scroll area is at its limit.") }
        result = AXUIElementSetAttributeValue(scroll, "AXValue" as CFString, NSNumber(value: to))
      default: fail("Unsupported action.")
      }
      guard result == .success else {
        fail("The app did not confirm the action. Inspect it again.")
      }
      reply(page)
    }
  }
  if field { return }
  var children: CFArray?
  guard
    AXUIElementCopyAttributeValues(node, "AXChildren" as CFString, 0, 1500 - visited, &children)
      == .success,
    let nodes = children as? [AXUIElement]
  else { return }
  for (index, element) in nodes.enumerated() {
    if page.nextOffset != nil || visited >= 1500 { break }
    visit(element, path: path + "." + String(index), depth: depth + 1)
  }
}
let glow = GlowPanel()
let tracking = Timer(timeInterval: 1.0 / 60.0, repeats: true) { _ in glow.follow() }
RunLoop.main.add(tracking, forMode: .common)
let start = ProcessInfo.processInfo.systemUptime
DispatchQueue.global(qos: .userInitiated).async {
  visit(window, path: "0", depth: 0)
  if !inspecting { fail("The control changed. Inspect the app again.") }
  reply(page)
}
application.run()
