import AppKit
import ScreenCaptureKit

func orderedWindows() throws -> [[String: Any]] {
    guard let rows = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements],
                                                kCGNullWindowID) as? [[String: Any]]
    else { throw SpikeError("window_list_unavailable") }
    return rows
}

func windowList() throws -> [[String: Any]] {
    try orderedWindows().compactMap { row in
        guard row[kCGWindowLayer as String] as? Int == 0,
              let id = row[kCGWindowNumber as String],
              let bounds = row[kCGWindowBounds as String] else { return nil }
        return ["window_id": id, "bounds": bounds]
    }
}

@MainActor
private func fixture(_ frame: NSRect, color: NSColor) -> NSWindow {
    let window = NSWindow(contentRect: frame, styleMask: .borderless, backing: .buffered, defer: false)
    window.isReleasedWhenClosed = false
    window.hasShadow = false
    window.backgroundColor = color
    window.isOpaque = true
    window.ignoresMouseEvents = true
    window.level = .floating
    window.display()
    return window
}

@MainActor
private func sample(_ filter: SCContentFilter, rect: CGRect? = nil) async throws -> [Double] {
    let config = SCStreamConfiguration()
    config.width = rect == nil ? 160 : 4
    config.height = rect == nil ? 100 : 4
    if let rect { config.sourceRect = rect }
    config.showsCursor = false
    config.ignoreShadowsSingleWindow = true
    let image = try await SCScreenshotManager.captureImage(contentFilter: filter, configuration: config)
    let bitmap = NSBitmapImageRep(cgImage: image)
    guard let color = bitmap.colorAt(x: image.width / 2, y: image.height / 2)?.usingColorSpace(.sRGB)
    else { throw SpikeError("pixel_unavailable") }
    return [color.redComponent, color.greenComponent, color.blueComponent]
}

@MainActor
func captureTest() async throws -> [String: Any] {
    guard CGPreflightScreenCaptureAccess() else { throw SpikeError("screen_recording_permission_denied") }
    _ = NSApplication.shared
    guard let screen = NSScreen.main else { throw SpikeError("screen_unavailable") }
    let area = screen.visibleFrame
    let frame = NSRect(x: area.midX, y: area.midY, width: 160, height: 100)
    let target = fixture(frame, color: .red)
    let cover = fixture(frame, color: .blue)
    defer { cover.close(); target.close() }

    target.orderFrontRegardless()
    try await Task.sleep(for: .milliseconds(300))
    let content = try await SCShareableContent.excludingDesktopWindows(true, onScreenWindowsOnly: true)
    guard let window = content.windows.first(where: { $0.windowID == UInt32(target.windowNumber) })
    else { throw SpikeError("fixture_window_unavailable") }
    guard let display = content.displays.first(where: { $0.frame.contains(window.frame) })
    else { throw SpikeError("fixture_display_unavailable") }
    let desktop = SCContentFilter(display: display, excludingWindows: [])
    let center = CGRect(x: window.frame.midX - display.frame.minX - 2,
                        y: window.frame.midY - display.frame.minY - 2, width: 4, height: 4)
    let filter = SCContentFilter(desktopIndependentWindow: window)
    let exposed = try await sample(desktop, rect: center)
    guard exposed[0] > 0.7, exposed[2] < 0.4 else { throw SpikeError("visible_fixture_obstructed") }
    let visible = try await sample(filter)
    cover.orderFrontRegardless()
    try await Task.sleep(for: .milliseconds(300))
    let order = try orderedWindows().compactMap { $0[kCGWindowNumber as String] as? Int }
    guard let front = order.firstIndex(of: cover.windowNumber),
          let back = order.firstIndex(of: target.windowNumber), front < back,
          cover.frame == target.frame else { throw SpikeError("occlusion_unconfirmed") }
    let covered = try await sample(desktop, rect: center)
    guard covered[2] > 0.7, covered[0] < 0.4 else { throw SpikeError("cover_pixel_unconfirmed") }
    return ["screen_recording": true, "cover_in_front": true, "visible_rgb": visible,
            "occluded_rgb": try await sample(filter), "desktop_before_rgb": exposed,
            "desktop_after_rgb": covered]
}
