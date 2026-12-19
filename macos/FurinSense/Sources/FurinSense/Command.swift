import AppKit

struct SpikeError: Error {
  let code: String
  init(_ code: String) { self.code = code }
}

func writeJSON(_ value: Any, to handle: FileHandle = .standardOutput) throws {
  let data = try JSONSerialization.data(withJSONObject: value, options: [.sortedKeys])
  try handle.write(contentsOf: data + Data([10]))
}

@main
struct Command {
  @MainActor
  static func main() async {
    do {
      let args = Array(CommandLine.arguments.dropFirst())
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
