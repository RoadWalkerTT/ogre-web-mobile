// swift-tools-version: 5.9
import PackageDescription

let package = Package(
    name: "OgreMobile",
    platforms: [
        .iOS(.v15),
    ],
    products: [
        .library(
            name: "OgreMobile",
            targets: ["OgreMobile", "OgreMobileFFI"]
        ),
    ],
    targets: [
        .binaryTarget(
            name: "OgreMobileFFI",
            path: "apps/mobile-shell/ios/build/OgreMobile.xcframework"
        ),
        .target(
            name: "OgreMobile",
            dependencies: ["OgreMobileFFI"],
            path: "apps/mobile-shell/ios",
            exclude: ["build", "include", "OgreMobile.h", "OgreDemoApp"],
            sources: ["OgreMetalView.swift"],
            linkerSettings: [
                .linkedFramework("Metal"),
                .linkedFramework("QuartzCore"),
                .linkedFramework("CoreGraphics"),
                .linkedFramework("Foundation"),
                .linkedFramework("UIKit"),
            ]
        ),
    ]
)
