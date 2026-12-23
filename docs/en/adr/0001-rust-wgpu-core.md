# ADR-0001: Rust and wgpu as one cross-platform rendering core

[繁體中文](../../adr/0001-rust-wgpu-core.md) · **English** · [Documentation](../README.md)

## Status

Accepted

## Context and problem

The project targets browsers (TypeScript developers) and native mobile (iOS/Android). The C++ OGRE ecosystem had two limitations considered by this decision:

1. Classic OGRE 14.x relies on Emscripten and OpenGL ES/WebGL for browsers and does not offer the planned modern WebGPU and data-oriented memory architecture.
2. Ogre-Next supports modern DOD and Metal/Vulkan, but web/Emscripten is not a first-class target of the chosen architecture.

## Decision

Use **Rust** for the core and **`wgpu`** as the sole low-level graphics abstraction:

1. Web: export WebAssembly and TypeScript types with `wasm-bindgen` and `wasm-pack`; prefer WebGPU and automatically fall back to WebGL 2 when allowed.
2. Mobile: compile native libraries for iOS Metal and Android Vulkan (with GLES 3.0 fallback).

## Consequences and trade-offs

### Benefits

1. One WGSL shader source translated through `naga` into SPIR-V, MSL and GLSL, rather than four separately maintained shader codebases.
2. Memory safety and no garbage-collection pauses in the Rust core support 60/120 FPS mobile frame budgets.

### Costs and risks

1. Web pays the initial WASM download and instantiation costs. Control dependencies and enable LTO / `wasm-opt`.
2. Contributors need cross-language debugging skills in Rust and TypeScript.
