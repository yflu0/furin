// swift-tools-version: 6.0
import PackageDescription
import Foundation

// SwiftBuild in the 6.4 Command Line Tools can omit the bundled Testing plugin.
var testSettings: [SwiftSetting] = []
#if compiler(>=6.4) && compiler(<6.5)
let probe = Process()
let output = Pipe()
probe.executableURL = URL(fileURLWithPath: "/usr/bin/xcrun")
probe.arguments = ["--find", "swiftc"]
probe.standardOutput = output
if (try? probe.run()) != nil {
    probe.waitUntilExit()
    let path = String(decoding: output.fileHandleForReading.readDataToEndOfFile(), as: UTF8.self)
        .trimmingCharacters(in: .whitespacesAndNewlines)
    if path.hasPrefix("/Library/Developer/CommandLineTools/") {
        let plugin = URL(fileURLWithPath: path).deletingLastPathComponent().deletingLastPathComponent()
            .appendingPathComponent("lib/swift/host/plugins/testing/libTestingMacros.dylib")
        if FileManager.default.fileExists(atPath: plugin.path) {
            testSettings = [.unsafeFlags(["-load-plugin-library", plugin.path])]
        }
    }
}
#endif

let package = Package(
    name: "FurinSense",
    defaultLocalization: "en",
    platforms: [.macOS(.v14)],
    products: [
        .executable(name: "FurinSense", targets: ["FurinSense"]),
        .library(name: "FurinSettings", type: .dynamic, targets: ["FurinSettings"])
    ],
    targets: [
        .target(name: "FurinSettings", resources: [.process("Resources"), .copy("AgentIcons")]),
        .testTarget(name: "FurinSettingsTests", dependencies: ["FurinSettings"], swiftSettings: testSettings),
        .executableTarget(name: "FurinSense"),
        .testTarget(name: "FurinSenseTests", dependencies: ["FurinSense"], swiftSettings: testSettings)
    ]
)
