// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "MaverickMenu",
    platforms: [.macOS(.v14)],
    products: [.executable(name: "MaverickMenu", targets: ["MaverickMenu"])],
    targets: [
        .executableTarget(name: "MaverickMenu"),
        .testTarget(name: "MaverickMenuTests", dependencies: ["MaverickMenu"]),
    ]
)
