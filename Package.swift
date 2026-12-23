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
            url: "https://github.com/RoadWalkerTT/ogre-web-mobile/releases/download/v1.0.4/OgreMobile.xcframework.zip",
            checksum: "29783aa6f575754159d43338312b7a2f747642574177dad9c844781bcc1c44bb"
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
