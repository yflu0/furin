import CoreGraphics
import Testing
@testable import FurinSense

@Test func boxOriginUsesUpperEdge() {
    #expect(topLeftBox(CGRect(x: 0.125, y: 0.25, width: 0.5, height: 0.125))
            == [0.125, 0.625, 0.5, 0.125])
}
