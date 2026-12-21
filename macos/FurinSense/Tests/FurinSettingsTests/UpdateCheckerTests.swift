import Foundation
import Testing
@testable import FurinSettings

@Test func semanticVersionPrecedence() throws {
  let installed = try #require(SemanticVersion("v1.2.9"))
  #expect(installed == SemanticVersion("1.2.9+build.2"))
  for tag in ["1.2.10", "1.3.0", "2.0.0"] {
    let newer = try #require(SemanticVersion(tag))
    #expect(installed < newer)
    #expect(!(newer < installed))
  }
  let rc2 = try #require(SemanticVersion("1.2.9-rc.2"))
  let rc10 = try #require(SemanticVersion("1.2.9-rc.10"))
  #expect(rc2 < rc10 && rc10 < installed)
  for tag in ["", "v1", "1.2", "1.2.3.4", "01.2.3", "1.-1.3", "1.2.a", "v1.2.3 ", "1.2.3-01", "1.2.3+"] {
    #expect(SemanticVersion(tag) == nil)
  }
}

private let releases = "https://github.com/yflu0/furin/releases/"
private let filename = "Furin-0.1.2-arm64.dmg"
private func asset(_ name: String) -> [String: String] {
  ["name": name, "browser_download_url": releases + "download/v0.1.2/" + name]
}
private func result(current: String = "0.1.1", tag: String = "v0.1.2", draft: Bool = false,
                    prerelease: Bool = false, page: String = releases + "tag/v0.1.2",
                    assets: [[String: String]] = []) throws -> UpdateState {
  let json: [String: Any] = ["tag_name": tag, "draft": draft, "prerelease": prerelease, "html_url": page,
                             "body": "  New release notes.\n", "assets": assets]
  let data = try JSONSerialization.data(withJSONObject: json)
  return UpdateChecker.result(data, status: 200, current: current)
}

@Test func choosesAppleSiliconImageAndReleasePage() throws {
  let assets = [asset(filename + ".sha256"), asset("Furin-0.1.2-x86_64.dmg"), asset(filename)]
  guard case let .available(update) = try result(assets: assets) else {
    Issue.record("Expected an available update")
    return
  }
  #expect(update.tag == "v0.1.2")
  #expect(update.page.absoluteString == releases + "tag/v0.1.2")
  #expect(update.dmg?.absoluteString == releases + "download/v0.1.2/" + filename)
  #expect(update.checksum?.lastPathComponent == filename + ".sha256")
  #expect(update.summary == "New release notes.")
}

@Test func releaseWithoutUsableImageStillOffersNotes() throws {
  let unsafe = ["name": filename, "browser_download_url": "file:///tmp/" + filename]
  for assets in [[], [asset(filename + ".sha256")], [unsafe]] {
    guard case let .available(update) = try result(assets: assets) else {
      Issue.record("Expected a release page")
      continue
    }
    #expect(update.dmg == nil)
    #expect(update.page.absoluteString == releases + "tag/v0.1.2")
  }
  #expect(try result(page: "https://example.com/tag/v0.1.2") == .failed(.invalid))
}

@Test func missingOrWrongVersionChecksumAllowsOnlyManualDownload() throws {
  for name in ["Furin-0.1.1-arm64.dmg.sha256", "Furin-0.1.2-x86_64.dmg.sha256", "other"] {
    guard case let .available(update) = try result(assets: [asset(filename), asset(name)]) else {
      Issue.record("Expected release details")
      return
    }
    #expect(update.dmg != nil && update.checksum == nil)
  }
}

@Test func onlyNewerStableReleasesAreOffered() throws {
  #expect(try result(current: "0.1.2") == .current)
  #expect(try result(current: "0.2.0") == .current)
  #expect(try result(draft: true) == .failed(.noRelease))
  #expect(try result(prerelease: true) == .failed(.noRelease))
  #expect(try result(tag: "v0.1.2-beta") == .failed(.noRelease))
  #expect(try result(tag: "unknown") == .failed(.invalid))
}

@Test func updateRequestAndResponseErrors() {
  let request = UpdateChecker.request(version: "0.1.1")
  #expect(request.url?.absoluteString == "https://api.github.com/repos/yflu0/furin/releases/latest")
  #expect(request.timeoutInterval == 10)
  #expect(request.allHTTPHeaderFields == ["User-Agent": "Furin/0.1.1", "Accept": "application/vnd.github+json", "Accept-Language": "*"])
  #expect(request.httpMethod == "GET" && request.httpBody == nil)
  #expect(UpdateChecker.currentVersion == "0.1.1")
  for status in [403, 429] {
    #expect(UpdateChecker.result(Data(), status: status, current: "0.1.1") == .failed(.rateLimit))
  }
  #expect(UpdateChecker.result(Data(), status: 503, current: "0.1.1") == .failed(.service))
  #expect(UpdateChecker.result(Data(), status: 200, current: "0.1.1") == .failed(.invalid))
}

@Test @MainActor func menuRevealsUpdateDetailsOnAboutPage() {
  let model = SettingsModel()
  model.page = .settings
  model.guideStep = 1
  model.showUpdateDetails()
  #expect(model.guideStep == nil)
  #expect(model.page == .about)
  #expect(model.revealUpdates)
}

@Test func updateMessagesLoadInBothLanguages() {
  for (key, chinese) in [
    ("View Release Notes", "查看发布说明"), ("Download & Install", "下载并安装"),
    ("Preparing installation…", "正在准备安装…"), ("Verifying disk image…", "正在校验磁盘映像…"),
    ("Version", "版本"), ("Check for Updates…", "检查更新…"), ("Check for Updates", "检查更新"),
    ("Checking…", "正在检查…"), ("Open Release Page", "打开 Release 页面"), ("Download DMG", "下载 DMG"),
    ("Furin is up to date.", "Furin 已是最新版本。"), ("Furin %@ is available.", "发现新版本 Furin %@。"),
    (UpdateFailure.rateLimit.rawValue, "GitHub 暂时限制了请求，请稍后重试。"), ("Retry", "重试")
  ] {
    #expect(InterfaceLanguage.english.text(key) == key)
    #expect(InterfaceLanguage.simplifiedChinese.text(key) == chinese)
  }
}
