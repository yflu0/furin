import AppKit

struct SpikeError: Error {
  let code: String
  init(_ code: String) { self.code = code }
}

func writeJSON(_ value: Any, to handle: FileHandle = .standardOutput) throws {
  let data = try JSONSerialization.data(withJSONObject: value, options: [.sortedKeys])
  try handle.write(contentsOf: data + Data([10]))
}

func opensSettings(_ arguments: [String]) -> Bool {
  arguments.allSatisfy { $0.hasPrefix("-psn_") }
}

// Keep SwiftUI and the status item out of the launchd service process.
@MainActor
private func openSettings() throws {
  let bundle = Bundle.main
  let library = "libFurinSettings.dylib"
  let candidates = [bundle.privateFrameworksURL, bundle.executableURL?.deletingLastPathComponent()]
  guard let url = candidates.compactMap({ $0?.appendingPathComponent(library) })
    .first(where: { FileManager.default.fileExists(atPath: $0.path) }),
    let module = dlopen(url.path, RTLD_NOW | RTLD_LOCAL),
    let entry = dlsym(module, "FurinRunSettings") else {
    throw SpikeError("settings_unavailable")
  }
  let run = unsafeBitCast(entry, to: (@convention(c) () -> Void).self)
  run()
}

@main
struct Command {
  @MainActor
  static func main() async {
    do {
      let args = Array(CommandLine.arguments.dropFirst())
      if opensSettings(args) { try openSettings(); return }
      switch args.first {
      case "serve" where args.count == 1: try await serve()
      case "windows" where args.count == 1:
        try writeJSON(windowList())
      case "ocr-test" where args == ["ocr-test"] || args == ["ocr-test", "--matrix"]:
        try writeJSON(ocrTest(matrix: args.count == 2))
      case "power-test" where args.count == 1:
        try writeJSON(powerTest())
      case "capture-test" where args.count == 1:
        try writeJSON(await captureTest())
      case "--help":
        print("Usage: FurinSense serve | windows | ocr-test [--matrix] | capture-test | power-test")
      default:
        throw SpikeError("invalid_arguments")
      }
    } catch {
      let nsError = error as NSError
      try? writeJSON(
        [
          "error": (error as? SpikeError)?.code ?? "framework_error",
          "domain": nsError.domain, "code": nsError.code,
        ], to: .standardError)
      exit(1)
    }
  }
}
