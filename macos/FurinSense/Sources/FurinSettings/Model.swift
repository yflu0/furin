import AppKit
import ApplicationServices
import Foundation

struct WatchRow: Decodable, Identifiable {
  let id: String
  let probe: String
  let condition: String
  let state: String
  let deadline: Int64
  var due: Date { Date(timeIntervalSince1970: Double(deadline) / 1000) }
}

struct Activity: Decodable, Identifiable {
  let id: String
  let job: String
  let kind: String
  let time: Int64
  var date: Date { Date(timeIntervalSince1970: Double(time) / 1000) }
}

struct Snapshot: Decodable {
  struct Daemon: Decodable {
    let jobs: [WatchRow]
    let activity: [Activity]
  }
  struct Permissions: Decodable {
    let screenRecording: Bool
    let accessibility: Bool
  }
  let stateDir: String
  let daemon: Daemon?
  let sense: Permissions?
  let chromeHost: Bool
}

struct AgentState: Decodable {
  struct Helper: Decodable {
    let installed: Bool
    let loaded: Bool
  }
  let installed: Bool
  let loaded: Bool
  let sense: Helper
}

func decode<T: Decodable>(_ type: T.Type, _ data: Data) throws -> T {
  let decoder = JSONDecoder()
  decoder.keyDecodingStrategy = .convertFromSnakeCase
  return try decoder.decode(type, from: data)
}

struct Integration: Decodable {
  let target: String
  let path: String
  let detected: Bool
  let status: String
}
struct IntegrationList: Decodable { let files: [Integration] }

struct CommandFailure: LocalizedError {
  let message: String
  var errorDescription: String? { message }
}

enum LocalCLI {
  static func run(_ args: [String]) async throws -> Data {
    guard let url = Bundle.main.resourceURL?.appendingPathComponent("bin/furin"),
      FileManager.default.isExecutableFile(atPath: url.path) else {
      throw CommandFailure(message: "The bundled CLI could not be found.")
    }
    return try await Task.detached(priority: .utility) {
      let process = Process()
      process.executableURL = url
      process.arguments = ["--json"] + args
      let output = Pipe()
      process.standardOutput = output
      process.standardInput = FileHandle.nullDevice
      process.standardError = FileHandle.nullDevice
      try process.run()
      let data = try output.fileHandleForReading.readToEnd() ?? Data()
      process.waitUntilExit()
      if process.terminationStatus != 0 {
        struct Failure: Decodable { let error: String }
        let message = (try? decode(Failure.self, data))?.error ?? "Command failed (exit \(process.terminationStatus))."
        throw CommandFailure(message: message)
      }
      return data
    }.value
  }
}

enum SectionPage: String, CaseIterable, Identifiable {
  case status = "Status", setup = "Setup", settings = "Settings", about = "About"
  var id: Self { self }
  var icon: String {
    switch self {
    case .status: "waveform.path.ecg"
    case .setup: "puzzlepiece.extension"
    case .settings: "gearshape"
    case .about: "info.circle"
    }
  }
}

@MainActor
final class SettingsModel: ObservableObject {
  @Published var page: SectionPage = .status
  @Published private(set) var snapshot: Snapshot?
  @Published private(set) var agents: AgentState?
  @Published private(set) var refreshing = false
  @Published private(set) var working = false
  @Published var feedback: String?
  @Published var statusError: String?
  @Published private(set) var skills: [String: Integration] = [:]
  @Published private(set) var servers: [String: Integration] = [:]
  @Published var integrationError: String?
  @Published var serviceError: String?
  @Published var screenGranted = CGPreflightScreenCaptureAccess()
  @Published var axGranted = AXIsProcessTrusted()

  var stateDir: URL {
    let fallback = ProcessInfo.processInfo.environment["FURIN_HOME"] ?? NSHomeDirectory() + "/.furin"
    return URL(fileURLWithPath: snapshot?.stateDir ?? fallback, isDirectory: true)
  }
  var menuStatus: String {
    guard statusError == nil else { return "Status unavailable" }
    guard let snapshot else { return "Checking services…" }
    guard let daemon = snapshot.daemon else { return "Daemon: Offline" }
    let count = daemon.jobs.count
    return "Daemon: Running · \(count) active \(count == 1 ? "watch" : "watches")"
  }

  func refresh() async {
    guard !refreshing else { return }
    refreshing = true
    defer { refreshing = false }
    do {
      let current = try decode(Snapshot.self, await LocalCLI.run(["status"]))
      snapshot = current
      statusError = nil
    } catch {
      snapshot = nil
      statusError = error.localizedDescription
    }
    screenGranted = snapshot?.sense?.screenRecording ?? CGPreflightScreenCaptureAccess()
    axGranted = snapshot?.sense?.accessibility ?? AXIsProcessTrusted()
  }
  func refreshServices() async {
    do {
      agents = try decode(AgentState.self, await LocalCLI.run(["service", "status"]))
      serviceError = nil
    } catch {
      agents = nil
      serviceError = error.localizedDescription
    }
  }
  func refreshIntegrations() async {
    do {
      async let skill = LocalCLI.run(["skill", "status"])
      async let mcp = LocalCLI.run(["mcp", "status"])
      let (a, b) = try await (skill, mcp)
      skills = Dictionary(uniqueKeysWithValues: try decode(IntegrationList.self, a).files.map { ($0.target, $0) })
      servers = Dictionary(uniqueKeysWithValues: try decode(IntegrationList.self, b).files.map { ($0.target, $0) })
      integrationError = nil
    } catch { integrationError = error.localizedDescription }
  }
  func perform(_ args: [String], success: String, copyJSON: Bool = false) {
    guard !working else { return }
    working = true
    feedback = nil
    Task {
      defer { working = false }
      do {
        let data = try await LocalCLI.run(args)
        let result = try JSONSerialization.jsonObject(with: data) as? [String: Any]
        if result?["status"] as? String == "manual" && !copyJSON {
          throw CommandFailure(message: "This configuration requires manual editing. Use Copy Snippet in Setup.")
        }
        if copyJSON {
          let clipboard = try result?["snippet"].map { try JSONSerialization.data(withJSONObject: $0, options: [.prettyPrinted, .sortedKeys]) } ?? data
          let board = NSPasteboard.general
          board.clearContents()
          guard board.setString(String(decoding: clipboard, as: UTF8.self), forType: .string) else {
            throw CommandFailure(message: "Could not write to the clipboard.")
          }
        }
        feedback = success
      } catch { feedback = error.localizedDescription }
      if page == .setup { await refreshIntegrations() }
      if args.first == "service" { await refreshServices() }
      await refresh()
    }
  }
  @discardableResult func showData() -> Bool {
    guard NSWorkspace.shared.open(stateDir) else {
      feedback = "The data directory is unavailable. Start the daemon to create it."
      return false
    }
    return true
  }
  func showExtension() {
    if let dir = Bundle.main.resourceURL?.appendingPathComponent("chrome-extension"),
       FileManager.default.fileExists(atPath: dir.path) {
      NSWorkspace.shared.activateFileViewerSelecting([dir])
    } else { feedback = "The bundled extension could not be found." }
  }
}
