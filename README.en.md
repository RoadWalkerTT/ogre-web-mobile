# OgreWM (OGRE for Web & Mobile)

**English** · [繁體中文](README.md) · [简体中文](README.zh-Hans.md)　|　[Documentation](docs/README.en.md)

[![CI](https://github.com/RoadWalkerTT/ogre-web-mobile/actions/workflows/ci.yml/badge.svg)](https://github.com/RoadWalkerTT/ogre-web-mobile/actions/workflows/ci.yml)
[![Deploy Playground](https://github.com/RoadWalkerTT/ogre-web-mobile/actions/workflows/pages.yml/badge.svg)](https://roadwalkertt.github.io/ogre-web-mobile/)
[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)

OgreWM is an open-source 3D renderer for the web, iOS and Android. TypeScript, Swift and Kotlin applications share a Rust core built on `wgpu`. The source tree version is `v1.3.0`.

[Hello Cube](docs/tutorials/01-hello-cube.en.md) · [TypeScript SDK](packages/sdk/README.md) · [iOS and Android](apps/mobile-shell/README.en.md) · [API reference](docs/API.en.md)

* [Try the WebGPU and WebGL 2 playground](https://roadwalkertt.github.io/ogre-web-mobile/)

> **Releases are paused.** Build from `main` while the current prebuilt packages are unavailable. Some older downloads have been withdrawn.

## How it works
1. **Scene graph.** Build scenes with `OgreRoot`, `SceneManager`, `SceneNode`, `Entity`, `Camera` and `Light`. The TypeScript SDK (`@ogre-wm/sdk`) includes React and Vue adapters, a Web Worker for `OffscreenCanvas` and a WebXR controller. Swift apps can use the local `XCFramework` and Kotlin apps can use the multi-ABI Android `.aar`.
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

* Install Git, Bash and Rust with `rustup`. CI uses Rust 1.100.1.
* For the Web SDK, install Node.js with npm (CI uses Node.js 24), Python 3, `tar` and `wasm-pack` 0.15.2.
* For iOS, use macOS and Xcode. For Android, use JDK 17, Android SDK Platform 36 and NDK 27. Set `ANDROID_HOME` and `ANDROID_NDK_HOME` to your SDK and NDK directories.

---

## Installation

Clone `main` into a new directory outside any previous checkout. Keep old branches separate. Run the build commands from the new repository root.

```bash
git clone --single-branch --branch main --no-tags https://github.com/RoadWalkerTT/ogre-web-mobile.git ogre-web-mobile-clean
cd ogre-web-mobile-clean
```

### 1. Web (`@ogre-wm/sdk`)

```bash
rustup target add wasm32-unknown-unknown
npm ci
npm run pack:web
```

Replace `FILE.tgz` below with the exact filename printed by `pack:web`. The local version includes a content fingerprint. Keep the printed SHA-256 for comparison if you transfer the archive. From the repository root, verify the packaged SDK in Chromium.

```bash
npx playwright install chromium
node scripts/verify-packed-web.mjs target/web-sdk/FILE.tgz
```

From your **application directory** alongside `ogre-web-mobile-clean`, install the verified archive. Adjust the relative path for other layouts.

```bash
npm install ../ogre-web-mobile-clean/target/web-sdk/FILE.tgz
```

### 2. Rust

For a sibling project, add local dependencies to its `Cargo.toml`. Adjust each path relative to that manifest.

```toml
[dependencies]
ogre-core = { path = "../ogre-web-mobile-clean/crates/ogre-core" }
ogre-assets = { path = "../ogre-web-mobile-clean/crates/ogre-assets" }
ogre-render = { path = "../ogre-web-mobile-clean/crates/ogre-render" }
```

### 3. iOS (Metal)

The SwiftPM manifest points to an unpublished ZIP. Build the static framework locally for arm64 devices and Apple silicon simulators.

```bash
./scripts/build-ios.sh
```

Link `apps/mobile-shell/ios/build/OgreMobile.xcframework` in Xcode with **Do Not Embed**. Add `OgreMetalView.swift` and configure the bridging header as shown in the [iOS example](apps/mobile-shell/README.en.md).

### 4. Android (Vulkan and GLES)

Build the local AAR for `arm64-v8a` and `armeabi-v7a`. This step uses the Gradle wrapper and requires no OgreWM Maven download.

```bash
./scripts/build-android.sh
(cd apps/mobile-shell/android && ./gradlew :ogre-sdk:assembleRelease)
```

Copy `apps/mobile-shell/android/ogre-sdk/build/outputs/aar/ogre-sdk-release.aar` into your app module’s `libs/` directory. In that module’s `build.gradle.kts`, add the local dependency.

```kotlin
dependencies {
    implementation(files("libs/ogre-sdk-release.aar"))
}
```

---

## Build and test from source

### 1. Check Rust, run offscreen GPU pixel tests and benchmark the renderer

```bash
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets --all-features -- -D warnings
RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps
cargo test --locked --workspace --all-features -- --test-threads=1
cargo run --release -p ogre-render --example bench_v08_stress
```

### 2. Build both WASM packages, check TypeScript and start the playground

```bash
rustup target add wasm32-unknown-unknown
./scripts/build-wasm.sh
npm ci
npm run typecheck
npm run test:ts
npm run dev:web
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
