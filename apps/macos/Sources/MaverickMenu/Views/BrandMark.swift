import SwiftUI

struct BrandMark: View {
    var body: some View {
        Canvas { context, size in
            let length = min(size.width, size.height)
            let rect = Path(roundedRect: CGRect(origin: .zero, size: size), cornerRadius: length * 0.235)
            context.fill(
                rect,
                with: .linearGradient(
                    Gradient(colors: [
                        Color(red: 0.07, green: 0.21, blue: 0.38), Color(red: 0.07, green: 0.38, blue: 0.54),
                    ]), startPoint: .zero, endPoint: CGPoint(x: length, y: length)))
            var trail = Path()
            trail.move(to: CGPoint(x: 0.18 * length, y: 0.69 * length))
            for (x, y) in [(0.34, 0.29), (0.5, 0.61), (0.66, 0.29), (0.82, 0.69)] {
                trail.addLine(to: CGPoint(x: x * length, y: y * length))
            }
            context.stroke(
                trail,
                with: .linearGradient(
                    Gradient(colors: [
                        .white, Color(red: 0.38, green: 0.97, blue: 0.83),
                    ]), startPoint: CGPoint(x: 0.32 * length, y: 0), endPoint: CGPoint(x: 0.75 * length, y: 0)),
                style: StrokeStyle(lineWidth: 0.089 * length, lineCap: .round, lineJoin: .round))
        }
    }
}
