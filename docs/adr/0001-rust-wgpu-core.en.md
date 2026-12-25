# ADR 0001 · Use Rust and wgpu for one cross-platform renderer

**English** · [繁體中文](0001-rust-wgpu-core.md) · [简体中文](0001-rust-wgpu-core.zh-Hans.md)　|　[Documentation](../README.en.md)

## Status
Accepted

## Context
OgreWM targets TypeScript applications in browsers as well as native iOS and Android apps. Two constraints shaped the choice of rendering core.
1. OGRE 14.x uses Emscripten and OpenGL ES or WebGL and lacks a modern WebGPU pipeline and data-oriented memory layout.
2. Ogre-Next supports data-oriented design, Metal and Vulkan, but its primary targets do not include browsers and Emscripten.

## Decision
Implement the core in **Rust** and use **`wgpu`** as the graphics abstraction across platforms.
1. On the web, use `wasm-bindgen` and `wasm-pack` to produce WebAssembly and TypeScript declarations. Prefer WebGPU and fall back to WebGL 2.
2. On mobile, build native libraries targeting Metal on iOS and Vulkan on Android, with GLES 3.0 as the Android fallback.

## Consequences
### Benefits
1. `naga` translates one WGSL source into SPIR-V, MSL and GLSL. Contributors maintain one set of shaders.
2. Rust provides memory safety without garbage collection pauses in the core, helping meet frame budgets at 60 and 120 FPS.

### Costs and risks
1. Browsers must download and instantiate WASM. Keep crate dependencies small and enable LTO and `wasm-opt`.
2. Contributors need to debug across the Rust and TypeScript boundary.
