// swift-tools-version: 5.9
import PackageDescription

let package = Package(
    name: "HuaweiFitCLI",
    platforms: [.macOS(.v13)],
    products: [
        .executable(name: "huawei-fit", targets: ["HuaweiFitCLI"]),
        .executable(name: "huawei-bt-helper", targets: ["HuaweiBTHelper"]),
        .library(name: "HuaweiWatchCore", targets: ["HuaweiWatchCore"]),
        .library(name: "HuaweiWatchData", targets: ["HuaweiWatchData"]),
    ],
    targets: [
        /// Wire format, framing, crypto, HiChain authentication, credentials and capability
        /// discovery. Platform-independent; depends only on Foundation/CryptoKit/Security.
        .target(
            name: "HuaweiWatchCore",
            linkerSettings: [
                .linkedFramework("Security"),
                .linkedFramework("CryptoKit"),
            ]
        ),
        /// Data readers (device info, activity, sleep, workouts, files, P2P) built on top of Core.
        /// Depends only on Core so it can be reused by other front ends.
        .target(
            name: "HuaweiWatchData",
            dependencies: ["HuaweiWatchCore"],
            linkerSettings: [
                .linkedFramework("CryptoKit"),
            ]
        ),
        /// macOS IOBluetooth RFCOMM transport.
        .target(
            name: "HuaweiWatchMacBT",
            dependencies: ["HuaweiWatchCore"],
            linkerSettings: [
                .linkedFramework("IOBluetooth"),
                .linkedFramework("CoreBluetooth"),
            ]
        ),
        .executableTarget(
            name: "HuaweiFitCLI",
            dependencies: ["HuaweiWatchCore", "HuaweiWatchData", "HuaweiWatchMacBT"]
        ),
        /// NDJSON Bluetooth Classic helper process (`docs/helper-protocol.md`).
        .executableTarget(
            name: "HuaweiBTHelper",
            dependencies: ["HuaweiWatchCore", "HuaweiWatchMacBT"],
            linkerSettings: [
                .linkedFramework("IOBluetooth"),
                .linkedFramework("CoreBluetooth"),
            ]
        ),
        .testTarget(
            name: "HuaweiFitCLITests",
            dependencies: ["HuaweiFitCLI", "HuaweiWatchCore", "HuaweiWatchData", "HuaweiWatchMacBT"]
        ),
        .testTarget(
            name: "HuaweiBTHelperTests",
            dependencies: ["HuaweiBTHelper"]
        ),
    ]
)
