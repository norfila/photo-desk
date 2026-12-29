// Makes assets/photo-desk.icns, the Mac's icon, from assets/photo-desk.svg.
// Run it on a Mac when the drawing changes: swift scripts/build-mac-icon.swift
import AppKit

let root = URL(fileURLWithPath: #filePath).deletingLastPathComponent().deletingLastPathComponent()
let assets = root.appendingPathComponent("assets")
guard let drawing = NSImage(contentsOf: assets.appendingPathComponent("photo-desk.svg")) else { fatalError("no drawing") }
let set = FileManager.default.temporaryDirectory.appendingPathComponent("photo-desk-\(ProcessInfo.processInfo.processIdentifier).iconset")
try FileManager.default.createDirectory(at: set, withIntermediateDirectories: true)
for points in [16, 32, 128, 256, 512] {
    for scale in [1, 2] {
        let pixels = points * scale
        let picture = CGContext(
            data: nil, width: pixels, height: pixels, bitsPerComponent: 8, bytesPerRow: 0,
            space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
        NSGraphicsContext.current = NSGraphicsContext(cgContext: picture, flipped: false)
        drawing.draw(in: NSRect(x: 0, y: 0, width: pixels, height: pixels))
        let png = NSBitmapImageRep(cgImage: picture.makeImage()!).representation(using: .png, properties: [:])!
        try png.write(to: set.appendingPathComponent("icon_\(points)x\(points)\(scale == 2 ? "@2x" : "").png"))
    }
}
let iconutil = try Process.run(
    URL(fileURLWithPath: "/usr/bin/iconutil"),
    arguments: ["--convert", "icns", "--output", assets.appendingPathComponent("photo-desk.icns").path, set.path])
iconutil.waitUntilExit()
try FileManager.default.removeItem(at: set)
exit(iconutil.terminationStatus)
