# ADR-0001：採用 Rust 與 wgpu 作為單一跨平台渲染核心

[English](0001-rust-wgpu-core.en.md) · **繁體中文** · [简体中文](0001-rust-wgpu-core.zh-Hans.md)　|　[文件目錄](../README.md)

## 狀態
已定案（Accepted）

## 背景與問題
本專案目標同時覆蓋 Web 瀏覽器（面向 TypeScript 開發者）與行動裝置（iOS / Android）。既有 C++ OGRE 生態存在兩項限制：
1. 傳統 OGRE 14.x 依賴 Emscripten + OpenGL ES / WebGL，缺乏現代 WebGPU 管線與資料導向記憶體架構。
2. Ogre-Next 具備現代 DOD 與 Metal / Vulkan 支援，但未將 Web / Emscripten 設為一等公民。

## 決策
採用 **Rust** 作為核心語言，並以 **`wgpu`** 作為唯一底層圖形抽象層：
1. Web 目標：透過 `wasm-bindgen` 與 `wasm-pack` 輸出 WebAssembly 與 TypeScript 型別，優先執行於 WebGPU，不支援時自動降級至 WebGL 2。
2. Mobile 目標：直接編譯為原生靜態函式庫，於 iOS 呼叫 Metal，於 Android 呼叫 Vulkan（或 GLES 3.0 降級）。

## 後果與權衡
### 優勢
1. 單一 WGSL 著色器來源，經由 `naga` 自動轉譯至 SPIR-V、MSL、GLSL，避免維護四套著色器程式碼。
2. 記憶體安全與無垃圾回收（GC）停頓，適合行動端 60 / 120 FPS 幀預算。

### 代價與風險
1. Web 端需承擔初始 WASM 下載與實例化成本，必須嚴格控管 crate 依賴與啟用 LTO / `wasm-opt`。
2. 貢獻者需具備 Rust 與 TypeScript 跨語言除錯能力。
