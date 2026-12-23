# OgreWM performance and artifact-size benchmarks (v1.0.0)

[繁體中文](../BENCHMARKS.md) · **English** · [Documentation](README.md)

These are historical release-mode measurements from macOS Apple Silicon (`aarch64-apple-darwin`, Rust 1.100.1, `wasm-pack` 0.15.2, Vite 6.4.6, Android NDK 27.1), not new measurements for the current release or guarantees across devices.

## 1. v0.8.0 combined stress benchmark (Release)

Benchmark: [bench_v08_stress.rs](../../crates/ogre-render/examples/bench_v08_stress.rs), run with `cargo run --release -p ogre-render --example bench_v08_stress`.

| Test | Workload | Measured time | Throughput/status |
| :--- | :--- | ---: | :--- |
| **DOD graph + 3-level distance LOD + batching** | 50,000 rotating nodes, 8 materials × 3 LOD levels | **1.357 ms/frame** | Transform 0.500 ms + culling/LOD/batching 0.856 ms; 10,069 visible, 39,931 culled, **24** draw calls |
| **Independent skeleton animation** | 16 characters × 16 joints, 256 total joints; 200-frame average | **0.010 ms/frame** | 10 microseconds per frame |
| **DOD particles and instance matrix packing** | 10,000 active particles, 100-frame average, one million samples | **0.061 ms/frame** | Physics integration 0.030 ms + `Mat4` packing 0.030 ms, one instanced draw call |
| **3D ray picking** | 1,000 scene entity AABB slab intersections, 500 queries | **16.31 µs/query** | 486/500 hits, less than 0.02 ms per query |
| **Metal offscreen full pipeline** | `640 x 360`, 3-CSM + 4 independent skeletons + clearcoat + double-sided + morph + readback | **224.56 ms** (cold start including device initialization) | Mean brightness `121.26`; validated multi-pass shaders and dynamic offsets |

### Reference: pure DOD node scaling ([bench_dod.rs](../../crates/ogre-render/examples/bench_dod.rs))

| Total nodes/entities | Materials | World matrix update (ms) | Culling + batching (ms) | CPU total/frame (ms) | Visible | Culled | Draw calls |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 1,000 | 4 | 0.014 | 0.029 | **0.043** | 388 | 612 | **4** |
| 10,000 | 4 | 0.078 | 0.124 | **0.202** | 2,317 | 7,683 | **4** |
| 50,000 | 8 | 0.392 | 0.595 | **0.987** | 9,963 | 40,037 | **8** |

## 2. Cross-platform artifact sizes and frame rates (v1.0.0)

| Platform/artifact | Uncompressed | Gzip | Hardware/simulator measurement notes |
| :--- | ---: | ---: | :--- |
| Web main bundle (`wasm-webgpu/ogre_wasm_bg.wasm`) | 619.2 KB | **252.0 KB** | Slim WebGPU-only, below 400 KB budget; Playwright WebGPU **60 FPS** |
| Web fallback (`wasm-webgl/ogre_wasm_bg.wasm`) | 2,049.7 KB | 791.7 KB | Includes `wgpu-core` and `naga`; loaded on demand; Playwright WebGL 2 **60 FPS** |
| Web playground app JS (`index.js`) | 24.8 KB | 8.1 KB | Vite 6.4.6 production build (189 ms), live inspector and OGRE script editor |
| Native iOS (`OgreMobile.xcframework`) | Dual-target static libraries | N/A | `aarch64-apple-ios` and `aarch64-apple-ios-sim`; iOS simulator Metal rendering passed |
| Android multi-ABI (`ogre-sdk-release.aar`) | 4.1 MB | N/A | `arm64-v8a` (16 KB page alignment) and `armeabi-v7a`; Android emulator Vulkan rendering passed |

## 3. Architectural comparison

This table compares architecture, not a measured head-to-head benchmark against third-party engines.

| Category | OgreWM (Rust `wgpu` + TS/Swift/Kotlin) | Classic OGRE 14 (C++ Emscripten) | Native JS engines (Three.js/Babylon.js) |
| :--- | :--- | :--- | :--- |
| Shared cross-platform core | One Rust core across WebGPU, WebGL 2, Metal and Vulkan | One C++ core, web limited to WebGL 1/2 | Browser runtime |
| Scene/memory model | Classic OGRE OOP API, internal SoA DOD batching | Traditional heap objects | JS object trees subject to GC pauses |
| Shader maintenance | One WGSL source translated by Naga | GLSL/HLSL/Metal sources | GLSL/WGSL sources |
| Native mobile | Metal (iOS SPM), Vulkan (Android AAR) | iOS GLES/Metal, Android GLES | Requires WebView or separate native translation layer |
