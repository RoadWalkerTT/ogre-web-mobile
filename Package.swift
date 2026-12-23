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
            url: "https://github.com/RoadWalkerTT/ogre-web-mobile/releases/download/v1.0.3/OgreMobile.xcframework.zip",
            checksum: "1706e7e70f0f7426917747bf0c2889655cfff0658279f7b9d7dfd6136e99ba1b"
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
