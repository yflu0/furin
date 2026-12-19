import CoreGraphics
import Testing
@testable import FurinSense

@Test func boxOriginUsesUpperEdge() {
  #expect(topLeftBox(CGRect(x: 0.125, y: 0.25, width: 0.5, height: 0.125))
          == [0.125, 0.625, 0.5, 0.125])
}

@Test func captureValidatesWindowAndRegion() throws {
  let box = ["x": 0.25, "y": 0.5, "width": 0.75, "height": 0.5]
  try validateParams("capture", ["window_id": 3, "region": box, "include_image": false])
  #expect(try region(["region": box]) == CGRect(x: 0.25, y: 0.5, width: 0.75, height: 0.5))
  for id: Any in [true, 0, 1.5, -1] {
    #expect(throws: SpikeError.self) { try validateParams("capture", ["window_id": id]) }
  }
  #expect(throws: SpikeError.self) {
    try region(["region": box.merging(["width": 0.9]) { _, new in new }])
  }
  #expect(throws: SpikeError.self) {
    try validateParams("capture", ["window_id": 1, "include_image": 1])
  }
}

@Test func locateValidatesSourceAndText() {
  #expect(throws: SpikeError.self) { try validateParams("locate", ["window_id": 1, "text": ""]) }
  #expect(throws: SpikeError.self) {
    try validateParams("locate", ["window_id": 1, "text": "OK", "source": "other"])
  }
  #expect(throws: SpikeError.self) { try validateParams("status", ["extra": 1]) }
}

@Test func retinaStatusWords() throws {
  let result = try recognizeStatus(statusImage())
  let rows = try #require(result["lines"] as? [[String: Any]])
  #expect(rows.compactMap { $0["text"] as? String } == statusWords)
}

@Test func settingsLaunchRouting() {
  #expect(opensSettings([]))
  #expect(opensSettings(["-psn_0_123"]))
  for args in [["serve"], ["windows"], ["--help"], ["-psn_0_123", "serve"], ["unknown"]] {
    #expect(!opensSettings(args))
  }
}
