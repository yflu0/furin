import AppKit
import ImageIO
import Vision

func topLeftBox(_ box: CGRect) -> [CGFloat] {
    [box.minX, 1 - box.maxY, box.width, box.height]
}

func statusImage() throws -> CGImage {
    let width = 800, height = 360
    guard let context = CGContext(data: nil, width: width, height: height, bitsPerComponent: 8,
                                  bytesPerRow: 0, space: CGColorSpaceCreateDeviceRGB(),
                                  bitmapInfo: CGImageAlphaInfo.noneSkipLast.rawValue)
    else { throw SpikeError("bitmap_creation_failed") }
    context.setFillColor(.white)
    context.fill(CGRect(x: 0, y: 0, width: width, height: height))
    NSGraphicsContext.saveGraphicsState()
    defer { NSGraphicsContext.restoreGraphicsState() }
    NSGraphicsContext.current = NSGraphicsContext(cgContext: context, flipped: false)
    let attributes: [NSAttributedString.Key: Any] = [.font: NSFont.systemFont(ofSize: 52),
                                                      .foregroundColor: NSColor.black]
    for (index, text) in ["构建中", "打包成功", "Build Failed"].enumerated() {
        (text as NSString).draw(at: CGPoint(x: 40, y: 260 - 105 * index), withAttributes: attributes)
    }
    guard let image = context.makeImage() else { throw SpikeError("image_creation_failed") }
    return image
}

func ocrTest() throws -> [String: Any] {
    let image = try statusImage()
    // Round-trip the generated PNG in memory so each run has an isolated fixture.
    guard let png = NSBitmapImageRep(cgImage: image).representation(using: .png, properties: [:]),
          let source = CGImageSourceCreateWithData(png as CFData, nil),
          let decoded = CGImageSourceCreateImageAtIndex(source, 0, nil)
    else { throw SpikeError("png_decode_failed") }

    let request = VNRecognizeTextRequest()
    request.recognitionLevel = .accurate
    request.recognitionLanguages = ["zh-Hans", "en-US"]
    request.usesLanguageCorrection = false
    let start = DispatchTime.now().uptimeNanoseconds
    try VNImageRequestHandler(cgImage: decoded).perform([request])
    let elapsed = Double(DispatchTime.now().uptimeNanoseconds - start) / 1_000_000
    let rows: [[String: Any]] = (request.results ?? []).compactMap { observation in
        guard let candidate = observation.topCandidates(1).first else { return nil }
        return ["text": candidate.string, "box": topLeftBox(observation.boundingBox)]
    }
    return ["vision_ms": elapsed, "lines": rows, "png_bytes": png.count]
}
