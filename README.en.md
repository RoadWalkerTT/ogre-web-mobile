# OgreWM (OGRE for Web & Mobile)

**English** · [繁體中文](README.md) · [简体中文](README.zh-Hans.md)　|　[Documentation](docs/README.en.md)

[![CI](https://github.com/RoadWalkerTT/ogre-web-mobile/actions/workflows/ci.yml/badge.svg)](https://github.com/RoadWalkerTT/ogre-web-mobile/actions/workflows/ci.yml)
[![Deploy Playground](https://github.com/RoadWalkerTT/ogre-web-mobile/actions/workflows/pages.yml/badge.svg)](https://roadwalkertt.github.io/ogre-web-mobile/)
[![Release](https://img.shields.io/github/v/release/RoadWalkerTT/ogre-web-mobile)](https://github.com/RoadWalkerTT/ogre-web-mobile/releases)
[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)

OgreWM is an open-source 3D renderer for the web, iOS and Android. TypeScript, Swift and Kotlin applications share a Rust core built on `wgpu`. The source tree version is `v1.3.0`.

[Hello Cube](docs/tutorials/01-hello-cube.en.md) · [TypeScript SDK](packages/sdk/README.md) · [iOS and Android](apps/mobile-shell/README.en.md) · [API reference](docs/API.en.md)

* [Try the WebGPU and WebGL 2 playground](https://roadwalkertt.github.io/ogre-web-mobile/)
* [Download release packages](https://github.com/RoadWalkerTT/ogre-web-mobile/releases)

## How it works
1. **Scene graph.** Build scenes with `OgreRoot`, `SceneManager`, `SceneNode`, `Entity`, `Camera` and `Light`. The TypeScript SDK (`@ogre-wm/sdk`) includes React and Vue adapters, a Web Worker for `OffscreenCanvas` and a WebXR controller. Swift apps can use the SPM `XCFramework` and Kotlin apps can use the multi-ABI Android `.aar`.
2. **Rendering.** The engine stores scene data in contiguous arrays with 64-bit generational handles. Frustum culling, distance-based LOD and GPU instancing reduce work per frame. The Cook–Torrance GGX pipeline supports a 4-tile shadow atlas (three directional cascades with a 15% blend region plus perspective spot-light shadows), dynamic offsets for multiple skeletons, split-sum HDR lighting with an optional HDRI skybox pass, clearcoat, unlit and double-sided materials, morph targets, optional 4× MSAA (falling back to 1× on WebGL 2), cross-platform GPU `TIMESTAMP_QUERY` pass profiling, debug lines and ACES, multi-stage Dual Kawase bloom and FXAA postprocessing.
3. **Assets.** Import glTF 2.0 with `KHR_materials_clearcoat`, `KHR_materials_unlit`, per-slot `KHR_texture_transform` (effective `TEXCOORD_0` only; nonzero UV selections are rejected), explicit vertex `TANGENT`, multiple skeletons and native texture decoding, or use hardware-compressed KTX2 textures (plus optional feature `ktx2-transcode` for Zstd supercompression). The OGRE importers support `.material`, `.mesh.xml`, binary `.mesh`, `.scene`, `.skeleton.xml`, `.skeleton`, `.particle` and `.compositor`, with a shared lexer for script formats.

---

## Repository layout

```text
ogre-web-mobile/
├── crates/
│   ├── ogre-core/        # Scene data, handles, culling, LOD, picking and PhysicsWorld
│   ├── ogre-assets/      # glTF 2.0, KTX2, OGRE lexer and asset parsers
│   ├── ogre-render/      # wgpu pipeline, cascades, skinning, IBL, clearcoat, debug lines and effects
│   ├── ogre-wasm/            # wasm-bindgen bridge for HTMLCanvasElement and OffscreenCanvas
│   ├── ogre-mobile/          # iOS Metal C ABI, Android JNI, ANativeWindow and SurfaceLifecycleState
│   └── ogre-physics-rapier/  # Standalone pure-Rust Rapier 3D plugin implementing ogre_core::PhysicsWorld
├── packages/
│   └── sdk/                  # TypeScript, procedural API, React, Vue, workers, WebXR and both WASM packages
├── examples/
│   ├── react-starter/        # Minimal React 18/19 starter template
│   ├── vue-starter/          # Minimal Vue 3 starter template
│   └── nextjs-starter/       # Minimal Next.js App Router starter template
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
2. **Rust and WASM** require Rust 1.87 or later, the `wasm32-unknown-unknown` target and `wasm-pack`.
3. **Optional mobile builds** require the following tools.
   * iOS uses macOS, Xcode and the `aarch64-apple-ios` and `aarch64-apple-ios-sim` targets.
   * Android uses JDK 17, Android NDK 27, `cargo-ndk` and the `aarch64-linux-android` and `armv7-linux-androideabi` targets.

---

## Installation

### 1. Web (`@ogre-wm/sdk`)

Build the current Web SDK from the repository root. A source tag does not guarantee a downloadable release. The older [1.0.6 archive](https://github.com/RoadWalkerTT/ogre-web-mobile/releases/download/v1.0.6/ogre-wm-sdk-1.0.6.tgz) supports the legacy API only.

```bash
npm ci
npm run pack:web
```

The command prints the exact archive name and SHA-256. Replace FILE.tgz with that name. Run the first two checks in the repository and install the verified archive in your app. Local versions include a content fingerprint. The manifest lists exports, runtime dependencies, licences, byte sizes and SHA-256 digests. Verify the archive digest against a trusted source before using an external build.

```bash
npx playwright install chromium
node scripts/verify-packed-web.mjs target/web-sdk/FILE.tgz
npm install ../ogre-web-mobile/target/web-sdk/FILE.tgz
```

### 2. Rust (`ogre-core`, `ogre-assets` and `ogre-render`)

```toml
[dependencies]
ogre-core = { git = "https://github.com/RoadWalkerTT/ogre-web-mobile", tag = "v1.3.0" }
ogre-assets = { git = "https://github.com/RoadWalkerTT/ogre-web-mobile", tag = "v1.3.0" }
ogre-render = { git = "https://github.com/RoadWalkerTT/ogre-web-mobile", tag = "v1.3.0" }
```

### 3. iOS with Swift Package Manager and Metal

Add the dependency in Xcode under `Package Dependencies` or in `Package.swift`.

```swift
dependencies: [
    .package(url: "https://github.com/RoadWalkerTT/ogre-web-mobile.git", from: "1.3.0")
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
    implementation("org.ogrewm:ogre-sdk:1.3.0")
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
./scripts/sync-version.sh 1.3.0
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
* Tutorials · [01 Hello Cube](docs/tutorials/01-hello-cube.en.md) · [02 glTF and PBR textures](docs/tutorials/02-gltf-pbr-textures.en.md) · [03 OGRE assets](docs/tutorials/03-migrating-ogre-assets.en.md) · [04 React, Vue and mobile HUDs](docs/tutorials/04-react-vue-mobile-hud.en.md) · [05 v1.3.0 Rendering, GPU profiling and Rapier physics](docs/tutorials/05-v130-rendering-profiling-physics.en.md)
* Framework starters · [React Starter](examples/react-starter/README.md) · [Vue Starter](examples/vue-starter/README.md) · [Next.js Starter](examples/nextjs-starter/README.md)
* [Security policy](SECURITY.md)
* [Changelog](CHANGELOG.en.md)
* [ADR 0001 · One rendering core in Rust and wgpu](docs/adr/0001-rust-wgpu-core.en.md)
* [ADR 0002 · An OGRE scene graph with a data-oriented PBR pipeline](docs/adr/0002-hybrid-ogre-api.en.md)
* [Contributing](CONTRIBUTING.en.md)

---

## License

OgreWM uses the [MIT license](LICENSE), compatible with upstream OGRE.
