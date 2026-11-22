// swift-tools-version: 5.9
import PackageDescription

// The macOS Bluetooth Classic helper only. The Swift CLI (`HuaweiFitCLI`, `HuaweiWatchCore`,
// `HuaweiWatchData` and their tests) was removed once the Rust workspace reached parity; the
// sources are recoverable from git history (see docs/porting-map.md).
let package = Package(
    name: "HuaweiFitCLI",
    platforms: [.macOS(.v13)],
    products: [
        .executable(name: "huawei-bt-helper", targets: ["HuaweiBTHelper"]),
    ],
    targets: [
        /// macOS IOBluetooth RFCOMM byte transport.
        .target(
            name: "HuaweiWatchMacBT",
            linkerSettings: [
                .linkedFramework("IOBluetooth"),
                .linkedFramework("CoreBluetooth"),
            ]
        ),
        /// NDJSON Bluetooth Classic helper process (`docs/helper-protocol.md`).
        .executableTarget(
            name: "HuaweiBTHelper",
            dependencies: ["HuaweiWatchMacBT"],
            linkerSettings: [
                .linkedFramework("IOBluetooth"),
                .linkedFramework("CoreBluetooth"),
            ]
        ),
        .testTarget(
            name: "HuaweiBTHelperTests",
            dependencies: ["HuaweiBTHelper"]
        ),
        .testTarget(
            name: "HuaweiWatchMacBTTests",
            dependencies: ["HuaweiWatchMacBT"]
        ),
    ]
)
