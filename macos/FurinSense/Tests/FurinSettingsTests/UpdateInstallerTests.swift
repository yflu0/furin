import Foundation
import Testing
@testable import FurinSettings

private var fm: FileManager { .default }

private func temporaryDirectory() throws -> URL {
  let dir = URL(fileURLWithPath: "/tmp").resolvingSymlinksInPath().appendingPathComponent(UUID().uuidString)
  try fm.createDirectory(at: dir, withIntermediateDirectories: false)
  return dir
}

@discardableResult private func run(_ executable: String, _ arguments: [String]) throws -> Int32 {
  let process = Process()
  process.executableURL = URL(fileURLWithPath: executable)
  process.arguments = arguments
  process.standardOutput = FileHandle.nullDevice
  try process.run()
  process.waitUntilExit()
  return process.terminationStatus
}

@Test func checksExactReleaseDigestAndFilename() throws {
  let dir = try temporaryDirectory()
  defer { try? fm.removeItem(at: dir) }
  let image = dir.appendingPathComponent("Furin-1.0.0-arm64.dmg")
  let checksum = image.appendingPathExtension("sha256")
  let digest = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
  try Data("abc".utf8).write(to: image)
  #expect(throws: (any Error).self) { try UpdateInstaller.verify(image: image, checksum: checksum) }
  func write(_ text: String) throws { try Data(text.utf8).write(to: checksum) }
  try write(digest + "  " + image.lastPathComponent + "\n")
  try UpdateInstaller.verify(image: image, checksum: checksum)
  try Data("abd".utf8).write(to: image)
  #expect(throws: InstallFailure.checksum) { try UpdateInstaller.verify(image: image, checksum: checksum) }
  try Data("abc".utf8).write(to: image)
  for invalid in [digest, digest + "  other.dmg", digest + "  " + image.lastPathComponent + "\nextra"] {
    try write(invalid)
    #expect(throws: InstallFailure.checksum) { try UpdateInstaller.verify(image: image, checksum: checksum) }
  }
}

@Test func requiresWritableInstallationParent() throws {
  let parent = try temporaryDirectory()
  defer {
    _ = chmod(parent.path, 0o700)
    try? fm.removeItem(at: parent)
  }
  let app = parent.appendingPathComponent("Furin.app")
  try fm.createDirectory(at: app, withIntermediateDirectories: false)
  #expect(UpdateInstaller.locationFailure(app) == nil)
  let alias = parent.appendingPathComponent("Alias.app")
  try fm.createSymbolicLink(at: alias, withDestinationURL: app)
  #expect(UpdateInstaller.locationFailure(alias) == .location)
  try #require(chmod(parent.path, 0o555) == 0)
  #expect(UpdateInstaller.locationFailure(app) == .location)
}

private func fixtureApp(at app: URL, version: String) throws {
  let macOS = app.appendingPathComponent("Contents/MacOS")
  try fm.createDirectory(at: macOS, withIntermediateDirectories: true)
  try fm.copyItem(at: URL(fileURLWithPath: "/usr/bin/true"), to: macOS.appendingPathComponent("Fixture"))
  let info: [String: Any] = ["CFBundleIdentifier": "sh.furin.app", "CFBundleExecutable": "Fixture",
                              "CFBundlePackageType": "APPL", "CFBundleShortVersionString": version,
                              "LSBackgroundOnly": true]
  let plist = try PropertyListSerialization.data(fromPropertyList: info, format: .xml, options: 0)
  try plist.write(to: app.appendingPathComponent("Contents/Info.plist"))
  try #require(run("/usr/bin/codesign", ["--force", "--sign", "-", app.path]) == 0)
}

@Test(arguments: [true, false]) func helperReplacesOrRestoresOriginal(withCandidate: Bool) throws {
  let dir = try temporaryDirectory()
  defer { try? fm.removeItem(at: dir) }
  let stage = dir.appendingPathComponent(".furin-update-test")
  let target = dir.appendingPathComponent("Installed App.app")
  let candidate = stage.appendingPathComponent("Furin.app")
  try fm.createDirectory(at: stage, withIntermediateDirectories: false)
  try fixtureApp(at: target, version: "1.0.0")
  if withCandidate { try fixtureApp(at: candidate, version: "1.1.0") }
  // Record the relaunch request without requiring a GUI login on the build host.
  let launcher = dir.appendingPathComponent("record-open")
  try """
    #!/bin/sh
    printf '%s\\n' "$@" > "$0.args"
    """.write(to: launcher, atomically: true, encoding: .utf8)
  try fm.setAttributes([.posixPermissions: 0o700], ofItemAtPath: launcher.path)
  let original = withCandidate ? candidate : target
  let expectedInode = try #require(fm.attributesOfItem(atPath: original.path)[.systemFileNumber] as? NSNumber)
  let script = try #require(UpdateInstaller.helperURL)
  // The missing candidate forces a rename failure after the old bundle was backed up.
  let status = try run("/bin/sh", [script.path, "2147483647", target.path, candidate.path, launcher.path])
  #expect(status == 0)
  let inode = try fm.attributesOfItem(atPath: target.path)[.systemFileNumber] as? NSNumber
  #expect(inode == expectedInode)
  let args = try String(contentsOf: launcher.appendingPathExtension("args"), encoding: .utf8)
  let expectedArgs = withCandidate ? ["-n", target.path] : ["-n", "--env", "FURIN_UPDATE_FAILED=1", target.path]
  #expect(args.split(separator: "\n").map(String.init) == expectedArgs)
  let plist = try Data(contentsOf: target.appendingPathComponent("Contents/Info.plist"))
  let info = try PropertyListSerialization.propertyList(from: plist, format: nil) as? [String: Any]
  #expect(info?["CFBundleShortVersionString"] as? String == (withCandidate ? "1.1.0" : "1.0.0"))
  #expect(!fm.fileExists(atPath: stage.path))
}

@Test func mountsValidatesStagesAndDetachesDiskImage() throws {
  let dir = try temporaryDirectory()
  defer { try? fm.removeItem(at: dir) }
  let source = dir.appendingPathComponent("source")
  let target = dir.appendingPathComponent("Furin.app")
  let image = dir.appendingPathComponent("test.dmg")
  try fixtureApp(at: source.appendingPathComponent("Furin.app"), version: "1.2.0")
  try fm.createDirectory(at: target, withIntermediateDirectories: false)
  try #require(run("/usr/bin/hdiutil", ["create", "-fs", "HFS+", "-srcfolder", source.path, image.path]) == 0)
  #expect(throws: InstallFailure.bundle) { try UpdateInstaller.stage(image, version: "1.3.0", target: target) }
  let staged = try UpdateInstaller.stage(image, version: "1.2.0", target: target)
  #expect(staged.deletingLastPathComponent().deletingLastPathComponent().path == dir.path)
  #expect(try run("/usr/bin/codesign", ["--verify", "--deep", "--strict", staged.path]) == 0)
}

@Test func rejectsIncorrectBundleIdentityAndInvalidSignature() throws {
  let dir = try temporaryDirectory()
  defer { try? fm.removeItem(at: dir) }
  let app = dir.appendingPathComponent("Furin.app")
  try fixtureApp(at: app, version: "1.2.0")
  let info = app.appendingPathComponent("Contents/Info.plist")
  let resource = app.appendingPathComponent("Contents/Resources/extra")
  try fm.createDirectory(at: resource.deletingLastPathComponent(), withIntermediateDirectories: true)
  try Data("unsealed".utf8).write(to: resource)
  #expect(throws: InstallFailure.signature) { try UpdateInstaller.validate(app, version: "1.2.0") }
  try #require(run("/usr/libexec/PlistBuddy", ["-c", "Set CFBundleIdentifier org.example.fixture", info.path]) == 0)
  #expect(throws: InstallFailure.bundle) { try UpdateInstaller.validate(app, version: "1.2.0") }
}

@Test func recognizesOwnedCLILinksIncludingMovedInstallations() throws {
  let dir = try temporaryDirectory()
  defer { try? fm.removeItem(at: dir) }
  let cli = dir.appendingPathComponent("Furin.app/Contents/Resources/bin/furin")
  try fm.createDirectory(at: cli.deletingLastPathComponent(), withIntermediateDirectories: true)
  try Data().write(to: cli)
  let link = dir.appendingPathComponent("furin")
  #expect(CLILink.inspect(link, bundled: cli) == .absentOrUnmanaged)
  try fm.createSymbolicLink(at: link, withDestinationURL: cli)
  #expect(CLILink.inspect(link, bundled: cli) == .current)
  try fm.removeItem(at: link)
  try fm.createSymbolicLink(at: link, withDestinationURL: dir.appendingPathComponent("Old/Furin.app/Contents/Resources/bin/furin"))
  #expect(CLILink.inspect(link, bundled: cli) == .stale)
  try fm.removeItem(at: link)
  try fm.createSymbolicLink(at: link, withDestinationURL: dir.appendingPathComponent("custom-cli"))
  #expect(CLILink.inspect(link, bundled: cli) == .absentOrUnmanaged)
}

@Test func onlySynchronizesManagedComponentsOncePerSession() throws {
  #expect(ServiceAlignment.older("0.1.0", than: "0.1.1"))
  for daemon in ["0.1.1", "0.2.0", "unknown", nil] {
    #expect(!ServiceAlignment.older(daemon, than: "0.1.1"))
  }
  var guardState = ServiceAlignment()
  let alreadyCurrent = guardState.begin(older: false, managed: true, link: .current)
  #expect(!alreadyCurrent)
  let unmanaged = guardState.begin(older: true, managed: false, link: .absentOrUnmanaged)
  #expect(!unmanaged)
  let first = guardState.begin(older: true, managed: true, link: .current)
  #expect(first)
  let repeated = guardState.begin(older: true, managed: true, link: .stale)
  #expect(!repeated)
  var cliOnly = ServiceAlignment()
  let staleCLI = cliOnly.begin(older: false, managed: false, link: .stale)
  #expect(staleCLI)
}
