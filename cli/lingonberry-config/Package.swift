// swift-tools-version: 5.9
import PackageDescription

let package = Package(
    name: "lingonberry-config",
    platforms: [.macOS(.v14)],
    products: [
        .executable(name: "lingonberry-config", targets: ["lingonberry-config"]),
    ],
    dependencies: [],
    targets: [
        .executableTarget(
            name: "lingonberry-config",
            path: "Sources/lingonberry-config"
        ),
    ]
)
