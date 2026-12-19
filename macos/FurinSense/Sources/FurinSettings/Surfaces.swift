import SwiftUI

extension Color {
  static func adaptive(_ light: UInt32, _ dark: UInt32) -> Color {
    Color(nsColor: NSColor(name: nil) { appearance in
      let rgb = appearance.bestMatch(from: [.aqua, .darkAqua]) == .darkAqua ? dark : light
      return NSColor(srgbRed: CGFloat(rgb >> 16) / 255, green: CGFloat((rgb >> 8) & 255) / 255,
                     blue: CGFloat(rgb & 255) / 255, alpha: 1)
    })
  }
  static let furinCanvas = adaptive(0xf5f5f7, 0x18181b)
  static let furinSidebar = adaptive(0xefefef, 0x141416)
  static let furinSurface = adaptive(0xffffff, 0x212125)
  static let furinEdge = Color.primary.opacity(0.07)
}

struct Hairline: View {
  @Environment(\.displayScale) private var scale
  var body: some View { Color.furinEdge.frame(height: 1 / scale).accessibilityHidden(true) }
}

struct QuietButton: ButtonStyle {
  var prominent = false
  @Environment(\.isEnabled) private var enabled
  @Environment(\.displayScale) private var scale
  func makeBody(configuration: Configuration) -> some View {
    configuration.label.font(.system(size: 12, weight: .medium))
      .padding(.horizontal, 10).frame(minHeight: 29)
      .foregroundStyle(prominent ? Color.white : Color.primary)
      .background(prominent ? Color.accentColor : Color.primary.opacity(configuration.isPressed ? 0.13 : 0.065),
                  in: RoundedRectangle(cornerRadius: 8))
      .overlay { RoundedRectangle(cornerRadius: 8).strokeBorder(Color.furinEdge, lineWidth: 1 / scale) }
      .opacity(enabled ? (configuration.isPressed ? 0.8 : 1) : 0.5)
  }
}

extension View {
  func panel(vertical: CGFloat = 18) -> some View {
    modifier(PanelSurface(vertical: vertical))
  }
  func actionStyle(_ prominent: Bool) -> some View { buttonStyle(QuietButton(prominent: prominent)) }
}

private struct PanelSurface: ViewModifier {
  let vertical: CGFloat
  @Environment(\.displayScale) private var scale
  func body(content: Content) -> some View {
    let shape = RoundedRectangle(cornerRadius: 14)
    content.padding(.horizontal, 18).padding(.vertical, vertical).frame(maxWidth: .infinity, alignment: .leading)
      .background(Color.furinSurface, in: shape)
      .overlay { shape.strokeBorder(Color.furinEdge, lineWidth: 1 / scale).allowsHitTesting(false) }
  }
}
