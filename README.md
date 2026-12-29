# OgreWM（OGRE for Web & Mobile）

[English](README.en.md) · **繁體中文** · [简体中文](README.zh-Hans.md)　|　[文件目錄](docs/README.md)

[![CI](https://github.com/RoadWalkerTT/ogre-web-mobile/actions/workflows/ci.yml/badge.svg)](https://github.com/RoadWalkerTT/ogre-web-mobile/actions/workflows/ci.yml)
[![Deploy Playground](https://github.com/RoadWalkerTT/ogre-web-mobile/actions/workflows/pages.yml/badge.svg)](https://roadwalkertt.github.io/ogre-web-mobile/)
[![Release](https://img.shields.io/github/v/release/RoadWalkerTT/ogre-web-mobile)](https://github.com/RoadWalkerTT/ogre-web-mobile/releases)
[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)

OgreWM 是一個採用 Rust（`wgpu`）單一核心與 TypeScript / Swift / Kotlin 高階封裝的開源跨平台 3D 渲染引擎（原始碼版本為 `v1.3.0`）。

[第一個 3D 場景](docs/tutorials/01-hello-cube.md) · [TypeScript SDK](packages/sdk/README.zh-Hant.md) · [iOS 與 Android](apps/mobile-shell/README.md) · [API 參考](docs/API.md)

* **線上互動 WebGPU / WebGL 2 Playground**：https://roadwalkertt.github.io/ogre-web-mobile/
* **跨平台正式發行版資產**：https://github.com/RoadWalkerTT/ogre-web-mobile/releases

## 運作方式

1. **對外開發介面**：沿用經典 OGRE 場景圖概念（`OgreRoot`、`SceneManager`、`SceneNode`、`Entity`、`Camera`、`Light`），面向 Web 開發者提供型別安全的 TypeScript SDK（`@ogre-wm/sdk`，內含 React / Vue 元件封裝、`OffscreenCanvas` Web Worker 與 WebXR 控制器），並向行動端提供原生 Swift（SPM `XCFramework`）與 Kotlin（多 ABI Android `.aar`）。
2. **內部現代渲染管線**：借鏡 Ogre-Next 的資料導向設計（DOD，SoA 連續記憶體排版、64-bit 世代 Handle、視錐裁剪、距離 LOD 與 GPU Instancing）與 Cook-Torrance GGX PBR 管線，支援 4 分區陰影圖集（3 級聯方向光 CSM + 聚光燈透視陰影）、動態偏移多骨架 GPU 蒙皮、Split-Sum HDRI IBL + HDRI Skybox、Clearcoat / Unlit / Double-Sided / Morph Targets、可選 MSAA 4x（WebGL 2 自動降級 1x）、GPU 除錯線框疊層、跨平台 GPU `TIMESTAMP_QUERY` 耗時剖析與 Compositor 後處理（ACES / Dual Kawase Bloom / FXAA）。
3. **資產相容策略**：以 glTF 2.0（含 `KHR_materials_clearcoat`、`KHR_materials_unlit`、四槽位 `KHR_texture_transform`（有效座標集僅限 `TEXCOORD_0`，其他 UV 座標選擇會明確拒絕）、顯式頂點 `TANGENT`、多骨架動畫與零 WASM 解碼膨脹之平台原生貼圖橋接）與 KTX2 硬體壓縮紋理（另附可選 Feature `ktx2-transcode` 支援 Zstd 超壓縮）為一等公民，並透過統一大括號詞法器深度相容經典 OGRE `.material`、`.mesh.xml`、二進位 `.mesh`、`.scene`、`.skeleton.xml` / `.skeleton`、`.particle` 與 `.compositor`。

---

## 目錄結構

```text
ogre-web-mobile/
├── crates/
│   ├── ogre-core/        # DOD SoA 場景圖、世代 Handle、視錐裁剪、距離 LOD、射線拾取與解耦 PhysicsWorld
│   ├── ogre-assets/      # glTF 2.0、KTX2、OGRE 統一詞法器與 .material/.mesh/.scene/.skeleton/.particle/.compositor
│   ├── ogre-render/      # 統一 wgpu 渲染管線（3-CSM、多骨架蒙皮、Split-Sum IBL、Clearcoat、Debug LineList、Compositor）
│   ├── ogre-wasm/            # wasm-bindgen 橋接層（支援 HTMLCanvasElement 與 Worker OffscreenCanvas 雙包輸出）
│   ├── ogre-mobile/          # iOS Metal C-ABI 與 Android JNI / ANativeWindow 橋接層 + SurfaceLifecycleState
│   └── ogre-physics-rapier/  # 獨立純 Rust Rapier 3D 物理外掛（實作 ogre_core::PhysicsWorld）
├── packages/
│   └── sdk/                  # @ogre-wm/sdk（TS SDK、Procedural、React/Vue 封裝、Worker、WebXR、雙 WASM 套件）
├── examples/
│   ├── react-starter/        # React 18/19 最小啟動樣板
│   ├── vue-starter/          # Vue 3 最小啟動樣板
│   └── nextjs-starter/       # Next.js App Router 最小啟動樣板
├── apps/
│   ├── web-demo/         # Vite + WebGPU/WebGL 2 互動 Playground & Scene Inspector
│   └── mobile-shell/     # iOS SwiftUI App（Metal）與 Android :ogre-sdk / :app（Vulkan / GLES）
├── docs/
│   ├── ARCHITECTURE.md          # 完整技術架構設計書
│   ├── API.md                   # Web / Rust / Mobile 公開介面參考手冊
│   ├── BENCHMARKS.md            # Release 壓力基準與跨平台產物體積報告
│   ├── MIGRATION_FROM_OGRE.md   # Classic OGRE / Ogre-Next 遷移指南
│   ├── ROADMAP.md               # 里程碑交付與驗證紀錄
│   └── adr/                     # 架構決策紀錄（ADR）
└── scripts/              # WASM、iOS、Android、Web E2E 與版本同步腳本
```

---

## 系統需求

1. **Web / TypeScript 開發**：Node.js 20 以上（npm workspaces）。
2. **Rust 核心與 WASM 編譯**：Rust 1.87 以上、`wasm32-unknown-unknown` target 與 `wasm-pack`。
3. **行動端建置（選用）**：
   * iOS：macOS + Xcode + `aarch64-apple-ios` / `aarch64-apple-ios-sim` target。
   * Android：JDK 17 + Android NDK 27 + `cargo-ndk` + `aarch64-linux-android` / `armv7-linux-androideabi` target。

---

## 安裝方式（Web / Rust / iOS / Android）

### 1. Web（`@ogre-wm/sdk`）

在儲存庫根目錄建置目前的 Web SDK。原始碼標籤不保證有可下載的套件。舊版 [1.0.6 套件](https://github.com/RoadWalkerTT/ogre-web-mobile/releases/download/v1.0.6/ogre-wm-sdk-1.0.6.tgz) 僅支援舊 API。

```bash
npm ci
npm run pack:web
```

指令會列出套件檔名及 SHA-256。以該檔名替換 FILE.tgz，在儲存庫執行前兩項檢查，再於應用程式中安裝已驗證的套件。本機版本包含內容指紋。清單列出匯出入口、執行期依賴、授權、大小及 SHA-256。使用外部套件前，請與可信來源核對整個檔案的雜湊值。

```bash
npx playwright install chromium
node scripts/verify-packed-web.mjs target/web-sdk/FILE.tgz
npm install ../ogre-web-mobile/target/web-sdk/FILE.tgz
```

### 2. Rust 核心（`ogre-core` / `ogre-assets` / `ogre-render`）

```toml
[dependencies]
ogre-core = { git = "https://github.com/RoadWalkerTT/ogre-web-mobile", tag = "v1.3.0" }
ogre-assets = { git = "https://github.com/RoadWalkerTT/ogre-web-mobile", tag = "v1.3.0" }
ogre-render = { git = "https://github.com/RoadWalkerTT/ogre-web-mobile", tag = "v1.3.0" }
```

### 3. iOS（Swift Package Manager，支援 Metal）

於 Xcode `Package Dependencies` 或 `Package.swift` 加入：

```swift
dependencies: [
    .package(url: "https://github.com/RoadWalkerTT/ogre-web-mobile.git", from: "1.3.0")
]
```

> `Package.swift` 透過遠端 `.binaryTarget(url:checksum:)` 自動下載已驗證之 `OgreMobile.xcframework.zip`，無須於本機建置 Rust 工具鏈。

### 4. Android（Gradle Maven / 多 ABI `.aar`，支援 Vulkan 與 GLES 降級）

可從 GitHub Release 直接下載 `ogre-sdk-release.aar`（內含 16 KB 分頁對齊 `arm64-v8a` 與 `armeabi-v7a`），或透過 GitHub Packages Maven Registry 引用：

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

> 自動化公網同步說明：[release.yml](.github/workflows/release.yml) 每次推送 `v*.*.*` Tag 會自動發佈 GitHub Release 資產與 Android GitHub Packages；於倉庫 Secrets 補齊 `NPM_TOKEN` 與 `CARGO_REGISTRY_TOKEN` 後，將同步自動發佈至 npmjs 與 crates.io。

---

## 從原始碼建置與驗證

### 1. 驗證 Rust 核心、GPU 離屏像素回歸與壓力基準

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps
cargo test --workspace --all-features
cargo run --release -p ogre-render --example bench_v08_stress
```

### 2. 編譯雙 WASM 套件、驗證 TypeScript SDK 並啟動 Web Playground

```bash
./scripts/build-wasm.sh
npm install
npm run typecheck
npm run test:ts
npm run dev:web
```

### 3. 建置行動端原生函式庫與跨平台版本同步

```bash
./scripts/build-ios.sh
./scripts/package-ios-xcframework.sh
./scripts/build-android.sh
./scripts/sync-version.sh 1.3.0
```

---

## 架構文件索引

* [TypeScript SDK 與 3D 沙圈](packages/sdk/README.zh-Hant.md)
* [行動端原生範例](apps/mobile-shell/README.md)
* [系統架構設計書](docs/ARCHITECTURE.md)
* [API 參考手冊](docs/API.md)
* [從 OGRE 1.x / Ogre-Next 遷移指南](docs/MIGRATION_FROM_OGRE.md)
* [效能與產物體積基準報告](docs/BENCHMARKS.md)
* [專案 Roadmap 與執行計畫](docs/ROADMAP.md)
* 教學文件：[01 Hello Cube](docs/tutorials/01-hello-cube.md) / [02 glTF PBR 貼圖](docs/tutorials/02-gltf-pbr-textures.md) / [03 遷移 OGRE 資產](docs/tutorials/03-migrating-ogre-assets.md) / [04 React / Vue 與行動端 HUD](docs/tutorials/04-react-vue-mobile-hud.md) / [05 v1.3.0 進階渲染、GPU 剖析與 Rapier 物理](docs/tutorials/05-v130-rendering-profiling-physics.md)
* 框架啟動樣板：[React Starter](examples/react-starter/README.md) / [Vue Starter](examples/vue-starter/README.md) / [Next.js Starter](examples/nextjs-starter/README.md)
* [安全性政策（SECURITY）](SECURITY.zh-Hant.md)
* [變更紀錄（CHANGELOG）](CHANGELOG.md)
* [ADR-0001：採用 Rust 與 wgpu 作為單一跨平台渲染核心](docs/adr/0001-rust-wgpu-core.md)
* [ADR-0002：對外經典 OGRE 場景圖 API 與內部 DOD PBR 管線分離](docs/adr/0002-hybrid-ogre-api.md)
* [貢獻指南](CONTRIBUTING.md)

---

## 授權條款

本專案採用 [MIT License](LICENSE)，與上游 OGRE 授權相容。
