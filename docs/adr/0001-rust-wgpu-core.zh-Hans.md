# ADR-0001：采用 Rust 与 wgpu 作为单一跨平台渲染内核

[English](0001-rust-wgpu-core.en.md) · [繁體中文](0001-rust-wgpu-core.md) · **简体中文**　|　[文档目录](../README.zh-Hans.md)

## 状态
已定案（Accepted）

## 背景与问题
本项目目标同时覆盖 Web 浏览器（面向 TypeScript 开发者）与移动设备（iOS / Android）。既有 C++ OGRE 生态存在两项限制：
1. 传统 OGRE 14.x 依赖 Emscripten + OpenGL ES / WebGL，缺乏现代 WebGPU 管线与面向数据内存架构。
2. Ogre-Next 具备现代 DOD 与 Metal / Vulkan 支持，但未将 Web / Emscripten 设为一等公民。

## 决策
采用 **Rust** 作为内核语言，并以 **`wgpu`** 作为唯一底层图形抽象层：
1. Web 目标：通过 `wasm-bindgen` 与 `wasm-pack` 输出 WebAssembly 与 TypeScript 类型，优先运行于 WebGPU，不支持时自动降级至 WebGL 2。
2. Mobile 目标：直接编译为原生静态库，于 iOS 调用 Metal，于 Android 调用 Vulkan（或 GLES 3.0 降级）。

## 后果与权衡
### 优势
1. 单一 WGSL 着色器来源，经由 `naga` 自动转译至 SPIR-V、MSL、GLSL，避免维护四套着色器代码。
2. 内存安全与无垃圾回收（GC）停顿，适合移动端 60 / 120 FPS 帧预算。

### 代价与风险
1. Web 端需承担初始 WASM 下载与实例化成本，必须严格控管 crate 依赖与激活 LTO / `wasm-opt`。
2. 贡献者需具备 Rust 与 TypeScript 跨语言调试能力。
