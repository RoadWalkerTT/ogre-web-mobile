# OgreWM performance and package sizes (v1.0.0)

**English** · [繁體中文](BENCHMARKS.md) · [简体中文](BENCHMARKS.zh-Hans.md)　|　[Documentation](README.en.md)

These historical results cover stress tests and builds for web, iOS and Android. Measurements used `--release` on Apple Silicon macOS (`aarch64-apple-darwin`) with Rust 1.100.1, `wasm-pack` 0.15.2, Vite 6.4.6 and Android NDK 27.1.

---

## 1. Release stress tests (v0.8.0)

Run [bench_v08_stress.rs](../crates/ogre-render/examples/bench_v08_stress.rs) with `cargo run --release -p ogre-render --example bench_v08_stress`.

| Workload | Test conditions | Time | Results |
| :--- | :--- | ---: | :--- |
| **Scene graph, three LODs and batching** | 50,000 rotating nodes, 8 materials × 3 LODs | **1.357 ms/frame** | Transforms 0.500 ms, culling/LOD/batching 0.856 ms, 10,069 visible, 39,931 culled, **24** draws |
| **Independent skeletal animation** | 16 characters × 16 joints, 256 bones over 200 frames | **0.010 ms/frame** | 10 microseconds per frame for pose evaluation |
| **Particle simulation and matrix packing** | 10,000 active particles over 100 frames, one million samples | **0.061 ms/frame** | Integration 0.030 ms, `Mat4` packing 0.030 ms, one instanced draw |
| **3D ray picking** | Slab tests against 1,000 entity bounding boxes over 500 queries | **16.31 µs/query** | 486 hits in 500 queries, under 0.02 ms per pick |
| **Offscreen Metal rendering** | `640 x 360`, three cascades, four skeletons, clearcoat, double-sided materials, morphs and readback | **224.56 ms** including cold device initialization | Mean luminance `121.26`. The rendering passes and dynamic offsets completed successfully. |

### Scene graph scaling ([bench_dod.rs](../crates/ogre-render/examples/bench_dod.rs))

| Nodes and entities | Materials | World matrices (ms) | Culling and batching (ms) | CPU total per frame (ms) | Visible | Culled | Draws |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 1,000 | 4 | 0.014 ms | 0.029 ms | **0.043 ms** | 388 | 612 | **4** |
| 10,000 | 4 | 0.078 ms | 0.124 ms | **0.202 ms** | 2,317 | 7,683 | **4** |
| 50,000 | 8 | 0.392 ms | 0.595 ms | **0.987 ms** | 9,963 | 40,037 | **8** |

---

## 2. Package sizes and frame rates (v1.0.0)

| Platform and artifact | Raw | gzip | Device or simulator result |
| :--- | ---: | ---: | :--- |
| Web primary (`wasm-webgpu/ogre_wasm_bg.wasm`) | 619.2 KB | **252.0 KB** | WebGPU only, below the 400 KB budget. Playwright recorded **60 FPS**. |
| Web fallback (`wasm-webgl/ogre_wasm_bg.wasm`) | 2,049.7 KB | 791.7 KB | Loads `wgpu-core` and `naga` on demand. Playwright recorded **60 FPS** on WebGL 2. |
| Playground JS (`index.js`) | 24.8 KB | 8.1 KB | Vite 6.4.6 production build in 189 ms, including the inspector and OGRE script editor |
| iOS (`OgreMobile.xcframework`) | Dual-architecture static library | N/A | `aarch64-apple-ios` and `aarch64-apple-ios-sim`. Metal rendering passed on the iOS simulator. |
| Android multi-ABI library (`ogre-sdk-release.aar`) | 4.1 MB | N/A | `arm64-v8a` with 16 KB page alignment and `armeabi-v7a`. Vulkan rendering passed on the Android emulator. |

---

## 3. Architecture comparison

This table compares architecture only. The benchmark did not run the same scene in the other engines.

| Feature | OgreWM (Rust `wgpu` with TS, Swift and Kotlin) | OGRE 14 (C++ and Emscripten) | JS engines (Three.js and Babylon.js) |
| :--- | :--- | :--- | :--- |
| Shared core | Rust across WebGPU, WebGL 2, Metal and Vulkan | C++ with WebGL 1 or 2 in browsers | Web runtime |
| Scene memory | OGRE object API over batched arrays | Heap-allocated objects | JS object tree subject to garbage collection |
| Shader maintenance | Naga translates a single WGSL source | Separate GLSL, HLSL and Metal sources | GLSL and WGSL |
| Native mobile support | Metal via SPM on iOS and Vulkan via `.aar` on Android | GLES or Metal on iOS and GLES on Android | WebView or a separate native translation layer |
