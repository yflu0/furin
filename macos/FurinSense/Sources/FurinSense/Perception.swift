import AppKit
import ApplicationServices
import ScreenCaptureKit
import UserNotifications

func lockState() -> Bool? {
  guard let info = CGSessionCopyCurrentDictionary() as? [String: Any] else { return nil }
  return info["CGSSessionScreenIsLocked"] as? Bool ?? false
}

struct WindowInfo {
  let id: UInt32
  let pid: pid_t
  let title: String
  let bundle: String
  let frame: CGRect
  let visible: Bool

  var json: [String: Any] {
    [
      "window_id": id, "bundle_id": bundle, "title": title, "onscreen": visible,
      "bounds": frame.dictionaryRepresentation,
    ]
  }
}

func windows() throws -> [WindowInfo] {
  guard
    let list = CGWindowListCopyWindowInfo([.optionAll, .excludeDesktopElements], kCGNullWindowID)
      as? [[String: Any]]
  else { throw SpikeError("window_list_unavailable") }
  return list.compactMap { row in
    guard row[kCGWindowLayer as String] as? Int == 0,
      let id = row[kCGWindowNumber as String] as? UInt32,
      let pid = row[kCGWindowOwnerPID as String] as? pid_t,
      let bounds = row[kCGWindowBounds as String] as? NSDictionary,
      let frame = CGRect(dictionaryRepresentation: bounds as CFDictionary), !frame.isEmpty
    else { return nil }
    return WindowInfo(
      id: id, pid: pid, title: row[kCGWindowName as String] as? String ?? "",
      bundle: NSRunningApplication(processIdentifier: pid)?.bundleIdentifier ?? "",
      frame: frame, visible: row[kCGWindowIsOnscreen as String] as? Bool ?? false)
  }
}

func region(_ params: [String: Any]) throws -> CGRect {
  guard let raw = params["region"] else { return CGRect(x: 0, y: 0, width: 1, height: 1) }
  guard let box = raw as? [String: Double], box.count == 4, let x = box["x"], let y = box["y"],
    let w = box["width"], let h = box["height"], x >= 0, y >= 0, w > 0, h > 0,
    x + w <= 1.0000001, y + h <= 1.0000001
  else { throw SpikeError("invalid_params") }
  return CGRect(x: x, y: y, width: w, height: h)
}

func differenceHash(_ image: CGImage) throws -> String {
  var pixels = [UInt8](repeating: 0, count: 9 * 8)
  return try pixels.withUnsafeMutableBytes { buffer in
    guard
      let ctx = CGContext(
        data: buffer.baseAddress, width: 9, height: 8, bitsPerComponent: 8,
        bytesPerRow: 9, space: CGColorSpaceCreateDeviceGray(), bitmapInfo: 0)
    else { throw SpikeError("bitmap_creation_failed") }
    ctx.interpolationQuality = .high
    ctx.draw(image, in: CGRect(x: 0, y: 0, width: 9, height: 8))
    var hash: UInt64 = 0
    for y in 0..<8 {
      for x in 0..<8 {
        hash = (hash << 1) | (buffer[y * 9 + x] > buffer[y * 9 + x + 1] ? 1 : 0)
      }
    }
    return String(format: "%016llx", hash)
  }
}

@MainActor
func capture(_ window: WindowInfo, _ roi: CGRect) async throws -> CGImage {
  guard CGPreflightScreenCaptureAccess() else { throw SpikeError("permission_denied") }
  let content = try await SCShareableContent.excludingDesktopWindows(
    true, onScreenWindowsOnly: true)
  guard
    let target = content.windows.first(where: {
      $0.windowID == window.id && $0.owningApplication?.processID == window.pid
    })
  else { throw SpikeError("offscreen") }
  let filter = SCContentFilter(desktopIndependentWindow: target)
  let config = SCStreamConfiguration()
  let size = target.frame.size
  let rect = CGRect(
    x: roi.minX * size.width, y: roi.minY * size.height,
    width: roi.width * size.width, height: roi.height * size.height)
  let scale = max(2, CGFloat(filter.pointPixelScale))
  config.sourceRect = rect
  config.width = max(1, Int((rect.width * scale).rounded()))
  config.height = max(1, Int((rect.height * scale).rounded()))
  guard config.width <= 16384, config.height <= 16384, config.width * config.height <= 40_000_000
  else { throw SpikeError("region_too_large") }
  config.ignoreShadowsSingleWindow = true
  config.showsCursor = false
  return try await SCScreenshotManager.captureImage(contentFilter: filter, configuration: config)
}

func attr(_ node: AXUIElement, _ key: String) -> CFTypeRef? {
  var value: CFTypeRef?
  return AXUIElementCopyAttributeValue(node, key as CFString, &value) == .success ? value : nil
}

func axFrame(_ node: AXUIElement) -> CGRect? {
  var origin = CGPoint.zero
  var size = CGSize.zero
  guard let p = attr(node, kAXPositionAttribute), let s = attr(node, kAXSizeAttribute),
    CFGetTypeID(p) == AXValueGetTypeID(), CFGetTypeID(s) == AXValueGetTypeID(),
    AXValueGetValue(p as! AXValue, .cgPoint, &origin),
    AXValueGetValue(s as! AXValue, .cgSize, &size)
  else { return nil }
  return CGRect(origin: origin, size: size)
}

func axRead(_ window: WindowInfo, anchor: String?, roi: CGRect?) throws -> (
  [String], [[String: Double]]
) {
  guard AXIsProcessTrusted() else { throw SpikeError("permission_denied") }
  let app = AXUIElementCreateApplication(window.pid)
  AXUIElementSetMessagingTimeout(app, 0.5)
  let candidates = (attr(app, kAXWindowsAttribute) as? [AXUIElement] ?? []).filter {
    guard let frame = axFrame($0) else { return false }
    let title = attr($0, kAXTitleAttribute) as? String ?? ""
    return (window.title.isEmpty || title == window.title)
      && abs(frame.minX - window.frame.minX) < 2 && abs(frame.minY - window.frame.minY) < 2
      && abs(frame.width - window.frame.width) < 2 && abs(frame.height - window.frame.height) < 2
  }
  guard candidates.count == 1 else { throw SpikeError("window_unavailable") }
  guard attr(candidates[0], kAXMinimizedAttribute) as? Bool != true else {
    throw SpikeError("minimized")
  }
  var pending = candidates
  var text = [String]()
  var matches = [[String: Double]]()
  var count = 0
  var bytes = 0
  while let node = pending.popLast(), count < 512, bytes < 128 * 1024 {
    count += 1
    if attr(node, kAXSubroleAttribute) as? String == "AXSecureTextField" { continue }
    let strings = [kAXTitleAttribute, kAXDescriptionAttribute, kAXValueAttribute].compactMap {
      attr(node, $0) as? String
    }.filter { !$0.isEmpty }.map { String($0.prefix(4096)) }
    if let roi {
      let f = window.frame
      let selected = CGRect(
        x: f.minX + roi.minX * f.width, y: f.minY + roi.minY * f.height, width: roi.width * f.width,
        height: roi.height * f.height)
      if let frame = axFrame(node), selected.contains(CGPoint(x: frame.midX, y: frame.midY)) {
        text.append(contentsOf: strings)
      }
    } else {
      text.append(contentsOf: strings)
    }
    bytes += strings.reduce(0) { $0 + $1.utf8.count }
    if let anchor, strings.contains(where: { $0.contains(anchor) }), let f = axFrame(node) {
      let r = f.intersection(window.frame)
      if !r.isNull {
        matches.append([
          "x": (r.minX - window.frame.minX) / window.frame.width,
          "y": (r.minY - window.frame.minY) / window.frame.height,
          "width": r.width / window.frame.width, "height": r.height / window.frame.height,
        ])
      }
    }
    pending.append(
      contentsOf: (attr(node, kAXChildrenAttribute) as? [AXUIElement] ?? []).prefix(512 - count)
        .reversed())
  }
  return (text, matches)
}

@MainActor
func senseMethod(_ method: String, _ p: [String: Any]) async throws -> [String: Any] {
  switch method {
  case "ping": return ["pong": true]
  case "status":
    return [
      "screen_recording": CGPreflightScreenCaptureAccess(), "accessibility": AXIsProcessTrusted(),
      "screen_locked": lockState() as Any, "ocr_ready": VisionWorker.shared.ready.withLock { $0 },
    ]
  case "windows": return ["windows": try windows().map(\.json)]
  case "notify":
    guard let title = p["title"] as? String, let body = p["body"] as? String else {
      throw SpikeError("invalid_params")
    }
    guard Bundle.main.bundleIdentifier != nil else {
      throw SpikeError("notification_bundle_required")
    }
    let center = UNUserNotificationCenter.current()
    guard try await center.requestAuthorization(options: [.alert]) else {
      throw SpikeError("permission_denied")
    }
    let content = UNMutableNotificationContent()
    content.title = title
    content.body = body
    try await center.add(
      UNNotificationRequest(identifier: UUID().uuidString, content: content, trigger: nil))
    return ["accepted": true]
  case "capture", "locate", "ax_read": break
  default: throw SpikeError("method_not_found")
  }
  guard let id = p["window_id"] as? UInt32, id > 0 else { throw SpikeError("invalid_params") }
  guard lockState() == false else { throw SpikeError("locked") }
  if method != "ax_read" && p["source"] as? String != "ax" && !CGPreflightScreenCaptureAccess() {
    throw SpikeError("permission_denied")
  }
  guard let window = try windows().first(where: { $0.id == id }) else {
    throw SpikeError("window_unavailable")
  }
  guard window.visible else { throw SpikeError("offscreen") }
  let anchor = p["text"] as? String
  if method == "locate" && (anchor ?? "").isEmpty { throw SpikeError("invalid_params") }
  if method == "ax_read" || (method == "locate" && p["source"] as? String == "ax") {
    let (text, boxes) = try axRead(
      window, anchor: anchor, roi: p["region"] == nil ? nil : try region(p))
    return method == "locate"
      ? ["matches": boxes] : ["role": "AXWindow", "text": text.joined(separator: "\n")]
  }
  let image = try await capture(window, try region(p))
  let encoded = try await VisionWorker.shared.read(image)
  guard let ocr = try JSONSerialization.jsonObject(with: encoded) as? [String: Any] else {
    throw SpikeError("ocr_failed")
  }
  if method == "locate" {
    let boxes = (ocr["lines"] as? [[String: Any]] ?? []).compactMap { line -> [String: Double]? in
      guard let text = line["text"] as? String, let box = line["box"] as? [Double], box.count == 4,
        text.localizedCaseInsensitiveContains(anchor!)
      else { return nil }
      return ["x": box[0], "y": box[1], "width": box[2], "height": box[3]]
    }
    return ["matches": boxes]
  }
  var result = ocr
  result["dhash"] = try differenceHash(image)
  result["width"] = image.width
  result["height"] = image.height
  if p["include_image"] as? Bool != false {
    guard let png = NSBitmapImageRep(cgImage: image).representation(using: .png, properties: [:]),
      png.count < 7_000_000
    else { throw SpikeError("image_too_large") }
    result["png_base64"] = png.base64EncodedString()
  }
  return result
}
