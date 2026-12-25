# OgreWM (OGRE for Web & Mobile)

**English** · [繁體中文](README.md) · [简体中文](README.zh-Hans.md)　|　[Documentation](docs/README.en.md)

[![CI](https://github.com/RoadWalkerTT/ogre-web-mobile/actions/workflows/ci.yml/badge.svg)](https://github.com/RoadWalkerTT/ogre-web-mobile/actions/workflows/ci.yml)
[![Deploy Playground](https://github.com/RoadWalkerTT/ogre-web-mobile/actions/workflows/pages.yml/badge.svg)](https://roadwalkertt.github.io/ogre-web-mobile/)
[![Release](https://img.shields.io/github/v/release/RoadWalkerTT/ogre-web-mobile)](https://github.com/RoadWalkerTT/ogre-web-mobile/releases)
[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)

OgreWM is an open-source 3D renderer for the web, iOS and Android. TypeScript, Swift and Kotlin applications share a Rust core built on `wgpu`. The current stable release is `v1.0.6`.

[Hello Cube](docs/tutorials/01-hello-cube.en.md) · [TypeScript SDK](packages/sdk/README.md) · [iOS and Android](apps/mobile-shell/README.en.md) · [API reference](docs/API.en.md)

* [Try the WebGPU and WebGL 2 playground](https://roadwalkertt.github.io/ogre-web-mobile/)
* [Download release packages](https://github.com/RoadWalkerTT/ogre-web-mobile/releases)

## How it works
1. **Scene graph.** Build scenes with `OgreRoot`, `SceneManager`, `SceneNode`, `Entity`, `Camera` and `Light`. The TypeScript SDK (`@ogre-wm/sdk`) includes React and Vue adapters, a Web Worker for `OffscreenCanvas` and a WebXR controller. Swift apps can use the SPM `XCFramework` and Kotlin apps can use the multi-ABI Android `.aar`.
2. **Rendering.** The engine stores scene data in contiguous arrays with 64-bit generational handles. Frustum culling, distance-based LOD and GPU instancing reduce work per frame. The Cook–Torrance GGX pipeline supports three shadow cascades with a 15% blend region, dynamic offsets for multiple skeletons, split-sum HDR lighting with a GGX BRDF lookup table, clearcoat, double-sided materials, morph targets, debug lines and ACES, bloom and FXAA postprocessing.
3. **Assets.** Import glTF 2.0 with `KHR_materials_clearcoat`, multiple skeletons and native texture decoding, or use hardware-compressed KTX2 textures. The OGRE importers support `.material`, `.mesh.xml`, binary `.mesh`, `.scene`, `.skeleton.xml`, `.skeleton`, `.particle` and `.compositor`, with a shared lexer for script formats.

---

## Repository layout

```text
ogre-web-mobile/
├── crates/
│   ├── ogre-core/        # Scene data, handles, culling, LOD, picking and PhysicsWorld
│   ├── ogre-assets/      # glTF 2.0, KTX2, OGRE lexer and asset parsers
│   ├── ogre-render/      # wgpu pipeline, cascades, skinning, IBL, clearcoat, debug lines and effects
│   ├── ogre-wasm/        # wasm-bindgen bridge for HTMLCanvasElement and OffscreenCanvas
│   └── ogre-mobile/      # iOS Metal C ABI, Android JNI, ANativeWindow and SurfaceLifecycleState
├── packages/
│   └── sdk/              # TypeScript, React, Vue, workers, WebXR and both WASM packages
├── apps/
│   ├── web-demo/         # Vite playground and scene inspector
│   └── mobile-shell/     # iOS SwiftUI app (Metal) and Android :ogre-sdk / :app (Vulkan or GLES)
├── docs/
│   ├── ARCHITECTURE.md          # System design
│   ├── API.md                   # Web, Rust and mobile APIs
│   ├── BENCHMARKS.md            # Stress tests and package sizes
│   ├── MIGRATION_FROM_OGRE.md   # Migration from OGRE 1.x and Ogre-Next
│   ├── ROADMAP.md               # Milestones and verification
│   └── adr/                     # Architecture decision records
└── scripts/              # Builds, browser tests and version synchronization
```

---

## Requirements

1. **Web and TypeScript** use Node.js 20 or later with npm workspaces.
2. **Rust and WASM** require Rust 1.82 or later, the `wasm32-unknown-unknown` target and `wasm-pack`.
3. **Optional mobile builds** require the following tools.
   * iOS uses macOS, Xcode and the `aarch64-apple-ios` and `aarch64-apple-ios-sim` targets.
   * Android uses JDK 17, Android NDK 27, `cargo-ndk` and the `aarch64-linux-android` and `armv7-linux-androideabi` targets.

---

## Installation

### 1. Web (`@ogre-wm/sdk`)

```bash
# Install the prebuilt package without a local Rust toolchain.
npm install https://github.com/RoadWalkerTT/ogre-web-mobile/releases/download/v1.0.6/ogre-wm-sdk-1.0.6.tgz

# If published to the npm registry, use the package name.
# npm install @ogre-wm/sdk
```

### 2. Rust (`ogre-core`, `ogre-assets` and `ogre-render`)

```toml
[dependencies]
ogre-core = { git = "https://github.com/RoadWalkerTT/ogre-web-mobile", tag = "v1.0.6" }
ogre-assets = { git = "https://github.com/RoadWalkerTT/ogre-web-mobile", tag = "v1.0.6" }
ogre-render = { git = "https://github.com/RoadWalkerTT/ogre-web-mobile", tag = "v1.0.6" }
```

### 3. iOS with Swift Package Manager and Metal

Add the dependency in Xcode under `Package Dependencies` or in `Package.swift`.

```swift
dependencies: [
    .package(url: "https://github.com/RoadWalkerTT/ogre-web-mobile.git", from: "1.0.6")
]
```

> `Package.swift` uses a remote `.binaryTarget(url:checksum:)` to download and verify `OgreMobile.xcframework.zip`. You can skip installing Rust locally.

### 4. Android with Maven or a multi-ABI `.aar`

The renderer uses Vulkan with a GLES fallback. Download `ogre-sdk-release.aar` from GitHub Releases for `arm64-v8a` (16 KB page alignment) and `armeabi-v7a`, or reference the package through the GitHub Packages Maven registry.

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

> On a `v*.*.*` tag, [release.yml](.github/workflows/release.yml) publishes GitHub Release assets and the Android package. The optional repository secrets `NPM_TOKEN` and `CARGO_REGISTRY_TOKEN` enable publication to npm and crates.io.

---

## Build and test from source

### 1. Check Rust, run offscreen GPU pixel tests and benchmark the renderer

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps
cargo test --workspace --all-features
cargo run --release -p ogre-render --example bench_v08_stress
```

### 2. Build both WASM packages, check TypeScript and start the playground

```bash
./scripts/build-wasm.sh
npm install
npm run typecheck
npm run test:ts
npm run dev:web
```

### 3. Build mobile libraries and synchronize project versions

```bash
./scripts/build-ios.sh
./scripts/package-ios-xcframework.sh
./scripts/build-android.sh
./scripts/sync-version.sh 1.0.6
```

---

## Documentation

* [TypeScript SDK and 3D parade ring](packages/sdk/README.md)
* [Native mobile examples](apps/mobile-shell/README.en.md)
* [Architecture](docs/ARCHITECTURE.en.md)
* [API reference](docs/API.en.md)
* [Migrate from OGRE 1.x or Ogre-Next](docs/MIGRATION_FROM_OGRE.en.md)
* [Benchmarks and package sizes](docs/BENCHMARKS.en.md)
* [Roadmap](docs/ROADMAP.en.md)
* Tutorials · [01 Hello Cube](docs/tutorials/01-hello-cube.en.md) · [02 glTF and PBR textures](docs/tutorials/02-gltf-pbr-textures.en.md) · [03 OGRE assets](docs/tutorials/03-migrating-ogre-assets.en.md) · [04 React, Vue and mobile HUDs](docs/tutorials/04-react-vue-mobile-hud.en.md)
* [Security policy](SECURITY.md)
* [Changelog](CHANGELOG.en.md)
* [ADR 0001 · One rendering core in Rust and wgpu](docs/adr/0001-rust-wgpu-core.en.md)
* [ADR 0002 · An OGRE scene graph with a data-oriented PBR pipeline](docs/adr/0002-hybrid-ogre-api.en.md)
* [Contributing](CONTRIBUTING.en.md)

---

## License

OgreWM uses the [MIT license](LICENSE), compatible with upstream OGRE.
