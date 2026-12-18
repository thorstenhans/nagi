// Draws the app icon and writes its PNG sizes into the folder given:
//   swift scripts/icon.swift OUT.iconset && iconutil -c icns OUT.iconset
import AppKit

func color(_ hex: Int) -> NSColor {
    NSColor(srgbRed: CGFloat(hex >> 16 & 0xff) / 255, green: CGFloat(hex >> 8 & 0xff) / 255,
            blue: CGFloat(hex & 0xff) / 255, alpha: 1)
}

/// 凪, calm at sea, over a still horizon, on the Osaka Jade page.
func draw(_ size: CGFloat) -> Data {
    let rep = NSBitmapImageRep(
        bitmapDataPlanes: nil, pixelsWide: Int(size), pixelsHigh: Int(size), bitsPerSample: 8,
        samplesPerPixel: 4, hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB,
        bytesPerRow: 0, bitsPerPixel: 0)!
    NSGraphicsContext.saveGraphicsState()
    NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: rep)
    // Apple's icon grid: an 824 point tile on a 1024 point canvas.
    let unit = size / 1024
    let tile = NSRect(x: 100 * unit, y: 100 * unit, width: 824 * unit, height: 824 * unit)
    let shape = NSBezierPath(roundedRect: tile, xRadius: 185 * unit, yRadius: 185 * unit)
    NSGradient(starting: color(0x0c1512), ending: color(0x1c2f27))!.draw(in: shape, angle: 90)

    let font = NSFont(name: "HiraMinProN-W6", size: 470 * unit)!
    let glyph = NSAttributedString(
        string: "凪", attributes: [.font: font, .foregroundColor: color(0xc1c497)])
    let bounds = glyph.size()
    glyph.draw(at: NSPoint(x: (size - bounds.width) / 2, y: 330 * unit))

    color(0x509475).setFill()
    NSBezierPath(
        roundedRect: NSRect(x: 282 * unit, y: 260 * unit, width: 460 * unit, height: 22 * unit),
        xRadius: 11 * unit, yRadius: 11 * unit
    ).fill()
    NSGraphicsContext.restoreGraphicsState()
    return rep.representation(using: .png, properties: [:])!
}

let out = URL(fileURLWithPath: CommandLine.arguments[1])
try! FileManager.default.createDirectory(at: out, withIntermediateDirectories: true)
for points in [16, 32, 128, 256, 512] {
    for scale in [1, 2] {
        let suffix = scale == 1 ? "" : "@2x"
        let name = "icon_\(points)x\(points)\(suffix).png"
        try! draw(CGFloat(points * scale)).write(to: out.appendingPathComponent(name))
    }
}
