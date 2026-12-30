// Generate the input-source template and app icon with: xcrun swift tools/icons.swift
import AppKit
import CoreGraphics
import ImageIO
import UniformTypeIdentifiers

let fm = FileManager.default
let root = URL(fileURLWithPath: #filePath).deletingLastPathComponent().deletingLastPathComponent()
let cache = root.appendingPathComponent(".cache/icons")
let resources = root.appendingPathComponent("macos/Resources")
let iconSet = cache.appendingPathComponent("Xiaoqiu.iconset")
for dir in [cache, resources, iconSet] {
    try fm.createDirectory(at: dir, withIntermediateDirectories: true)
}
let rgb = CGColorSpace(name: CGColorSpace.sRGB)!
func color(_ hex: UInt32, _ a: CGFloat = 1) -> CGColor {
    let channels = [16, 8, 0].map { CGFloat((hex >> $0) & 255) / 255 }
    return CGColor(colorSpace: rgb, components: channels + [a])!
}

func canvas(_ pixels: Int) -> CGContext {
    let context = CGContext(data: nil, width: pixels, height: pixels, bitsPerComponent: 8,
                            bytesPerRow: 0, space: rgb,
                            bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
    context.setAllowsAntialiasing(true)
    context.setShouldAntialias(true)
    return context
}

func save(_ image: CGImage, _ url: URL) {
    let writer = CGImageDestinationCreateWithURL(url as CFURL, UTType.png.identifier as CFString, 1, nil)!
    CGImageDestinationAddImage(writer, image, nil)
    precondition(CGImageDestinationFinalize(writer))
}

// The shaft is part of the leading vane. The curved opening and two
// outer cuts are negative space, so they work in both system appearances.
func plume(compact: Bool) -> CGPath {
    let p = CGMutablePath()
    func move(_ x: CGFloat, _ y: CGFloat) { p.move(to: CGPoint(x: x, y: y)) }
    func line(_ x: CGFloat, _ y: CGFloat) { p.addLine(to: CGPoint(x: x, y: y)) }
    func curve(_ a: CGFloat, _ b: CGFloat, _ c: CGFloat, _ d: CGFloat, _ x: CGFloat, _ y: CGFloat) {
        p.addCurve(to: CGPoint(x: x,y: y), control1: CGPoint(x: a,y: b), control2: CGPoint(x: c,y: d))
    }
    move(3, 8)
    curve(6, 13, 12, 21, 17, 27)
    curve(15, 38, 17, 48, 21, 55)
    line(33, 62)
    line(25, 62)
    curve(42, 85, 65, 94, 93, 97)
    curve(96, 97.4, 97.5, 96, 97.2, 93)
    curve(96, 69, 90, 51, 78, 39)
    line(compact ? 55 : 59, 39)
    line(70, 32)
    curve(58, 22, 43, 18, compact ? 35 : 31, compact ? 19 : 18)
    curve(compact ? 48 : 43, 37, 62, 54, 79, 76)
    curve(53, compact ? 60 : 58, 30, 35, compact ? 12 : 10, 3)
    curve(7, -1, 0, 2, 3, 8)
    p.closeSubpath()
    return p
}

// Plain ICNS, with its own continuous corners and an inset for the Dock.
func plate() -> CGPath {
    let p = CGMutablePath()
    let a: CGFloat = 9.75, b: CGFloat = 90.25
    p.move(to: CGPoint(x: 50, y: a))
    for i in 0..<4 {
        let t = CGAffineTransform(translationX: 50, y: 50)
            .rotated(by: CGFloat(i) * .pi / 2).translatedBy(x: -50, y: -50)
        func pt(_ x: CGFloat, _ y: CGFloat) -> CGPoint { CGPoint(x: x, y: y).applying(t) }
        p.addLine(to: pt(64, a))
        p.addCurve(to: pt(84.7, 15.3), control1: pt(76, a), control2: pt(80.4, 11.0))
        p.addCurve(to: pt(b, 36), control1: pt(89, 19.6), control2: pt(b, 24))
        p.addLine(to: pt(b, 50))
    }
    p.closeSubpath()
    return p
}

func appIcon(_ size: Int) -> CGImage {
    let c = canvas(size)
    let scale = CGFloat(size) / 100
    c.scaleBy(x: scale, y: scale)
    let panel = plate()
    c.saveGState()
    c.setShadow(offset: CGSize(width: 0, height: -1.7 * scale), blur: 3.5 * scale, color: color(0x08204e, 0.34))
    c.addPath(panel)
    c.setFillColor(color(0x314ac9))
    c.fillPath()
    c.restoreGState()

    c.addPath(panel)
    c.clip()
    let bg = CGGradient(colorsSpace: rgb, colors: [color(0x4730b7), color(0x4748ee), color(0x1d86e5), color(0x13cabf)] as CFArray,
                        locations: [0.0, 0.36, 0.69, 1.0])!
    c.drawLinearGradient(bg, start: CGPoint(x: 19, y: 7), end: CGPoint(x: 79, y: 95),
                         options: [.drawsBeforeStartLocation, .drawsAfterEndLocation])
    let glow = CGGradient(colorsSpace: rgb, colors: [color(0xa3fff5, 0.47), color(0x54eaf0, 0)] as CFArray, locations: [0, 1])!
    c.drawRadialGradient(glow, startCenter: CGPoint(x: 70, y: 100), startRadius: 0,
                         endCenter: CGPoint(x: 70, y: 100), endRadius: 44, options: [])
    if size >= 64 {
        c.addPath(panel)
        c.setStrokeColor(color(0xffffff, 0.32))
        c.setLineWidth(0.66)
        c.strokePath()
    }
    let compact = size <= 32
    let mark: CGFloat = compact ? 0.64 : 0.589
    c.translateBy(x: 50 - mark * 51.7, y: 50 - mark * 50.4)
    c.scaleBy(x: mark, y: mark)
    if !compact {
        c.setShadow(offset: CGSize(width: -0.4 * scale, height: -1.2 * scale), blur: 2.4 * scale, color: color(0x06256e, 0.27))
    }
    c.addPath(plume(compact: compact))
    c.setFillColor(color(0xffffff))
    c.fillPath()
    return c.makeImage()!
}

for side in [16, 32, 128, 256, 512] {
    for multiplier in [1, 2] {
        let file = "icon_\(side)x\(side)" + (multiplier == 2 ? "@2x" : "") + ".png"
        save(appIcon(side * multiplier), iconSet.appendingPathComponent(file))
    }
}

let iconutil = Process()
iconutil.executableURL = URL(fileURLWithPath: "/usr/bin/iconutil")
iconutil.arguments = ["-c", "icns", iconSet.path, "-o", resources.appendingPathComponent("Xiaoqiu.icns").path]
try iconutil.run()
iconutil.waitUntilExit()
precondition(iconutil.terminationStatus == 0)

var box = CGRect(x: 0, y: 0, width: 16, height: 16)
let path = resources.appendingPathComponent("XiaoqiuMenu.pdf")
let pdf = CGContext(path as CFURL, mediaBox: &box, nil)!
pdf.beginPDFPage(nil)
pdf.translateBy(x: 0.48, y: 0.44)
pdf.scaleBy(x: 0.15, y: 0.15)
pdf.addPath(plume(compact: true))
pdf.setFillColor(CGColor(gray: 0, alpha: 1))
pdf.fillPath()
pdf.endPDFPage()
pdf.closePDF()

let doc = CGPDFDocument(path as CFURL)!
precondition(doc.numberOfPages == 1)
let page = doc.page(at: 1)!
precondition(page.getBoxRect(.mediaBox) == box)
for size in [16, 32, 128] {
    let context = canvas(size)
    let scale = CGFloat(size) / 16
    context.scaleBy(x: scale, y: scale)
    context.drawPDFPage(page)
    save(context.makeImage()!, cache.appendingPathComponent("menu-\(size).png"))
}
