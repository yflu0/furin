import AppKit
import ImageIO
import Vision
import os

func topLeftBox(_ box: CGRect) -> [CGFloat] {
  [box.minX, 1 - box.maxY, box.width, box.height]
}

let statusWords = ["构建中", "打包成功", "Build Failed", "Success"]

private let knownLabels = statusWords + ["Building", "Build Succeeded"]

func statusImage(scale: Int = 2) throws -> CGImage {
  let width = 800
  let height = 460
  guard
    let context = CGContext(
      data: nil, width: width * scale, height: height * scale, bitsPerComponent: 8,
      bytesPerRow: 0, space: CGColorSpaceCreateDeviceRGB(),
      bitmapInfo: CGImageAlphaInfo.noneSkipLast.rawValue)
  else { throw SpikeError("bitmap_creation_failed") }
  context.scaleBy(x: CGFloat(scale), y: CGFloat(scale))
  context.setFillColor(.white)
  context.fill(CGRect(x: 0, y: 0, width: width, height: height))
  NSGraphicsContext.saveGraphicsState()
  defer { NSGraphicsContext.restoreGraphicsState() }
  NSGraphicsContext.current = NSGraphicsContext(cgContext: context, flipped: false)
  let attributes: [NSAttributedString.Key: Any] = [
    .font: NSFont.systemFont(ofSize: 52),
    .foregroundColor: NSColor.black,
  ]
  for (index, text) in statusWords.enumerated() {
    (text as NSString).draw(at: CGPoint(x: 40, y: 360 - 105 * index), withAttributes: attributes)
  }
  guard let image = context.makeImage() else { throw SpikeError("image_creation_failed") }
  return image
}

func recognize(
  _ image: CGImage, languages: [String] = ["zh-Hans", "en-US"],
  correction: Bool = false, vocabulary: Bool = false
) throws -> [String: Any] {
  let request = VNRecognizeTextRequest()
  request.recognitionLevel = .accurate
  request.recognitionLanguages = languages
  request.customWords = vocabulary ? knownLabels : []
  request.usesLanguageCorrection = correction
  let start = DispatchTime.now().uptimeNanoseconds
  try VNImageRequestHandler(cgImage: image).perform([request])
  let elapsed = Double(DispatchTime.now().uptimeNanoseconds - start) / 1_000_000
  let rows: [[String: Any]] = (request.results ?? []).compactMap { observation in
    guard let candidate = observation.topCandidates(1).first else { return nil }
    return ["text": candidate.string, "box": topLeftBox(observation.boundingBox)]
  }
  return ["vision_ms": elapsed, "lines": rows]
}

func ocrTest(matrix: Bool = false) throws -> [String: Any] {
  var samples = [[String: Any]]()
  for scale in matrix ? [1, 2] : [2] {
    let image = try statusImage(scale: scale)
    guard let png = NSBitmapImageRep(cgImage: image).representation(using: .png, properties: [:]),
      let source = CGImageSourceCreateWithData(png as CFData, nil),
      let decoded = CGImageSourceCreateImageAtIndex(source, 0, nil)
    else { throw SpikeError("png_decode_failed") }
    for languages in matrix
      ? [["zh-Hans", "en-US"], ["en-US", "zh-Hans"]] : [["zh-Hans", "en-US"]]
    {
      for correction in matrix ? [false, true] : [false] {
        for vocabulary in matrix ? [false, true] : [false] {
          var sample = try recognize(
            decoded, languages: languages, correction: correction, vocabulary: vocabulary)
          sample["scale"] = scale
          sample["languages"] = languages
          sample["correction"] = correction
          sample["custom_words"] = vocabulary
          sample["png_bytes"] = png.count
          samples.append(sample)
        }
      }
    }
  }
  return matrix ? ["samples": samples] : samples[0]
}

// A Latin-first pass can omit entire CJK lines. Retain the multilingual layout
// and use independent English evidence at the same position for known labels.
func recognizeStatus(_ image: CGImage) throws -> [String: Any] {
  let start = DispatchTime.now().uptimeNanoseconds
  let first = try recognize(image)
  var rows = first["lines"] as? [[String: Any]] ?? []
  func rect(_ line: [String: Any]) -> CGRect? {
    guard let b = line["box"] as? [CGFloat], b.count == 4 else { return nil }
    return CGRect(x: b[0], y: b[1], width: b[2], height: b[3])
  }
  let unresolved = rows.indices.filter {
    guard let text = rows[$0]["text"] as? String else { return false }
    return text.range(of: "[A-Za-z]", options: .regularExpression) != nil
      && !knownLabels.contains(text)
  }
  if !unresolved.isEmpty {
    let english = try recognize(image, languages: ["en-US"], correction: true, vocabulary: true)
    for line in english["lines"] as? [[String: Any]] ?? [] {
      guard let candidate = line["text"] as? String, knownLabels.contains(candidate),
        let box = rect(line)
      else { continue }
      for index in unresolved {
        guard let old = rect(rows[index]) else { continue }
        let overlap = old.intersection(box)
        let area = overlap.isNull ? 0 : overlap.width * overlap.height
        if area > 0.65 * max(old.width * old.height, box.width * box.height) {
          rows[index]["text"] = candidate
        }
      }
    }
  }
  return [
    "vision_ms": Double(DispatchTime.now().uptimeNanoseconds - start) / 1_000_000, "lines": rows,
  ]
}

actor VisionWorker {
  static let shared = VisionWorker()
  nonisolated let ready = OSAllocatedUnfairLock(initialState: false)

  func warm() async {
    while !Task.isCancelled {
      do {
        let image = try statusImage()
        _ = try recognize(image)
        _ = try recognize(image, languages: ["en-US"], correction: true, vocabulary: true)
        ready.withLock { $0 = true }
        return
      } catch {
        try? await Task.sleep(for: .seconds(5))
      }
    }
  }

  func read(_ source: CGImage) throws -> Data {
    guard
      let context = CGContext(
        data: nil, width: source.width, height: source.height, bitsPerComponent: 8,
        bytesPerRow: 0, space: CGColorSpace(name: CGColorSpace.sRGB)!,
        bitmapInfo: CGImageAlphaInfo.noneSkipLast.rawValue)
    else { throw SpikeError("bitmap_creation_failed") }
    context.draw(source, in: CGRect(x: 0, y: 0, width: source.width, height: source.height))
    guard let image = context.makeImage() else { throw SpikeError("bitmap_creation_failed") }
    let data = try JSONSerialization.data(withJSONObject: recognizeStatus(image))
    return data
  }
}
