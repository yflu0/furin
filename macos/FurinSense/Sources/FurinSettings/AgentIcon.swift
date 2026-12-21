import SwiftUI

enum AgentBrand: String, CaseIterable {
  case claude, codex, agy, pi, omp, opencode, cursor, other
  var title: String {
    switch self {
    case .claude: "Claude Code"
    case .codex: "Codex"
    case .agy: "Antigravity"
    case .pi: "Pi"
    case .omp: "Oh My Pi"
    case .opencode: "OpenCode"
    case .cursor: "Cursor"
    case .other: "Other Agents"
    }
  }

  func image(for scheme: ColorScheme) -> NSImage? {
    let name: String
    switch self {
    case .codex, .cursor, .opencode:
      name = rawValue + (scheme == .dark ? "-dark" : "-light")
    default:
      name = rawValue
    }
    let ext = self == .codex || self == .agy ? "png" : "svg"
    let bundle: Bundle = Bundle.main.bundleIdentifier == "sh.furin.app" ? .main : .module
    return bundle.url(forResource: name, withExtension: ext, subdirectory: "AgentIcons")
      .flatMap(NSImage.init(contentsOf:))
  }
}

struct AgentIcon: View {
  let brand: AgentBrand
  @Environment(\.colorScheme) private var scheme

  var body: some View {
    Group {
      if let image = brand.image(for: scheme) {
        Image(nsImage: image)
          .renderingMode(brand == .pi ? .template : .original)
          .resizable()
          .scaledToFit()
          .padding(inset)
      } else {
        Image(systemName: "terminal")
      }
    }
    .foregroundStyle(.primary)
    .frame(width: 32, height: 32)
    .accessibilityHidden(true)
  }

  // These transparent marks fill their source viewBox up to the edge.
  private var inset: CGFloat {
    switch brand {
    case .claude, .pi, .opencode: 4
    default: 0
    }
  }
}
