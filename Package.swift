// swift-tools-version: 5.9
import PackageDescription

let package = Package(
    name: "HuaweiFitCLI",
    platforms: [.macOS(.v13)],
    products: [
        .executable(name: "huawei-fit", targets: ["HuaweiFitCLI"]),
    ],
    targets: [
        .executableTarget(
            name: "HuaweiFitCLI",
            linkerSettings: [
                .linkedFramework("IOBluetooth"),
                .linkedFramework("Security"),
                .linkedFramework("CryptoKit"),
            ]
        ),
        .testTarget(
            name: "HuaweiFitCLITests",
            dependencies: ["HuaweiFitCLI"]
        ),
    ]
)
