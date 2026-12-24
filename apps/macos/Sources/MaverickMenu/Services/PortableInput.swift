import CoreImage
import Foundation
import Vision

enum PortableInput {
    /// Decode locally. Only portable v2 links are accepted in this dialog.
    static func read(_ url: URL) async throws -> Data {
        let worker = Task.detached(priority: .userInitiated) {
            try Task.checkCancellation()
            let file = try url.resourceValues(forKeys: [.isRegularFileKey, .fileSizeKey])
            guard file.isRegularFile == true, let bytes = file.fileSize, bytes <= 16 * 1024 * 1024 else {
                throw LocalIssue.input
            }
            let data = try Data(contentsOf: url)
            try Task.checkCancellation()
            if data.starts(with: Data("maverick://".utf8)) { return data }
            let image: CIImage
            if let text = String(data: data, encoding: .utf8) {
                image = try terminalQR(text)
            } else if let file = CIImage(data: data) {
                image = file
            } else {
                throw LocalIssue.noQR
            }
            let request = VNDetectBarcodesRequest()
            request.symbologies = [.qr]
            try Task.checkCancellation()
            try VNImageRequestHandler(ciImage: image).perform([request])
            try Task.checkCancellation()
            guard let codes = request.results, codes.count == 1,
                let link = codes[0].payloadStringValue, link.hasPrefix("maverick://profile/v2?")
            else { throw LocalIssue.noQR }
            return Data(link.utf8)
        }
        return try await withTaskCancellationHandler {
            try await worker.value
        } onCancel: { worker.cancel() }
    }

    /// The CLI renders two vertical modules per character with a quiet zone.
    static func terminalQR(_ text: String) throws -> CIImage {
        let rows = text.split(whereSeparator: \.isNewline)
        guard let width = rows.first?.count, (29...185).contains(width),
            rows.count * 2 == width + 1
        else { throw LocalIssue.noQR }
        let scale = 6
        var pixels = Data()
        for row in rows {
            guard row.count == width else { throw LocalIssue.noQR }
            var top = Data()
            var bottom = Data()
            for cell in row {
                guard " ▀▄█".contains(cell) else { throw LocalIssue.noQR }
                top.append(Data(repeating: "▀█".contains(cell) ? 0 : 255, count: scale))
                bottom.append(Data(repeating: "▄█".contains(cell) ? 0 : 255, count: scale))
            }
            for line in [top, bottom] {
                for _ in 0..<scale { pixels.append(line) }
            }
        }
        return CIImage(
            bitmapData: pixels, bytesPerRow: width * scale,
            size: CGSize(width: width * scale, height: rows.count * 2 * scale),
            format: .L8, colorSpace: CGColorSpaceCreateDeviceGray())
    }
}
