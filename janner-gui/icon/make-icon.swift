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

// The J on the right, the blocks in its open side: stacked over the
// hook's tip, as wide as the hook reaches, so the three square off.
// (y runs up.) Everything follows from these and is centred in the tile.
let stroke = 90.0
// Between the blocks, and between them and the J.
let gap = 30.0
let room = 70.0
let hookRadius = 110.0
// As wide as the hook reaches: the blocks' left edge is its tip's.
let block = 2 * hookRadius - room
let height = hookRadius + stroke + room + gap + 2 * block
let width = 2 * hookRadius + stroke
let left = (size - width) / 2
let bottom = (size - height) / 2
let stemX = left + width - stroke / 2
let hookY = bottom + hookRadius + stroke / 2
let top = bottom + height

let j = CGMutablePath()
j.move(to: CGPoint(x: stemX, y: top - stroke / 2))
j.addLine(to: CGPoint(x: stemX, y: hookY))
j.addArc(center: CGPoint(x: stemX - hookRadius, y: hookY), radius: hookRadius,
         startAngle: 0, endAngle: .pi, clockwise: true)
cg.addPath(j)
cg.setStrokeColor(ink.cgColor)
cg.setLineWidth(stroke)
cg.setLineCap(.round)
cg.strokePath()

// The blocks: right-aligned their room off the stem, the green above.
let blockX = stemX - stroke / 2 - room - block
let lowY = hookY + stroke / 2 + room
for (y, color) in [(lowY + block + gap, green), (lowY, ink)] {
    let rect = CGRect(x: blockX, y: y, width: block, height: block)
    cg.addPath(CGPath(roundedRect: rect, cornerWidth: 24, cornerHeight: 24, transform: nil))
    cg.setFillColor(color.cgColor)
    cg.fillPath()
}

NSGraphicsContext.restoreGraphicsState()
let out = CommandLine.arguments[1]
try! rep.representation(using: .png, properties: [:])!.write(to: URL(fileURLWithPath: out))
