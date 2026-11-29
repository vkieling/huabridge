// swift-tools-version: 5.9
import PackageDescription

// The macOS Bluetooth Classic helper only. The Swift CLI sources were removed once the Rust
// workspace reached parity; the sources are recoverable from git history (see
// docs/history/README.md).
let package = Package(
    name: "HuaBridgeBTHelper",
    platforms: [.macOS(.v13)],
    products: [
        .executable(name: "huabridge-bt-helper", targets: ["HuaBridgeBTHelper"]),
    ],
    targets: [
        /// macOS IOBluetooth RFCOMM byte transport.
        .target(
            name: "HuaBridgeMacBT",
            linkerSettings: [
                .linkedFramework("IOBluetooth"),
                .linkedFramework("CoreBluetooth"),
            ]
        ),
        /// NDJSON Bluetooth Classic helper process (`docs/helper-protocol.md`).
        .executableTarget(
            name: "HuaBridgeBTHelper",
            dependencies: ["HuaBridgeMacBT"],
            linkerSettings: [
                .linkedFramework("IOBluetooth"),
                .linkedFramework("CoreBluetooth"),
            ]
        ),
        .testTarget(
            name: "HuaBridgeBTHelperTests",
            dependencies: ["HuaBridgeBTHelper"]
        ),
        .testTarget(
            name: "HuaBridgeMacBTTests",
            dependencies: ["HuaBridgeMacBT"]
        ),
    ]
)
