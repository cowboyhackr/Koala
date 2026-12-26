import AppKit

// Use the same two-tone artwork as the GPUI sidebar. Draw the tile and
// foreground separately so the outer corners stay transparent in the Dock.
guard CommandLine.arguments.count == 3,
      let mark = NSImage(contentsOfFile: CommandLine.arguments[1]),
      let art = mark.cgImage(forProposedRect: nil, context: nil, hints: nil) else {
    fatalError("Cannot load the GPUI koala")
}

let rgb = CGColorSpace(name: CGColorSpace.sRGB)!
func canvas(_ side: Int) -> CGContext {
    CGContext(data: nil, width: side, height: side, bitsPerComponent: 8,
              bytesPerRow: side * 4, space: rgb,
              bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
}
func color(_ hex: Int, _ alpha: CGFloat = 1) -> CGColor {
    CGColor(colorSpace: rgb, components: [
        CGFloat(hex >> 16) / 255, CGFloat((hex >> 8) & 255) / 255,
        CGFloat(hex & 255) / 255, alpha
    ])!
}

// Match the visible bounds and detail channel in widgets::koala_mark.
// A single flat tint would lose the eye, nose and vertebrae.
let side = 884
guard let logo = art.cropping(to: CGRect(x: 124, y: 188, width: side, height: side)) else {
    fatalError("Unexpected koala dimensions")
}
let layer = canvas(side)
layer.draw(logo, in: CGRect(x: 0, y: 0, width: side, height: side))
let pixels = layer.data!.assumingMemoryBound(to: UInt8.self)
for row in 0..<side {
    for column in 0..<side {
        let index = 4 * (row * side + column)
        let alpha = Double(pixels[index + 3]) / 255
        guard alpha > 0 else { continue }
        let detail = min(1, max(0, (Double(pixels[index + 1]) / alpha - 29) / 24))
        let t = (0.76 * Double(row) + 0.24 * Double(column)) / Double(side)
        let gold = [255 - 7*t, 232 - 72*t, 157 - 99*t]
        let ink = [24.0, 28.0, 58.0]
        for channel in 0..<3 {
            pixels[index + channel] = UInt8(((gold[channel] * (1-detail) + ink[channel] * detail) * alpha).rounded())
        }
    }
}

let ctx = canvas(1024)
let tile = CGRect(x: 100, y: 100, width: 824, height: 824)
let outline = CGPath(roundedRect: tile, cornerWidth: 187, cornerHeight: 187, transform: nil)
ctx.saveGState()
ctx.addPath(outline)
ctx.clip()
let gradient = CGGradient(colorsSpace: rgb,
    colors: [color(0x424978), color(0x202542), color(0x0E1127)] as CFArray,
    locations: [0, 0.53, 1])!
ctx.drawLinearGradient(gradient, start: CGPoint(x: 290, y: 924),
                       end: CGPoint(x: 670, y: 100), options: [.drawsBeforeStartLocation, .drawsAfterEndLocation])
ctx.addPath(outline)
ctx.setStrokeColor(color(0xD9E2FF, 0.18))
ctx.setLineWidth(7)
ctx.strokePath()
ctx.restoreGState()

ctx.interpolationQuality = .high
ctx.setShadow(offset: CGSize(width: 0, height: -11), blur: 19, color: color(0x08081A, 0.52))
ctx.draw(layer.makeImage()!, in: CGRect(x: 185, y: 192, width: 654, height: 654))
let bitmap = NSBitmapImageRep(cgImage: ctx.makeImage()!)
guard let png = bitmap.representation(using: .png, properties: [:]) else {
    fatalError("Cannot render GPUI app icon")
}
try png.write(to: URL(fileURLWithPath: CommandLine.arguments[2]))
