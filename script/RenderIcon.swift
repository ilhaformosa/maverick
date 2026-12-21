import SwiftUI

@main
struct RenderIcon {
    @MainActor
    static func main() throws {
        let output = URL(fileURLWithPath: CommandLine.arguments[1], isDirectory: true)
        try FileManager.default.createDirectory(at: output, withIntermediateDirectories: false)
        for points in [16, 32, 128, 256, 512] {
            for scale in [1, 2] {
                let icon = BrandMark().frame(width: 416, height: 416).frame(width: 512, height: 512)
                let renderer = ImageRenderer(content: icon)
                renderer.scale = CGFloat(points * scale) / 512
                guard let image = renderer.cgImage,
                    let data = NSBitmapImageRep(cgImage: image).representation(using: .png, properties: [:])
                else { throw CocoaError(.fileWriteUnknown) }
                let name = "icon_\(points)x\(points)" + (scale == 2 ? "@2x" : "") + ".png"
                try data.write(to: output.appending(path: name))
            }
        }
    }
}
