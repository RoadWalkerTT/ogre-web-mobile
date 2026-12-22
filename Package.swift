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
            url: "https://github.com/RoadWalkerTT/ogre-web-mobile/releases/download/v1.0.2/OgreMobile.xcframework.zip",
            checksum: "d1207fb70bdb3f7e91bf445d2ea445156617e94952ee079c81e5bb06b66c6b92"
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
