import Foundation
import Testing
@testable import FurinSettings

@Test func liveSnapshot() throws {
  let fixture = """
    {"state_dir":"/tmp/watch","daemon":{"jobs":[{"id":"j","probe":"fs","condition":"exists()","state":"running","deadline":123000}],
    "activity":[{"id":"sample-1","job":"j","kind":"observation","time":10000}]},"sense":{"screen_recording":true,"accessibility":false},"chrome_host":false}
    """
  let status = try decode(Snapshot.self, Data(fixture.utf8))
  #expect(status.daemon?.jobs.first?.due.timeIntervalSince1970 == 123)
  #expect(status.daemon?.activity.first?.date.timeIntervalSince1970 == 10)
  #expect(status.sense?.screenRecording == true)
}
@Test func offlineSnapshot() throws {
  let fixture = #"{"state_dir":"/tmp/watch","daemon":null,"sense":null,"chrome_host":false}"#
  let status = try decode(Snapshot.self, Data(fixture.utf8))
  #expect(status.daemon == nil && status.sense == nil)
}
@Test func independentAgents() throws {
  let fixture = #"{"installed":true,"loaded":false,"sense":{"installed":true,"loaded":true}}"#
  let agents = try decode(AgentState.self, Data(fixture.utf8))
  #expect(!agents.loaded && agents.sense.loaded)
}

@Test func integrationStatusDistinguishesManualSetup() throws {
  let fixture = #"{"files":[{"target":"opencode","path":"opencode.jsonc","detected":true,"status":"manual"}]}"#
  let result = try decode(IntegrationList.self, Data(fixture.utf8))
  #expect(result.files.first?.status == "manual")
  #expect(result.files.first?.detected == true)
}

@Test func languageFollowsSimplifiedChineseAndDefaultsToEnglish() {
  #expect(InterfaceLanguage.system.identifier(preferred: ["zh-CN"]) == "zh-Hans")
  #expect(InterfaceLanguage.system.identifier(preferred: ["zh-Hant-TW"]) == "en")
  #expect(InterfaceLanguage.system.identifier(preferred: ["de-DE"]) == "en")
  #expect(InterfaceLanguage.english.identifier(preferred: ["zh-CN"]) == "en")
}

@Test func aboutGuideRowIsLocalized() {
  #expect(InterfaceLanguage.simplifiedChinese.text("Setup guide") == "新手引导")
  #expect(InterfaceLanguage.simplifiedChinese.text("Reopen") == "重新打开")
  #expect(InterfaceLanguage.english.text("Setup guide") == "Setup guide")
  #expect(InterfaceLanguage.english.text("Reopen") == "Reopen")
}

// The GUI delegates parsing to its bundled CLI. Exercise the same JSON response
// for each on-disk configuration, including a malformed file that must survive.
@Test(.enabled(if: ProcessInfo.processInfo.environment["FURIN_TEST_CLI"] != nil))
func integrationRowsReflectActualConfigContents() throws {
  let cli = try #require(ProcessInfo.processInfo.environment["FURIN_TEST_CLI"])
  let root = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
  try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
  defer { try? FileManager.default.removeItem(at: root) }
  let config = root.appendingPathComponent("mcp_config.json")
  for (contents, expected) in [("", "disconnected"), ("  \t\n", "disconnected"), ("{}", "disconnected"), ("{", "conflict")] {
    try Data(contents.utf8).write(to: config)
    let process = Process()
    process.executableURL = URL(fileURLWithPath: cli)
    process.arguments = ["--json", "mcp", "status", "--target", "agy", "--config", config.path]
    let pipe = Pipe()
    process.standardOutput = pipe
    try process.run()
    let data = pipe.fileHandleForReading.readDataToEndOfFile()
    process.waitUntilExit()
    #expect(process.terminationStatus == 0)
    #expect(try decode(IntegrationList.self, data).files.first?.status == expected)
    #expect(try Data(contentsOf: config) == Data(contents.utf8))
  }
}
