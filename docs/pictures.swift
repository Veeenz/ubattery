// Makes the pictures of the README from the snapshots of the window test:
//
//     cargo test --test window && swift docs/pictures.swift
//
// social.png is what appears when the page is shared: GitHub wants it uploaded by hand, in the
// settings of the repository. The pictures of the menu are not made here: opening a real menu takes
// the keyboard away from whoever is using the Mac.
import AppKit

let root = URL(fileURLWithPath: #filePath).deletingLastPathComponent().deletingLastPathComponent()

func load(_ path: String) -> CGImage {
    NSBitmapImageRep(data: try! Data(contentsOf: root.appending(path: path)))!.cgImage!
}

func gray(_ white: CGFloat, _ alpha: CGFloat = 1) -> CGColor {
    CGColor(srgbRed: white, green: white, blue: white, alpha: alpha)
}

func canvas(_ width: CGFloat, _ height: CGFloat, _ draw: (CGContext) -> Void) -> CGImage {
    let context = CGContext(
        data: nil, width: Int(width.rounded()), height: Int(height.rounded()), bitsPerComponent: 8,
        bytesPerRow: 0, space: CGColorSpace(name: CGColorSpace.sRGB)!,
        bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
    context.interpolationQuality = .high
    draw(context)
    return context.makeImage()!
}

/// Rounded corners, an edge and a shadow, on a transparent background: it suits both themes of GitHub.
func framed(_ image: CGImage, dark: Bool, radius: CGFloat, margin: CGFloat, lights: Bool) -> CGImage {
    let size = CGSize(width: image.width, height: image.height)
    return canvas(size.width + 2 * margin, size.height + 2 * margin) { context in
        let box = CGRect(origin: CGPoint(x: margin, y: margin * 1.2), size: size)
        let shape = CGPath(roundedRect: box, cornerWidth: radius, cornerHeight: radius, transform: nil)
        context.saveGState()
        let shadow = CGSize(width: 0, height: -margin / 4)
        context.setShadow(offset: shadow, blur: margin * 0.65, color: gray(0, dark ? 0.55 : 0.32))
        context.addPath(shape)
        context.fillPath()
        context.restoreGState()
        context.saveGState()
        context.addPath(shape)
        context.clip()
        context.draw(image, in: box)
        context.restoreGState()
        context.addPath(shape)
        context.setStrokeColor(dark ? gray(1, 0.22) : gray(0, 0.16))
        context.strokePath()
        // The test draws the window without the three buttons of macOS.
        for (index, color) in [(1, 0.37, 0.34), (1, 0.74, 0.18), (0.16, 0.78, 0.25)].enumerated() where lights {
            let button = CGRect(
                x: box.minX + 36 + 46 * CGFloat(index), y: box.maxY - 66, width: 28, height: 28)
            context.setFillColor(CGColor(srgbRed: color.0, green: color.1, blue: color.2, alpha: 1))
            context.fillEllipse(in: button)
        }
    }
}

func save(_ image: CGImage, _ name: String, width: CGFloat) {
    let height = CGFloat(image.height) * width / CGFloat(image.width)
    let small = canvas(width, height) { $0.draw(image, in: CGRect(x: 0, y: 0, width: width, height: height)) }
    let png = NSBitmapImageRep(cgImage: small).representation(using: .png, properties: [:])!
    try! png.write(to: root.appending(path: "docs/images/\(name).png"))
    print("docs/images/\(name).png", png.count / 1024, "KB")
}

func snapshot(_ name: String, dark: Bool) -> CGImage {
    framed(load("target/snapshots/\(name).png"), dark: dark, radius: 32, margin: 112, lights: true)
}

for (language, folder) in [("en", ""), ("it", "it/")] {
    for theme in ["light", "dark"] {
        let dark = theme == "dark"
        save(snapshot("\(language)-window-\(theme)", dark: dark), "\(folder)window-\(theme)", width: 1760)
        for panel in ["app", "battery"] {
            // The details are on the right, under the title bar. The cut falls between two groups of both.
            let part = load("target/snapshots/\(language)-\(panel)-\(theme).png")
                .cropping(to: CGRect(x: 1762, y: 104, width: 718, height: 1120))!
            save(
                framed(part, dark: dark, radius: 24, margin: 56, lights: false),
                "\(folder)\(panel)-\(theme)", width: 830)
        }
    }
}

let social = canvas(1280, 640) { context in
    context.setFillColor(CGColor(srgbRed: 0.05, green: 0.07, blue: 0.09, alpha: 1))
    context.fill(CGRect(x: 0, y: 0, width: 1280, height: 640))
    let window = snapshot("en-window-dark", dark: true)
    let height = 1180 * CGFloat(window.height) / CGFloat(window.width)
    context.draw(window, in: CGRect(x: 520, y: 640 - 30 - height, width: 1180, height: height))
    context.draw(load("docs/images/icon.png"), in: CGRect(x: 56, y: 392, width: 144, height: 144))
    NSGraphicsContext.current = NSGraphicsContext(cgContext: context, flipped: false)
    func write(_ text: String, _ size: CGFloat, _ weight: NSFont.Weight, _ white: CGFloat, _ box: CGRect) {
        let font = NSFont.systemFont(ofSize: size, weight: weight)
        let color = NSColor(cgColor: gray(white))!
        NSAttributedString(string: text, attributes: [.font: font, .foregroundColor: color])
            .draw(with: box, options: .usesLineFragmentOrigin)
    }
    write("µBattery", 76, .bold, 1, CGRect(x: 64, y: 280, width: 460, height: 100))
    write(
        "See which apps drain\nyour Mac's battery,\nand by how much.", 34, .regular, 0.72,
        CGRect(x: 66, y: 120, width: 430, height: 140))
}
save(social, "social", width: 1280)
