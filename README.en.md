# OgreWM (OGRE for Web & Mobile)

[繁體中文](README.md) · **English**

[![CI](https://github.com/RoadWalkerTT/ogre-web-mobile/actions/workflows/ci.yml/badge.svg)](https://github.com/RoadWalkerTT/ogre-web-mobile/actions/workflows/ci.yml)
[![Deploy Playground](https://github.com/RoadWalkerTT/ogre-web-mobile/actions/workflows/pages.yml/badge.svg)](https://roadwalkertt.github.io/ogre-web-mobile/)
[![Release](https://img.shields.io/github/v/release/RoadWalkerTT/ogre-web-mobile)](https://github.com/RoadWalkerTT/ogre-web-mobile/releases)
[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)

OgreWM is an open-source, cross-platform 3D rendering engine with a single Rust (`wgpu`) core and high-level TypeScript, Swift, and Kotlin wrappers (current released version: `v1.0.6`).

* **Live interactive WebGPU / WebGL 2 playground:** https://roadwalkertt.github.io/ogre-web-mobile/
* **Cross-platform release assets:** https://github.com/RoadWalkerTT/ogre-web-mobile/releases

The project uses a hybrid architecture:

1. **Public developer API:** Familiar OGRE scene-graph concepts (`OgreRoot`, `SceneManager`, `SceneNode`, `Entity`, `Camera`, `Light`). Web developers get a type-safe TypeScript SDK (`@ogre-wm/sdk`) with React/Vue adapters, OffscreenCanvas web workers, and WebXR controls. Mobile developers get native Swift (SPM XCFramework) and Kotlin (multi-ABI Android AAR) integrations.
2. **Modern internal rendering pipeline:** Ogre-Next-inspired data-oriented design (DOD), contiguous structure-of-arrays (SoA) storage, 64-bit generational handles, frustum culling, distance-based LOD, GPU instancing, and a Cook-Torrance GGX PBR pipeline. Features include three-cascade CSM shadows with 15% transition blending, dynamic-offset multi-skeleton skinning, split-sum HDRI IBL with GGX BRDF LUT, clearcoat, double-sided materials, morph targets, debug wireframe overlays, and ACES/Bloom/FXAA post-processing.
3. **Asset compatibility:** glTF 2.0 (including `KHR_materials_clearcoat`, multi-skeleton animation and platform-native texture decoding) and KTX2 compressed textures are first-class formats. A unified brace-aware lexer handles classic OGRE `.material`, `.mesh.xml`, binary `.mesh`, `.scene`, `.skeleton.xml`/`.skeleton`, `.particle` and `.compositor` assets.

## Repository layout

```text
ogre-web-mobile/
├── crates/
│   ├── ogre-core/        # DOD scene graph, generational handles, culling, LOD, ray picking, physics abstraction
│   ├── ogre-assets/      # glTF 2.0, KTX2, unified OGRE lexer and asset parsers
│   ├── ogre-render/      # wgpu rendering (CSM, skinning, IBL, clearcoat, debug lines, compositor)
│   ├── ogre-wasm/        # wasm-bindgen bridge (HTMLCanvasElement and worker OffscreenCanvas)
│   └── ogre-mobile/      # iOS Metal C ABI and Android JNI / ANativeWindow bridge and lifecycle state
├── packages/
│   └── sdk/              # TypeScript SDK, React/Vue, worker client/host, WebXR, dual WASM bundles
├── apps/
│   ├── web-demo/         # Vite, interactive WebGPU/WebGL 2 playground and scene inspector
│   └── mobile-shell/     # iOS SwiftUI (Metal) and Android :ogre-sdk / :app (Vulkan / GLES)
├── docs/                 # Traditional Chinese documentation, tutorials, ADRs
│   └── en/              # English documentation, tutorials, ADRs
└── scripts/              # WASM, iOS, Android, web E2E and version synchronization
```

## Requirements

1. **Web / TypeScript:** Node.js 20 or later (npm workspaces).
2. **Rust and WASM:** Use the Rust version pinned in CI (currently 1.100.1), the `wasm32-unknown-unknown` target, and `wasm-pack`.
3. **Native builds (optional):**
   * iOS: macOS, Xcode, `aarch64-apple-ios` and `aarch64-apple-ios-sim` targets.
   * Android: JDK 17, Android NDK 27, `cargo-ndk`, `aarch64-linux-android` and `armv7-linux-androideabi` targets.

## Installation (Web / Rust / iOS / Android)

### 1. Web (`@ogre-wm/sdk`)

```bash
# Install the GitHub Release asset; no local Rust toolchain required.
npm install https://github.com/RoadWalkerTT/ogre-web-mobile/releases/download/v1.0.6/ogre-wm-sdk-1.0.6.tgz

# If npm registry publishing is configured:
# npm install @ogre-wm/sdk
```

### 2. Rust (`ogre-core` / `ogre-assets` / `ogre-render`)

```toml
[dependencies]
ogre-core = { git = "https://github.com/RoadWalkerTT/ogre-web-mobile", tag = "v1.0.6" }
ogre-assets = { git = "https://github.com/RoadWalkerTT/ogre-web-mobile", tag = "v1.0.6" }
ogre-render = { git = "https://github.com/RoadWalkerTT/ogre-web-mobile", tag = "v1.0.6" }
```

### 3. iOS (Swift Package Manager, Metal)

Add the package in Xcode's Package Dependencies or in `Package.swift`:

```swift
dependencies: [
    .package(url: "https://github.com/RoadWalkerTT/ogre-web-mobile.git", from: "1.0.6")
]
```

`Package.swift` uses a remote `.binaryTarget(url:checksum:)` to retrieve the checksum-pinned `OgreMobile.xcframework.zip`. Consumers do not need a local Rust compiler.

### 4. Android (Gradle Maven / multi-ABI AAR, Vulkan with GLES fallback)

Download `ogre-sdk-release.aar` from GitHub Releases (includes 16 KB page-aligned `arm64-v8a` and `armeabi-v7a`), or use GitHub Packages Maven:

```kotlin
repositories {
    maven {
        url = uri("https://maven.pkg.github.com/RoadWalkerTT/ogre-web-mobile")
    }
}
dependencies {
    implementation("org.ogrewm:ogre-sdk:1.0.6")
}
```

The [release workflow](.github/workflows/release.yml) publishes GitHub Release assets and Android GitHub Packages for stable release tags after verification. npmjs and crates.io publishing run only when the corresponding repository secrets are configured (`NPM_TOKEN` and `CARGO_REGISTRY_TOKEN`).

## Build and verify from source

### 1. Rust core, offscreen GPU pixel regression and stress benchmark

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps
cargo test --workspace --all-features
cargo run --release -p ogre-render --example bench_v08_stress
```

### 2. Dual WASM bundles, TypeScript SDK and web playground

```bash
./scripts/build-wasm.sh
npm ci
npm run typecheck
npm run test:ts
npm run dev:web
```

### 3. Native libraries and version synchronization

```bash
./scripts/build-ios.sh
./scripts/package-ios-xcframework.sh
./scripts/build-android.sh
./scripts/sync-version.sh 1.0.6
```

Local builds are for development and testing. Before publishing, follow the release workflow and privacy checks; do not upload an unverified local XCFramework or overwrite a checksum-pinned public release asset.

## Documentation

* [Architecture](docs/en/ARCHITECTURE.md)
* [API reference](docs/en/API.md)
* [Migration from OGRE 1.x / Ogre-Next](docs/en/MIGRATION_FROM_OGRE.md)
* [Performance and artifact-size benchmarks](docs/en/BENCHMARKS.md)
* [Roadmap and milestones](docs/en/ROADMAP.md)
* Tutorials: [01 Hello Cube](docs/en/tutorials/01-hello-cube.md) · [02 glTF PBR textures](docs/en/tutorials/02-gltf-pbr-textures.md) · [03 Migrating OGRE assets](docs/en/tutorials/03-migrating-ogre-assets.md) · [04 React / Vue and mobile HUD](docs/en/tutorials/04-react-vue-mobile-hud.md)
* [Security policy](SECURITY.md)
* [Release history (English)](CHANGELOG.en.md) · [Full original changelog](CHANGELOG.md)
* [ADR-0001: Rust and wgpu as one cross-platform core](docs/en/adr/0001-rust-wgpu-core.md)
* [ADR-0002: Separate the OGRE scene-graph API from internal DOD PBR](docs/en/adr/0002-hybrid-ogre-api.md)
* [Contributor guide](CONTRIBUTING.en.md) · [SDK README](packages/sdk/README.md) · [Mobile shell README](apps/mobile-shell/README.en.md)
* [Maintaining the translations](docs/en/README.md)

## License

[MIT License](LICENSE), compatible with the upstream OGRE license.
