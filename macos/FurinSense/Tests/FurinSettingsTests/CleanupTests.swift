import Foundation
import Testing
@testable import FurinSettings

// The test double never sends writes to the macOS preferences daemon.
private final class MemoryDefaults: UserDefaults {
  var clears = 0
  var writes = 0
  override func removePersistentDomain(forName domainName: String) {
    #expect(domainName == "sh.furin.app")
    clears += 1
  }
  override func set(_ value: Any?, forKey defaultName: String) { writes += 1 }
  override func set(_ value: Bool, forKey defaultName: String) { writes += 1 }
  override func synchronize() -> Bool { true }
}

@Test @MainActor func cleanupRequiresConfirmationAndRetainsPartialFailures() async throws {
  let prefs = MemoryDefaults()
  let model = SettingsModel(defaults: prefs)
  var calls = 0
  let raw = #"{"failed":1,"items":[{"status":"removed","category":"skills","path":"skill"},{"status":"failed","category":"mcp","path":"config","reason":"invalid TOML"}]}"#
  func run(_ args: [String]) async throws -> Data {
    #expect(model.cleanup == .running)
    #expect(args == ["cleanup", "--yes"])
    calls += 1
    return Data(raw.utf8)
  }
  model.requestCleanup()
  #expect(model.cleanup == .confirm)
  model.cancelCleanup()
  await model.executeCleanup(run: run)
  #expect(calls == 0 && prefs.clears == 0 && model.cleanup == .idle)
  model.requestCleanup()
  await model.executeCleanup(run: run)
  guard case .finished(let report) = model.cleanup else { Issue.record("Missing result"); return }
  #expect(report.items.last?.reason == "invalid TOML" && report.failed == 1)
  #expect(calls == 1 && prefs.clears == 1 && model.erasedPreferences)
  model.cancelCleanup()
  #expect(model.cleanup.locksSettings)
  await model.executeCleanup(run: { _ in Data(#"{"failed":0,"items":[]}"#.utf8) })
  await model.executeCleanup(run: run)
  #expect(calls == 1 && prefs.clears == 2)
  model.language = .english
  model.showInDock.toggle()
  model.finishGuide()
  model.clearPreferences()
  #expect(prefs.writes == 0 && prefs.clears == 3)
}

@Test @MainActor func invalidCleanupResultIsRetryable() async {
  let prefs = MemoryDefaults()
  let model = SettingsModel(defaults: prefs)
  model.requestCleanup()
  await model.executeCleanup(run: { _ in Data("{}".utf8) })
  guard case .failed = model.cleanup else { Issue.record("Missing error"); return }
  #expect(!model.erasedPreferences && prefs.clears == 0)
}

@Test func cleanupTranslationsLoad() {
  #expect(InterfaceLanguage.english.text("cleanup.mcp") == "MCP entries")
  #expect(InterfaceLanguage.simplifiedChinese.text("cleanup.mcp") == "MCP 条目")
  #expect(InterfaceLanguage.simplifiedChinese.text("Uninstall & Cleanup") == "卸载与清理")
  #expect(InterfaceLanguage.simplifiedChinese.text("Clean up all Furin data?") == "清理 Furin 的所有痕迹？")
}

@Test @MainActor func resultSheetQuitsOnceWithoutReopeningOrWritingDefaults() async throws {
  for result in [#"{"failed":0,"items":[]}"#, #"{"failed":1,"items":[]}"#, "{}"] {
    let prefs = MemoryDefaults()
    let dir = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
    try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
    defer { try? FileManager.default.removeItem(at: dir) }
    let file = dir.appendingPathComponent("sh.furin.app.plist")
    let model = SettingsModel(defaults: prefs, preferencesFile: file)
    model.requestCleanup()
    #expect(!model.beginCleanupExit())
    await model.executeCleanup { _ in
      #expect(!model.beginCleanupExit())
      return Data(result.utf8)
    }
    #expect(model.cleanup.presentsSheet)
    #expect(model.beginCleanupExit())
    let empty = try PropertyListSerialization.data(fromPropertyList: [:], format: .binary, options: 0)
    try empty.write(to: file)
    model.clearPreferences()
    #expect(!FileManager.default.fileExists(atPath: file.path))
    model.cancelCleanup()
    model.requestCleanup()
    await model.executeCleanup { _ in Issue.record("Retried during quit"); return Data() }
    #expect(model.cleanup == .quitting && !model.cleanup.presentsSheet && model.cleanup.locksSettings)
    #expect(!model.beginCleanupExit())
    model.language = .english
    model.showInDock.toggle()
    model.finishGuide()
    #expect(prefs.writes == 0)
  }
}
