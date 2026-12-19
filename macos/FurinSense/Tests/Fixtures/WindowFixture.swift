// Compile with swiftc for live ScreenCaptureKit and accessibility verification.
import AppKit

let app = NSApplication.shared
app.setActivationPolicy(.accessory)
let rect = NSRect(x: 140, y: 180, width: 620, height: 340)
let window = NSWindow(
  contentRect: rect, styleMask: [.titled, .miniaturizable], backing: .buffered, defer: false)
window.animationBehavior = .none
window.title = "Furin verification fixture"
window.backgroundColor = .white
var labels = [NSTextField]()
let words = CommandLine.arguments.contains("--build-status") ? ["Building"] : ["构建中", "打包成功", "Build Failed", "Success"]
for (index, text) in words.enumerated() {
  let label = NSTextField(labelWithString: text)
  label.textColor = .black
  label.font = NSFont.systemFont(ofSize: 38)
  label.frame = CGRect(x: 30, y: 260 - 72 * index, width: 400, height: 58)
  window.contentView?.addSubview(label)
  labels.append(label)
}
window.orderFrontRegardless()
let cover = NSWindow(
  contentRect: window.frame, styleMask: .borderless, backing: .buffered, defer: false)
cover.animationBehavior = .none
cover.backgroundColor = .blue
func state(_ command: String) {
  switch command {
  case "cover": cover.orderFrontRegardless()
  case "succeed": labels[0].stringValue = "Build Succeeded"
  case "clear": cover.orderOut(nil)
  case "move":
    for label in labels {
      label.setFrameOrigin(NSPoint(x: label.frame.minX + 40, y: label.frame.minY))
    }
  case "minimize": window.miniaturize(nil)
  case "restore": window.deminiaturize(nil)
  case "quit": app.terminate(nil)
  default: break
  }
  let rows =
    CGWindowListCopyWindowInfo(.optionOnScreenOnly, kCGNullWindowID) as? [[String: Any]] ?? []
  let order = rows.compactMap { $0[kCGWindowNumber as String] as? Int }
  let covered =
    order.firstIndex(of: cover.windowNumber).flatMap { front in
      order.firstIndex(of: window.windowNumber).map { front < $0 }
    } ?? false
  print(
    "{\"window_id\":\(window.windowNumber),\"cover_in_front\":\(covered),\"minimized\":\(window.isMiniaturized)}"
  )
  fflush(stdout)
}
state("ready")
DispatchQueue.global().async {
  while let command = readLine() {
    DispatchQueue.main.async { state(command) }
  }
  DispatchQueue.main.async { app.terminate(nil) }
}
app.run()
