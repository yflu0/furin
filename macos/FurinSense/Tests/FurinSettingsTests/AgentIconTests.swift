import SwiftUI
import Testing
@testable import FurinSettings

@MainActor
@Test(arguments: AgentBrand.allCases)
func agentIconRendersInBothAppearances(_ brand: AgentBrand) throws {
  for scheme in [ColorScheme.light, .dark] {
    let source = try #require(brand.image(for: scheme))
    #expect(source.isValid)

    let view = AgentIcon(brand: brand)
      .background(Color.furinSurface)
      .environment(\.colorScheme, scheme)
    let renderer = ImageRenderer(content: view)
    renderer.scale = 2
    let pixels = NSBitmapImageRep(cgImage: try #require(renderer.cgImage))
    #expect(pixels.pixelsWide == 64 && pixels.pixelsHigh == 64)

    var contrastingPixels = 0
    for y in 0..<pixels.pixelsHigh {
      for x in 0..<pixels.pixelsWide {
        guard let color = pixels.colorAt(x: x, y: y)?.usingColorSpace(.sRGB) else { continue }
        let brightness = 0.2126 * color.redComponent + 0.7152 * color.greenComponent + 0.0722 * color.blueComponent
        if scheme == .dark ? brightness > 0.55 : brightness < 0.65 { contrastingPixels += 1 }
      }
    }
    #expect(contrastingPixels > 200)
    if brand == .codex {
      // Halfway down the tile's left margin, outside the colored cloud.
      let tile = try #require(pixels.colorAt(x: 10, y: 32)?.usingColorSpace(.sRGB))
      #expect(scheme == .dark ? tile.redComponent > 0.8 : tile.redComponent < 0.35)
    }
  }
}
