// Draws the menu bar's Janner, to the path given: the icon's J and its
// two blocks alone, black on clear, as macOS's template images are (it
// tints them to the menu bar). The green block is the lighter. 2x: 36 px
// high for the menu bar's 18 points. Run by make-icon.sh.

import AppKit

// The icon's geometry (make-icon.swift), scaled to fit.
let stroke = 90.0
let gap = 30.0
let room = 70.0
let hookRadius = 110.0
let block = 2 * hookRadius - room
let glyphHeight = hookRadius + stroke + room + gap + 2 * block
let glyphWidth = 2 * hookRadius + stroke

let pixelsHigh = 36.0
let pad = 2.0
let scale = (pixelsHigh - 2 * pad) / glyphHeight
let pixelsWide = (glyphWidth * scale + 2 * pad).rounded(.up)

let rep = NSBitmapImageRep(
    bitmapDataPlanes: nil, pixelsWide: Int(pixelsWide), pixelsHigh: Int(pixelsHigh),
    bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true, isPlanar: false,
    colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)!
NSGraphicsContext.saveGraphicsState()
NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: rep)
let cg = NSGraphicsContext.current!.cgContext
cg.translateBy(x: pad + (pixelsWide - 2 * pad - glyphWidth * scale) / 2, y: pad)
cg.scaleBy(x: scale, y: scale)

let stemX = glyphWidth - stroke / 2
let hookY = hookRadius + stroke / 2
let top = glyphHeight

let j = CGMutablePath()
j.move(to: CGPoint(x: stemX, y: top - stroke / 2))
j.addLine(to: CGPoint(x: stemX, y: hookY))
j.addArc(center: CGPoint(x: stemX - hookRadius, y: hookY), radius: hookRadius,
         startAngle: 0, endAngle: .pi, clockwise: true)
cg.addPath(j)
cg.setStrokeColor(NSColor.black.cgColor)
cg.setLineWidth(stroke)
cg.setLineCap(.round)
cg.strokePath()

let blockX = stemX - stroke / 2 - room - block
let lowY = hookY + stroke / 2 + room
for (y, alpha) in [(lowY + block + gap, 0.45), (lowY, 1.0)] {
    let rect = CGRect(x: blockX, y: y, width: block, height: block)
    cg.addPath(CGPath(roundedRect: rect, cornerWidth: 24, cornerHeight: 24, transform: nil))
    cg.setFillColor(NSColor(white: 0, alpha: alpha).cgColor)
    cg.fillPath()
}

NSGraphicsContext.restoreGraphicsState()
let out = CommandLine.arguments[1]
try! rep.representation(using: .png, properties: [:])!.write(to: URL(fileURLWithPath: out))
