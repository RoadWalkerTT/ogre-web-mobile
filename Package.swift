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
            url: "https://github.com/RoadWalkerTT/ogre-web-mobile/releases/download/v1.0.5/OgreMobile.xcframework.zip",
            checksum: "d150367917ff6bda40efbfeda50737e3fbb26602b6eeb525d3b4d283b042006b"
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
                .linkedFramework("ImageIO"),
                .linkedFramework("Foundation"),
                .linkedFramework("UIKit"),
            ]
        ),
    ]
)
