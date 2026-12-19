// Draws Janner's app icon, 1024 px square, to the path given: a J on
// Arcanjo's cream, two blocks by its side as booked time on a timeline,
// one in its green and one in its text colour. Run by make-icon.sh.

import AppKit

let size = 1024.0
let cream = NSColor(srgbRed: 0xfc / 255, green: 0xf5 / 255, blue: 0xe4 / 255, alpha: 1)
let green = NSColor(srgbRed: 0x26 / 255, green: 0xa2 / 255, blue: 0x69 / 255, alpha: 1)
// The theme's text, black at 80% over the cream.
let ink = NSColor(srgbRed: 0x33 / 255, green: 0x31 / 255, blue: 0x2d / 255, alpha: 1)

let rep = NSBitmapImageRep(
    bitmapDataPlanes: nil, pixelsWide: Int(size), pixelsHigh: Int(size),
    bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true, isPlanar: false,
    colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)!
NSGraphicsContext.saveGraphicsState()
NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: rep)
let cg = NSGraphicsContext.current!.cgContext

// macOS's icon grid: an 824 px rounded square in the 1024 canvas, with
// a soft shadow under it.
let tile = CGRect(x: 100, y: 100, width: 824, height: 824)
let tilePath = CGPath(roundedRect: tile, cornerWidth: 185, cornerHeight: 185, transform: nil)
cg.saveGState()
cg.setShadow(offset: CGSize(width: 0, height: -10), blur: 28, color: NSColor(white: 0, alpha: 0.3).cgColor)
cg.addPath(tilePath)
cg.setFillColor(cream.cgColor)
cg.fillPath()
cg.restoreGState()
cg.addPath(tilePath)
cg.setStrokeColor(NSColor(white: 0, alpha: 0.08).cgColor)
cg.setLineWidth(2)
cg.strokePath()

// The J: a stem, and its hook curling left at the foot. (y runs up.)
let stroke = 110.0
let stemX = 467.0
let hookRadius = 95.0
let hookY = 440.0
let j = CGMutablePath()
j.move(to: CGPoint(x: stemX, y: 760))
j.addLine(to: CGPoint(x: stemX, y: hookY))
j.addArc(center: CGPoint(x: stemX - hookRadius, y: hookY), radius: hookRadius,
         startAngle: 0, endAngle: .pi, clockwise: true)
cg.addPath(j)
cg.setStrokeColor(ink.cgColor)
cg.setLineWidth(stroke)
cg.setLineCap(.round)
cg.strokePath()

// The blocks: squares stacked by the J, the green above.
let block = 200.0
let blockX = 602.0
for (y, color) in [(545.0, green), (305.0, ink)] {
    let rect = CGRect(x: blockX, y: y, width: block, height: block)
    cg.addPath(CGPath(roundedRect: rect, cornerWidth: 26, cornerHeight: 26, transform: nil))
    cg.setFillColor(color.cgColor)
    cg.fillPath()
}

NSGraphicsContext.restoreGraphicsState()
let out = CommandLine.arguments[1]
try! rep.representation(using: .png, properties: [:])!.write(to: URL(fileURLWithPath: out))
