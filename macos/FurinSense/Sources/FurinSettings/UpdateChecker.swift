import Foundation

// Build metadata does not affect SemVer precedence. Keep numeric identifiers as
// strings so that even a version larger than Int.max compares correctly.
struct SemanticVersion: Comparable {
  private let core: [Substring]
  private let prerelease: [Substring]
  var isPrerelease: Bool { !prerelease.isEmpty }

  init?(_ tag: String) {
    let version = tag.hasPrefix("v") ? tag.dropFirst() : tag[...]
    guard let match = version.wholeMatch(of: /([0-9]+\.[0-9]+\.[0-9]+)(?:-([0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*))?(?:\+[0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*)?/) else { return nil }
    core = match.1.split(separator: ".")
    prerelease = match.2?.split(separator: ".") ?? []
    guard (core + prerelease).allSatisfy({ !$0.hasPrefix("0") || $0.count == 1 || !$0.allSatisfy(\.isNumber) }) else { return nil }
  }

  private static func precedes(_ lhs: Substring, _ rhs: Substring) -> Bool {
    let a = lhs.allSatisfy(\.isNumber)
    let b = rhs.allSatisfy(\.isNumber)
    if a != b { return a }
    if a && lhs.count != rhs.count { return lhs.count < rhs.count }
    return lhs < rhs
  }

  static func < (lhs: Self, rhs: Self) -> Bool {
    if lhs.core != rhs.core { return lhs.core.lexicographicallyPrecedes(rhs.core, by: precedes) }
    if lhs.isPrerelease != rhs.isPrerelease { return lhs.isPrerelease }
    return lhs.prerelease.lexicographicallyPrecedes(rhs.prerelease, by: precedes)
  }
}

struct AvailableUpdate: Equatable {
  let tag: String
  let summary: String
  let page: URL
  let dmg: URL?
  let checksum: URL?
  var version: String { tag.hasPrefix("v") ? String(tag.dropFirst()) : tag }
}

enum UpdateState: Equatable {
  case idle, checking, current
  case available(AvailableUpdate)
  case failed(UpdateFailure)
}

enum UpdateFailure: String, Error {
  case timeout = "The update check timed out."
  case network = "Could not reach GitHub. Check your connection."
  case rateLimit = "GitHub is limiting requests. Try again later."
  case noRelease = "No stable release is available yet."
  case service = "GitHub could not complete the update check."
  case invalid = "Could not read the release information."
}

enum UpdateChecker {
  static var currentVersion: String {
    if Bundle.main.bundleIdentifier == "sh.furin.app",
       let version = Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String { return version }
    return "0.1.3"
  }

  private struct Release: Decodable {
    struct Asset: Decodable {
      let name: String
      let browserDownloadUrl: String
    }
    let tagName: String
    let draft, prerelease: Bool
    let body: String?
    let htmlUrl: String
    let assets: [Asset]
  }

  static func request(version: String) -> URLRequest {
    let endpoint = URL(string: "https://api.github.com/repos/yflu0/furin/releases/latest")!
    var request = URLRequest(url: endpoint, cachePolicy: .reloadIgnoringLocalCacheData, timeoutInterval: 10)
    request.setValue("application/vnd.github+json", forHTTPHeaderField: "Accept")
    // CFNetwork otherwise sends the user's preferred languages.
    request.setValue("*", forHTTPHeaderField: "Accept-Language")
    request.setValue("Furin/" + version, forHTTPHeaderField: "User-Agent")
    return request
  }

  static func check() async -> UpdateState {
    let configuration = URLSessionConfiguration.ephemeral
    configuration.httpCookieStorage = nil
    configuration.urlCredentialStorage = nil
    configuration.timeoutIntervalForResource = 10
    let session = URLSession(configuration: configuration)
    defer { session.finishTasksAndInvalidate() }
    do {
      let (data, response) = try await session.data(for: request(version: currentVersion))
      return result(data, status: (response as? HTTPURLResponse)?.statusCode, current: currentVersion)
    } catch let error as URLError where error.code == .timedOut {
      return .failed(.timeout)
    } catch {
      return .failed(.network)
    }
  }

  static func result(_ data: Data, status: Int?, current: String) -> UpdateState {
    switch status {
    case 200: break
    case 403, 429: return .failed(.rateLimit)
    case 404: return .failed(.noRelease)
    default: return .failed(.service)
    }
    let decoder = JSONDecoder()
    decoder.keyDecodingStrategy = .convertFromSnakeCase
    guard let release = try? decoder.decode(Release.self, from: data) else { return .failed(.invalid) }
    guard !release.draft && !release.prerelease else { return .failed(.noRelease) }
    guard let latest = SemanticVersion(release.tagName), let installed = SemanticVersion(current) else { return .failed(.invalid) }
    guard !latest.isPrerelease else { return .failed(.noRelease) }
    guard installed < latest else { return .current }

    guard let page = releaseURL(release.htmlUrl, path: "tag/" + release.tagName) else {
      return .failed(.invalid)
    }
    let version = release.tagName.hasPrefix("v") ? String(release.tagName.dropFirst()) : release.tagName
    let name = "Furin-" + version + "-arm64.dmg"
    func assetURL(_ name: String) -> URL? {
      release.assets.lazy.filter { $0.name == name }.compactMap {
        releaseURL($0.browserDownloadUrl, path: "download/" + release.tagName + "/" + name)
      }.first
    }
    let notes = release.body?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
    return .available(AvailableUpdate(tag: release.tagName, summary: String(notes.prefix(240)), page: page, dmg: assetURL(name), checksum: assetURL(name + ".sha256")))
  }

  private static func releaseURL(_ string: String, path: String) -> URL? {
    guard let parts = URLComponents(string: string),
          parts.scheme == "https", parts.host == "github.com", parts.port == nil,
          parts.user == nil, parts.password == nil, parts.query == nil, parts.fragment == nil,
          parts.path == "/yflu0/furin/releases/" + path else { return nil }
    return parts.url
  }
}
