import Foundation
import PDFKit
import Vision
import ImageIO

func fail(_ message: String) -> Never {
    FileHandle.standardError.write(Data(message.utf8))
    exit(1)
}

let data = FileHandle.standardInput.readDataToEndOfFile()
guard let number = Int(CommandLine.arguments.last ?? ""), number > 0 else { fail("Invalid page number.") }

var handwritingBoxes: [[Double]] = []
func output(_ text: String, _ method: String, _ count: Int, confidence: Float? = nil) -> Never {
    var result: [String: Any] = ["text": String(text.prefix(120000)), "method": method, "page": number, "pages": count, "truncated": text.count > 120000]
    if !handwritingBoxes.isEmpty { result["handwritingBoxes"] = handwritingBoxes }
    if let confidence { result["confidence"] = confidence }
    guard let bytes = try? JSONSerialization.data(withJSONObject: result) else { fail("Could not encode the page.") }
    FileHandle.standardOutput.write(bytes)
    exit(0)
}

let image: CGImage
let count: Int
if data.starts(with: Data("%PDF-".utf8)) {
    guard let pdf = PDFDocument(data: data), !pdf.isLocked else { fail("Invalid or locked PDF.") }
    count = pdf.pageCount
    guard let page = pdf.page(at: number - 1) else { fail("Page outside this PDF.") }
    let text = page.string?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
    if !text.isEmpty && !CommandLine.arguments.contains("--ocr") { output(text, "pdf", count) }
    let bounds = page.bounds(for: .cropBox)
    guard bounds.width > 0, bounds.height > 0, bounds.width.isFinite, bounds.height.isFinite else { fail("Invalid PDF page size.") }
    let scale = 3200 / max(bounds.width, bounds.height)
    let raster = page.thumbnail(of: NSSize(width: bounds.width * scale, height: bounds.height * scale), for: .cropBox)
    guard let cg = raster.cgImage(forProposedRect: nil, context: nil, hints: nil) else { fail("Cannot render the PDF page.") }
    image = cg
} else {
    guard let source = CGImageSourceCreateWithData(data as CFData, nil) else { fail("Invalid image or PDF.") }
    count = CGImageSourceGetCount(source)
    let options: [CFString: Any] = [kCGImageSourceCreateThumbnailFromImageAlways: true,
        kCGImageSourceThumbnailMaxPixelSize: 3600, kCGImageSourceCreateThumbnailWithTransform: true]
    guard number <= count, let cg = CGImageSourceCreateThumbnailAtIndex(source, number - 1, options as CFDictionary) else { fail("Cannot read this image page.") }
    image = cg
}
#if KOALA_VISION_TABLES
// Keep the original cell order and blank cells. Never infer a missing name or role.
if #available(macOS 26.0, *), CommandLine.arguments.contains("--census") {
    var reader = RecognizeDocumentsRequest()
    reader.textRecognitionOptions.useLanguageCorrection = false
    reader.textRecognitionOptions.minimumTextHeightFraction = 0.002
    if let observations = try? await reader.perform(on: image) {
        var tables: [String] = []
        for observation in observations {
            for table in observation.document.tables where table.rows.count >= 2 {
                let rows = table.rows.map { row in
                    row.map { cell in
                        cell.content.text.transcript.components(separatedBy: .whitespacesAndNewlines)
                            .filter { !$0.isEmpty }.joined(separator: " ")
                    }.joined(separator: "\t")
                }
                tables.append(rows.joined(separator: "\n"))
            }
        }
        if !tables.isEmpty {
            let transcript = observations.map { $0.document.text.transcript }.joined(separator: "\n")
            output(tables.joined(separator: "\n\n") + "\n\n" + transcript, "vision-table", count)
        }
    }
}
#endif
let request = VNRecognizeTextRequest()
request.recognitionLevel = .accurate
request.usesLanguageCorrection = false
do {
    try VNImageRequestHandler(cgImage: image).perform([request])
    let lines = (request.results ?? []).compactMap { $0.topCandidates(1).first }
    guard !lines.isEmpty else { fail("No legible text detected.") }
    var text = lines.map { $0.string }.joined(separator: "\n")
    var method = "ocr"
    if CommandLine.arguments.contains("--census"), let header = request.results?.first(where: {
        $0.topCandidates(1).first?.string.uppercased() == "RELATIONSHIP" && $0.boundingBox.midY > 0.65
    }) {
        // Anchor the crop to the printed header, since the film margins vary.
        let center = header.boundingBox.midX
        let width = CGFloat(image.width), height = CGFloat(image.height)
        func column(_ low: CGFloat, _ high: CGFloat) throws -> [(CGFloat, String)] {
            let rect = CGRect(x: low * width, y: (1 - header.boundingBox.minY) * height,
                              width: (high - low) * width, height: height * 0.65)
            guard let crop = image.cropping(to: rect) else { return [] }
            let reader = VNRecognizeTextRequest()
            reader.recognitionLevel = .accurate
            reader.usesLanguageCorrection = false
            reader.minimumTextHeight = 0.003
            reader.recognitionLanguages = ["en-US"]
            try VNImageRequestHandler(cgImage: crop).perform([reader])
            return (reader.results ?? []).compactMap { item in
                if low < center - 0.1, item.boundingBox.midY < 0.86, handwritingBoxes.count < 42 {
                    let y = rect.minY + (1 - item.boundingBox.maxY) * rect.height
                    handwritingBoxes.append([Double(low), Double(y / height), Double(high), Double((y + item.boundingBox.height * rect.height) / height)])
                }
                guard let best = item.topCandidates(1).first, best.confidence >= 0.3 else { return nil }
                return (item.boundingBox.midY, best.string)
            }
        }
        let names = try column(center - 0.15, center - 0.033)
        let roles = try column(center - 0.033, center + 0.035)
        var rows: [String] = []
        var lastY: CGFloat?
        for (y, role) in roles.sorted(by: { $0.0 > $1.0 }) {
            if let previous = lastY, previous - y > 0.03 { rows.append("") }
            lastY = y
            let hits = names.filter { abs($0.0 - y) < 0.008 }
            let name = hits.count == 1 ? hits[0].1 : ""
            rows.append(name + "\t" + role)
        }
        if !rows.isEmpty {
            method = "vision-columns"
            text = rows.joined(separator: "\n") + "\n\n" + text
        }
    }
    output(text, method, count,
           confidence: lines.reduce(Float(0)) { $0 + $1.confidence } / Float(lines.count))
} catch { fail("Vision could not read this page: " + error.localizedDescription) }
