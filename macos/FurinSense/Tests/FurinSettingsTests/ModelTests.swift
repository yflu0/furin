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
  #expect(InterfaceLanguage.simplifiedChinese.text("Run Setup Guide") == "重新打开新手引导")
}
