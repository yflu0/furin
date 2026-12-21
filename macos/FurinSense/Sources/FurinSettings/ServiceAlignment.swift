import Foundation

enum CLILink {
  case absentOrUnmanaged, current, stale

  static func inspect(_ link: URL, bundled: URL?) -> Self {
    guard let bundled, let destination = try? FileManager.default.destinationOfSymbolicLink(atPath: link.path)
    else { return .absentOrUnmanaged }
    if link.resolvingSymlinksInPath().standardizedFileURL == bundled.resolvingSymlinksInPath().standardizedFileURL {
      return .current
    }
    return destination.hasSuffix("/Furin.app/Contents/Resources/bin/furin") ? .stale : .absentOrUnmanaged
  }
}

struct ServiceAlignment {
  private(set) var attempted = false

  static func older(_ daemon: String?, than app: String) -> Bool {
    guard let daemon, let running = SemanticVersion(daemon), let current = SemanticVersion(app) else { return false }
    return running < current
  }

  mutating func begin(older: Bool, managed: Bool, link: CLILink) -> Bool {
    guard !attempted, (older && managed) || link == .stale else { return false }
    attempted = true
    return true
  }
}
