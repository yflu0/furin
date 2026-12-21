import CryptoKit
import Foundation

enum InstallPhase: Equatable {
  case idle, downloading(Int64, Int64), verifying, preparing, failed(String)
}

enum InstallFailure: String, Error {
  case assets = "The release is missing its disk image or checksum."
  case readOnly = "Furin is on a read-only volume. Move it to Applications to install updates."
  case location = "Move Furin to a writable Applications folder to install updates."
  case download = "The release asset could not be downloaded."
  case checksum = "The disk image does not match its release checksum."
  case image = "The disk image could not be mounted."
  case bundle = "The update contains an unexpected app or version."
  case signature = "The app failed code signature verification."
  case copy = "The new app could not be staged for installation."
  case detach = "The update volume could not be ejected."
  case helper = "The replacement helper could not be started."
}

// Move the temporary download before returning from the URLSession delegate callback.
private final class AssetDownload: NSObject, URLSessionDownloadDelegate {
  let destination: URL
  let result: AsyncThrowingStream<URL, any Error>.Continuation
  let progress: @Sendable (Int64, Int64) -> Void

  init(destination: URL, result: AsyncThrowingStream<URL, any Error>.Continuation,
       progress: @escaping @Sendable (Int64, Int64) -> Void) {
    self.destination = destination
    self.result = result
    self.progress = progress
  }

  func urlSession(_ session: URLSession, downloadTask: URLSessionDownloadTask, didFinishDownloadingTo location: URL) {
    do {
      guard let response = downloadTask.response as? HTTPURLResponse,
            response.statusCode == 200, response.url?.scheme == "https" else { throw InstallFailure.download }
      try FileManager.default.moveItem(at: location, to: destination)
      result.yield(destination)
    } catch {
      result.finish(throwing: error)
    }
  }

  func urlSession(_ session: URLSession, task: URLSessionTask, didCompleteWithError error: (any Error)?) {
    result.finish(throwing: error)
  }

  func urlSession(_ session: URLSession, downloadTask: URLSessionDownloadTask, didWriteData bytesWritten: Int64,
                  totalBytesWritten: Int64, totalBytesExpectedToWrite: Int64) {
    progress(totalBytesWritten, totalBytesExpectedToWrite)
  }
}

enum UpdateInstaller {
  static func locationFailure(_ app: URL) -> InstallFailure? {
    let parent = app.deletingLastPathComponent()
    guard app.pathExtension == "app",
          let values = try? app.resourceValues(forKeys: [.isDirectoryKey, .isSymbolicLinkKey, .volumeIsReadOnlyKey]),
          values.isDirectory == true, values.isSymbolicLink != true else { return .location }
    if values.volumeIsReadOnly == true || app.pathComponents.contains("AppTranslocation") { return .readOnly }
    guard access(parent.path, W_OK | X_OK) == 0, FileManager.default.isDeletableFile(atPath: app.path) else { return .location }
    return nil
  }

  private static func directory(in parent: URL) throws -> URL {
    let dir = parent.appendingPathComponent(".furin-update-" + UUID().uuidString, isDirectory: true)
    try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: false,
                                            attributes: [.posixPermissions: 0o700])
    return dir
  }

  static func verify(image: URL, checksum: URL) throws {
    let size = try checksum.resourceValues(forKeys: [.fileSizeKey]).fileSize ?? 0
    guard size > 0, size < 1024,
          let line = try? String(contentsOf: checksum, encoding: .utf8),
          let match = line.wholeMatch(of: /([0-9a-fA-F]{64}) [ *]([^\r\n]+)\r?\n?/),
          match.2 == image.lastPathComponent else { throw InstallFailure.checksum }
    var hash = SHA256()
    let handle = try FileHandle(forReadingFrom: image)
    defer { try? handle.close() }
    while let chunk = try handle.read(upToCount: 1 << 20), !chunk.isEmpty {
      try Task.checkCancellation()
      hash.update(data: chunk)
    }
    let digest = hash.finalize().map { String(format: "%02x", $0) }.joined()
    guard digest == match.1.lowercased() else { throw InstallFailure.checksum }
  }

  private static func fetch(_ source: URL, to directory: URL,
                            progress: @escaping @Sendable (Int64, Int64) -> Void = { _, _ in }) async throws -> URL {
    let (stream, result) = AsyncThrowingStream<URL, any Error>.makeStream()
    let delegate = AssetDownload(destination: directory.appendingPathComponent(source.lastPathComponent),
                                 result: result, progress: progress)
    let config = URLSessionConfiguration.ephemeral
    config.httpCookieStorage = nil
    config.urlCredentialStorage = nil
    let session = URLSession(configuration: config, delegate: delegate, delegateQueue: nil)
    defer { session.invalidateAndCancel() }
    var request = URLRequest(url: source)
    request.setValue("*", forHTTPHeaderField: "Accept-Language")
    let task = session.downloadTask(with: request)
    return try await withTaskCancellationHandler {
      task.resume()
      for try await file in stream {
        try Task.checkCancellation()
        return file
      }
      try Task.checkCancellation()
      throw InstallFailure.download
    } onCancel: { task.cancel() }
  }

  private static func run(_ tool: String, _ args: [String], failure: InstallFailure) throws {
    let process = Process()
    process.executableURL = URL(fileURLWithPath: tool)
    process.arguments = args
    process.standardInput = FileHandle.nullDevice
    process.standardOutput = FileHandle.nullDevice
    process.standardError = FileHandle.nullDevice
    try process.run()
    process.waitUntilExit()
    guard process.terminationStatus == 0 else { throw failure }
  }

  static func validate(_ app: URL, version: String) throws {
    let info = app.appendingPathComponent("Contents/Info.plist")
    guard app.standardizedFileURL.path == app.resolvingSymlinksInPath().standardizedFileURL.path,
          info.resolvingSymlinksInPath().path == info.path,
          let data = try? Data(contentsOf: info),
          let fields = (try? PropertyListSerialization.propertyList(from: data, format: nil)) as? [String: Any],
          fields["CFBundleIdentifier"] as? String == "sh.furin.app",
          fields["CFBundleShortVersionString"] as? String == version else { throw InstallFailure.bundle }
    try run("/usr/bin/codesign", ["--verify", "--deep", "--strict", app.path], failure: .signature)
  }

  // An explicit mount point lets us detach even when validation or copying fails.
  static func stage(_ image: URL, version: String, target: URL) throws -> URL {
    if let reason = locationFailure(target) { throw reason }
    let fm = FileManager.default
    let mount = try directory(in: fm.temporaryDirectory.resolvingSymlinksInPath())
    do {
      try run("/usr/bin/hdiutil", ["attach", "-readonly", "-nobrowse", "-plist", "-mountpoint", mount.path, image.path], failure: .image)
    } catch {
      _ = rmdir(mount.path)
      throw error
    }
    var mounted = true
    var staging: URL?
    var ready = false
    defer {
      if mounted { try? run("/usr/bin/hdiutil", ["detach", mount.path], failure: .detach) }
      _ = rmdir(mount.path)
      if !ready, let staging { try? fm.removeItem(at: staging) }
    }
    let source = mount.appendingPathComponent("Furin.app")
    try validate(source, version: version)
    let dir = try directory(in: target.deletingLastPathComponent())
    staging = dir
    let copy = dir.appendingPathComponent("Furin.app")
    try run("/usr/bin/ditto", [source.path, copy.path], failure: .copy)
    try validate(copy.resolvingSymlinksInPath(), version: version)
    try run("/usr/bin/hdiutil", ["detach", mount.path], failure: .detach)
    mounted = false
    ready = true
    return copy
  }

  static var helperURL: URL? {
    let resources: Bundle = Bundle.main.bundleIdentifier == "sh.furin.app" ? .main : .module
    return resources.url(forResource: "replace-app", withExtension: "sh")
  }

  static func install(_ release: AvailableUpdate, at target: URL,
                      phase: @escaping @MainActor @Sendable (InstallPhase) -> Void) async throws {
    guard let dmg = release.dmg, let checksum = release.checksum else { throw InstallFailure.assets }
    if let reason = locationFailure(target) { throw reason }
    let fm = FileManager.default
    let work = try directory(in: fm.temporaryDirectory)
    defer { try? fm.removeItem(at: work) }
    let manifest = try await fetch(checksum, to: work)
    let image = try await fetch(dmg, to: work) { written, total in
      Task { @MainActor in phase(.downloading(written, total)) }
    }
    try Task.checkCancellation()
    await phase(.verifying)
    try verify(image: image, checksum: manifest)
    await phase(.preparing)
    let copy = try stage(image, version: release.version, target: target)
    let dir = copy.deletingLastPathComponent()
    do {
      try Task.checkCancellation()
      guard let helperURL else { throw InstallFailure.helper }
      let helper = dir.appendingPathComponent("replace-app.sh")
      try fm.copyItem(at: helperURL, to: helper)
      let process = Process()
      process.executableURL = URL(fileURLWithPath: "/bin/sh")
      process.arguments = [helper.path, String(ProcessInfo.processInfo.processIdentifier), target.path, copy.path, "/usr/bin/open"]
      process.standardInput = FileHandle.nullDevice
      process.standardOutput = FileHandle.nullDevice
      process.standardError = FileHandle.nullDevice
      try process.run()
    } catch {
      try? fm.removeItem(at: dir)
      throw error
    }
  }
}
