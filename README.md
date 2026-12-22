# OgreWM（OGRE for Web & Mobile）

OgreWM 是一個採用 Rust（`wgpu`）核心與 TypeScript 高階封裝的開源跨平台 3D 渲染引擎。

專案採取混合架構定位：
1. **對外開發介面**：沿用經典 OGRE 場景圖概念（`SceneManager`、`SceneNode`、`Entity`、`Camera`、`Light`），並面向 Web 開發者提供型別安全的 TypeScript SDK（`@ogre-wm/sdk`）。
2. **內部渲染管線**：借鏡 Ogre-Next 的資料導向設計（DOD，SoA 連續記憶體排版）與 PBR（Metallic-Roughness）管線，透過 `wgpu` 統一支援 WebGPU、WebGL 2（降級）、iOS Metal 與 Android Vulkan。
3. **資產相容策略**：以 glTF 2.0 作為一等公民資產格式，同時提供經典 OGRE `.material` 腳本解析與 PBR 轉譯能力。

---

## 目錄結構

```text
ogre-web-mobile/
├── crates/
│   ├── ogre-core/        # DOD 場景圖核心（Handle、Transform SoA、SceneManager、Camera、Light）
│   ├── ogre-assets/      # glTF 2.0 載入器與 OGRE .material 腳本解析轉譯器
│   ├── ogre-render/      # wgpu 渲染後端、DrawList 提取與 WGSL PBR 著色器
│   ├── ogre-wasm/        # wasm-bindgen 橋接層（輸出 WebAssembly 與 TypeScript 宣告）
│   └── ogre-mobile/      # iOS Metal / Android Vulkan 原生 Surface 橋接層（C-ABI）
├── packages/
│   └── sdk/              # @ogre-wm/sdk：經典 OGRE 風格 TypeScript SDK
├── apps/
│   ├── web-demo/         # Vite + Canvas Web 最小可行範例
│   └── mobile-shell/     # iOS（Swift）與 Android（Kotlin）原生掛載範本
├── docs/
│   ├── ARCHITECTURE.md   # 完整技術架構設計書
│   └── adr/              # 架構決策紀錄（ADR）
└── scripts/              # WASM、iOS XCFramework 與 Android JNI 建置腳本
```

---

## 系統需求

1. **Web / TypeScript 開發**：Node.js 20 以上（可使用 npm workspaces 或 pnpm）。
2. **Rust 核心與 WASM 編譯**：Rust 1.82 以上、`wasm32-unknown-unknown` target 與 `wasm-pack`。
3. **行動端建置（選用）**：
   * iOS：macOS + Xcode + `aarch64-apple-ios` / `aarch64-apple-ios-sim` target。
   * Android：Android NDK + `cargo-ndk` + `aarch64-linux-android` target。

---

## 快速開始

### 1. 安裝相依套件與驗證 TypeScript 專案

```bash
npm install
npm run typecheck
npm run test:ts
```

### 2. 驗證 Rust 核心與單元測試

```bash
cargo test --workspace
cargo clippy --workspace --all-targets
```

### 3. 編譯 WebAssembly 並啟動 Web Demo

```bash
./scripts/build-wasm.sh
npm run dev:web
```

---

## 架構文件索引

* [系統架構設計書](docs/ARCHITECTURE.md)
* [專案 Roadmap 與執行計畫](docs/ROADMAP.md)
* [API 參考手冊](docs/API.md)
* [效能與產物體積基準報告](docs/BENCHMARKS.md)
* 教學文件：[01 Hello Cube](docs/tutorials/01-hello-cube.md) / [02 glTF PBR 貼圖](docs/tutorials/02-gltf-pbr-textures.md) / [03 遷移 OGRE 資產](docs/tutorials/03-migrating-ogre-assets.md)
* [變更紀錄（CHANGELOG）](CHANGELOG.md)
* [ADR-0001：採用 Rust 與 wgpu 作為單一跨平台渲染核心](docs/adr/0001-rust-wgpu-core.md)
* [ADR-0002：對外經典 OGRE 場景圖 API 與內部 DOD PBR 管線分離](docs/adr/0002-hybrid-ogre-api.md)
* [貢獻指南](CONTRIBUTING.md)

---

## 授權條款

本專案採用 [MIT License](LICENSE)，與上游 OGRE 授權相容。
