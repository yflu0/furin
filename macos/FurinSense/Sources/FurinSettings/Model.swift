import AppKit
import ApplicationServices
import Foundation

struct WatchRow: Decodable, Identifiable {
  let id: String
  let probe: String
  let target: String?
  let condition: String
  let state: String
  let deadline: Int64
  var due: Date { Date(timeIntervalSince1970: Double(deadline) / 1000) }
}

struct Activity: Decodable, Identifiable {
  let id: String
  let job: String
  let target: String?
  let summary: String?
  let kind: String
  let time: Int64
  var date: Date { Date(timeIntervalSince1970: Double(time) / 1000) }
}

struct Snapshot: Decodable {
  struct Daemon: Decodable {
    let pid: Int?
    let version: String?
    let matches: Int?
    let jobs: [WatchRow]
    let activity: [Activity]
  }
  struct Permissions: Decodable {
    let screenRecording: Bool
    let accessibility: Bool
    let ocrReady: Bool?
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
        if args == ["cleanup", "--yes"], let report = try? decode(CleanupReport.self, data), report.failed > 0 {
          return data
        }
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
  private let defaults: UserDefaults
  private let preferencesDomain: String
  private let preferencesFile: URL?
  init(defaults: UserDefaults = .standard, preferencesDomain: String = "sh.furin.app", preferencesFile: URL? = nil) {
    self.preferencesDomain = preferencesDomain
    self.preferencesFile = preferencesFile
    self.defaults = defaults
    language = InterfaceLanguage(rawValue: defaults.string(forKey: "language") ?? "") ?? .system
    showInDock = defaults.object(forKey: "showInDock") as? Bool ?? true
    guideStep = defaults.bool(forKey: "hasCompletedOnboarding") ? nil : 0
  }
  @Published private(set) var cleanup: CleanupPhase = .idle
  private(set) var erasedPreferences = false

  func requestCleanup() {
    guard !working, cleanup == .idle else { return }
    cleanup = .confirm
  }

  func cancelCleanup() {
    if cleanup == .confirm { cleanup = .idle }
  }

  func executeCleanup(run: ([String]) async throws -> Data = LocalCLI.run) async {
    switch cleanup {
    case .confirm, .failed: break
    case .finished(let report) where report.failed > 0: break
    default: return
    }
    cleanup = .running
    do {
      let report = try decode(CleanupReport.self, await run(["cleanup", "--yes"]))
      erasedPreferences = true
      clearPreferences()
      cleanup = .finished(report)
    } catch {
      cleanup = .failed(error.localizedDescription)
    }
  }

  func beginCleanupExit() -> Bool {
    switch cleanup {
    case .finished, .failed:
      erasedPreferences = true
      cleanup = .quitting
      return true
    default: return false
    }
  }

  func clearPreferences() {
    guard erasedPreferences else { return }
    defaults.removePersistentDomain(forName: preferencesDomain)
    defaults.synchronize()
    // cfprefsd can materialize an empty binary plist when synchronizing the deletion.
    if let preferencesFile,
       let attributes = try? FileManager.default.attributesOfItem(atPath: preferencesFile.path),
       attributes[.type] as? FileAttributeType == .typeRegular,
       let size = attributes[.size] as? Int, size <= 4096,
       let data = try? Data(contentsOf: preferencesFile),
       let values = try? PropertyListSerialization.propertyList(from: data, format: nil) as? [String: Any],
       values.isEmpty {
      try? FileManager.default.removeItem(at: preferencesFile)
    }
  }

  @Published var language: InterfaceLanguage {
    didSet { if !erasedPreferences { defaults.set(language.rawValue, forKey: "language") } }
  }
  @Published var showInDock: Bool {
    didSet {
      guard !erasedPreferences else { return }
      defaults.set(showInDock, forKey: "showInDock")
      NSApp.setActivationPolicy(showInDock ? .regular : .accessory)
    }
  }
  @Published var guideStep: Int?
  @Published private(set) var updateState: UpdateState = .idle
  @Published private(set) var installPhase: InstallPhase = .idle
  private var installTask: Task<Void, Never>?
  private var quittingDuringInstall = false
  private var alignment = ServiceAlignment()
  @Published var revealUpdates = false

  func showUpdateDetails() {
    guideStep = nil
    page = .about
    revealUpdates = true
  }

  func checkForUpdates(afterInstallFailure: Bool = false) {
    guard updateState != .checking, installTask == nil else { return }
    installPhase = .idle
    updateState = .checking
    Task {
      updateState = await UpdateChecker.check()
      if afterInstallFailure, case .available = updateState {
        installPhase = .failed("The update could not be installed. The previous app has been restored.")
      }
    }
  }

  func installUpdate(_ update: AvailableUpdate) {
    guard installTask == nil, !working, cleanup == .idle, updateState == .available(update) else { return }
    working = true
    installPhase = .downloading(0, 0)
    installTask = Task {
      var installed = false
      do {
        try await UpdateInstaller.install(update, at: Bundle.main.bundleURL) { phase in
          if case .downloading(let bytes, _) = phase {
            guard case .downloading(let previous, _) = self.installPhase, bytes >= previous else { return }
          }
          self.installPhase = phase
        }
        installed = true
      } catch {
        installPhase = Task.isCancelled ? .idle : .failed((error as? InstallFailure)?.rawValue ?? error.localizedDescription)
      }
      installTask = nil
      working = false
      if quittingDuringInstall { NSApp.reply(toApplicationShouldTerminate: true) }
      else if installed { NSApp.terminate(nil) }
    }
  }

  func finishInstallBeforeQuitting() -> Bool {
    guard let installTask else { return false }
    quittingDuringInstall = true
    installTask.cancel()
    return true
  }

  func cancelDownload() {
    if case .downloading = installPhase { installTask?.cancel() }
  }

  @Published var cliInstalled = false
  func finishGuide() {
    guard !erasedPreferences else { return }
    defaults.set(true, forKey: "hasCompletedOnboarding")
    guideStep = nil
  }
  func t(_ key: String) -> String { language.text(key) }
  var connectedCount: Int { Set((Array(skills.values) + Array(servers.values)).filter { $0.status == "connected" }.map(\.target)).count }
  func copy(_ text: String) {
    NSPasteboard.general.clearContents()
    feedback = NSPasteboard.general.setString(text, forType: .string) ? "Command copied." : "Could not write to the clipboard."
  }
  @Published var page: SectionPage = .status
  @Published private(set) var snapshot: Snapshot?
  @Published private(set) var agents: AgentState?
  @Published private(set) var refreshing = false
  @Published private(set) var working = false
  @Published var failureDetails: String?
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
    guard statusError == nil else { return t("Status unavailable") }
    guard let snapshot else { return t("Checking services…") }
    guard let daemon = snapshot.daemon else { return t("Daemon offline") }
    let count = daemon.jobs.count
    return t("Daemon running") + " · " + t("Active watches") + " " + String(count)
  }

  func refresh() async {
    guard !cleanup.locksSettings, !refreshing else { return }
    let home = ProcessInfo.processInfo.environment["HOME"] ?? NSHomeDirectory()
    let link = URL(fileURLWithPath: home).appendingPathComponent(".local/bin/furin")
    let cli = CLILink.inspect(link, bundled: Bundle.main.resourceURL?.appendingPathComponent("bin/furin"))
    cliInstalled = cli == .current
    refreshing = true
    defer { refreshing = false }
    do {
      let current = try decode(Snapshot.self, await LocalCLI.run(["status"]))
      snapshot = current
      statusError = nil
      await alignServices(daemon: current.daemon?.version, cli: cli)
    } catch {
      snapshot = nil
      statusError = error.localizedDescription
    }
    screenGranted = snapshot?.sense?.screenRecording ?? CGPreflightScreenCaptureAccess()
    axGranted = snapshot?.sense?.accessibility ?? AXIsProcessTrusted()
  }
  private func alignServices(daemon: String?, cli: CLILink) async {
    guard !working, cleanup == .idle, !alignment.attempted, Bundle.main.bundleIdentifier == "sh.furin.app" else { return }
    let older = ServiceAlignment.older(daemon, than: UpdateChecker.currentVersion)
    guard older || cli == .stale else { return }
    if older { await refreshServices() }
    let managed = agents?.installed == true || agents?.loaded == true
    guard !working, cleanup == .idle, alignment.begin(older: older, managed: managed, link: cli) else { return }
    working = true
    defer { working = false }
    feedback = "Updating background components…"
    failureDetails = nil
    do {
      if older && managed {
        _ = try await LocalCLI.run(["service", "reinstall"])
        let current = try decode(Snapshot.self, await LocalCLI.run(["status"]))
        snapshot = current
        guard current.daemon?.version == UpdateChecker.currentVersion else {
          throw CommandFailure(message: "The daemon did not report the app version.")
        }
      }
      if cli == .stale {
        _ = try await LocalCLI.run(["cli", "install"])
        cliInstalled = true
      }
      feedback = "Background components are up to date."
    } catch {
      feedback = "Open Settings → Background services and choose Reinstall & Enable."
      failureDetails = error.localizedDescription
    }
  }

  func enableServices() {
    let home = ProcessInfo.processInfo.environment["HOME"] ?? NSHomeDirectory()
    let link = URL(fileURLWithPath: home).appendingPathComponent(".local/bin/furin")
    let cli = CLILink.inspect(link, bundled: Bundle.main.resourceURL?.appendingPathComponent("bin/furin"))
    perform(["service", agents?.installed == true ? "reinstall" : "install"],
            first: cli == .stale ? ["cli", "install"] : nil, success: "Background services enabled.")
  }

  private var lastPermissionRefresh: ContinuousClock.Instant?
  private var renewingPermissions = false
  func refreshPermissions() async {
    guard !cleanup.locksSettings, !renewingPermissions else { return }
    renewingPermissions = true
    defer { renewingPermissions = false }
    await refresh()
    guard !cleanup.locksSettings, snapshot?.sense?.screenRecording == false else { return }
    let now = ContinuousClock.now
    if let lastPermissionRefresh, now - lastPermissionRefresh < .seconds(10) { return }
    lastPermissionRefresh = now
    do {
      _ = try await LocalCLI.run(["service", "refresh-permissions"])
      await refresh()
    } catch {
      feedback = "Could not refresh permissions."
      failureDetails = error.localizedDescription
    }
  }

  func refreshServices() async {
    guard !cleanup.locksSettings else { return }
    do {
      agents = try decode(AgentState.self, await LocalCLI.run(["service", "status"]))
      serviceError = nil
    } catch {
      agents = nil
      serviceError = error.localizedDescription
    }
  }
  func refreshIntegrations() async {
    guard !cleanup.locksSettings else { return }
    do {
      async let skill = LocalCLI.run(["skill", "status"])
      async let mcp = LocalCLI.run(["mcp", "status"])
      let (a, b) = try await (skill, mcp)
      skills = Dictionary(uniqueKeysWithValues: try decode(IntegrationList.self, a).files.map { ($0.target, $0) })
      servers = Dictionary(uniqueKeysWithValues: try decode(IntegrationList.self, b).files.map { ($0.target, $0) })
      integrationError = nil
    } catch { integrationError = error.localizedDescription }
  }
  func perform(_ args: [String], first: [String]? = nil, success: String, copyJSON: Bool = false) {
    guard !cleanup.locksSettings, !working else { return }
    working = true
    feedback = nil
    failureDetails = nil
    Task {
      defer { working = false }
      do {
        if let first { _ = try await LocalCLI.run(first) }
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
      } catch {
        feedback = "Operation failed."
        failureDetails = error.localizedDescription
      }
      if args.first == "mcp" || args.first == "skill" { await refreshIntegrations() }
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
