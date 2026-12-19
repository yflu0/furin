// Run against a window capture to check labels after WindowServer compositing.
// swift tests/check-window-text.swift <screenshot.png> <expected text> [...]
import Foundation
import Vision

let arguments = Array(CommandLine.arguments.dropFirst())
guard arguments.count >= 2 else {
    FileHandle.standardError.write(Data("Expected a screenshot path and at least one visible label.\n".utf8))
    exit(2)
}

let request = VNRecognizeTextRequest()
request.recognitionLevel = .accurate
request.recognitionLanguages = ["zh-Hans", "en-US"]
try VNImageRequestHandler(url: URL(fileURLWithPath: arguments[0])).perform([request])
let labels = (request.results ?? []).compactMap { $0.topCandidates(1).first?.string }
let text = labels.joined(separator: " ").replacingOccurrences(of: " ", with: "")
for label in arguments.dropFirst() where !text.contains(label.replacingOccurrences(of: " ", with: "")) {
    FileHandle.standardError.write(Data("Missing visible label: \(label)\n".utf8))
    exit(1)
}
