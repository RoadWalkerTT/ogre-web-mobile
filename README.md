# OgreWM（OGRE for Web & Mobile）

[English](README.en.md) · **繁體中文** · [简体中文](README.zh-Hans.md)　|　[文件目錄](docs/README.md)

[![CI](https://github.com/RoadWalkerTT/ogre-web-mobile/actions/workflows/ci.yml/badge.svg)](https://github.com/RoadWalkerTT/ogre-web-mobile/actions/workflows/ci.yml)
[![Deploy Playground](https://github.com/RoadWalkerTT/ogre-web-mobile/actions/workflows/pages.yml/badge.svg)](https://roadwalkertt.github.io/ogre-web-mobile/)
[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)

OgreWM 是一個採用 Rust（`wgpu`）單一核心與 TypeScript / Swift / Kotlin 高階封裝的開源跨平台 3D 渲染引擎（原始碼版本為 `v1.3.0`）。

[第一個 3D 場景](docs/tutorials/01-hello-cube.md) · [TypeScript SDK](packages/sdk/README.zh-Hant.md) · [iOS 與 Android](apps/mobile-shell/README.md) · [API 參考](docs/API.md)

* **線上互動 WebGPU / WebGL 2 Playground**：https://roadwalkertt.github.io/ogre-web-mobile/

> **正式發佈暫緩。** 目前版本尚未提供預先建置的套件，部分舊版下載亦已下架。請從 `main` 建置。

## 運作方式

1. **對外開發介面**：沿用經典 OGRE 場景圖概念（`OgreRoot`、`SceneManager`、`SceneNode`、`Entity`、`Camera`、`Light`），面向 Web 開發者提供型別安全的 TypeScript SDK（`@ogre-wm/sdk`，內含 React / Vue 元件封裝、`OffscreenCanvas` Web Worker 與 WebXR 控制器），並向行動端提供原生 Swift（本機建置的 `XCFramework`）與 Kotlin（多 ABI Android `.aar`）。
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

* 安裝 Git、Bash，並使用 `rustup` 安裝 Rust。CI 使用 Rust 1.100.1。
* Web SDK 需要 Node.js 與 npm（CI 使用 Node.js 24）、Python 3、`tar` 及 `wasm-pack` 0.15.2。
* iOS 需要 macOS 和 Xcode。Android 需要 JDK 17、Android SDK Platform 36 及 NDK 27。將 `ANDROID_HOME` 和 `ANDROID_NDK_HOME` 分別設為 SDK 和 NDK 目錄。

---

## 安裝方式（Web / Rust / iOS / Android）

在舊工作目錄以外的新目錄複製 `main`，不要合併舊分支。請在新儲存庫的根目錄執行建置指令。

```bash
git clone --single-branch --branch main --no-tags https://github.com/RoadWalkerTT/ogre-web-mobile.git ogre-web-mobile-clean
cd ogre-web-mobile-clean
```

### 1. Web（`@ogre-wm/sdk`）

```bash
rustup target add wasm32-unknown-unknown
npm ci
npm run pack:web
```

將下方的 `FILE.tgz` 換成 `pack:web` 顯示的完整檔名。本機版本包含內容指紋。若要傳送套件，請保留指令顯示的 SHA-256 供核對。在儲存庫根目錄執行下列指令，以 Chromium 驗證封裝後的 SDK。

```bash
npx playwright install chromium
node scripts/verify-packed-web.mjs target/web-sdk/FILE.tgz
```

切換到與 `ogre-web-mobile-clean` 同層的**應用程式目錄**，安裝已驗證的套件。若目錄結構不同，請調整相對路徑。

```bash
npm install ../ogre-web-mobile-clean/target/web-sdk/FILE.tgz
```

### 2. Rust

若專案與 `ogre-web-mobile-clean` 同層，可在專案的 `Cargo.toml` 加入本機依賴。請以該清單檔所在的目錄為基準調整路徑。

```toml
[dependencies]
ogre-core = { path = "../ogre-web-mobile-clean/crates/ogre-core" }
ogre-assets = { path = "../ogre-web-mobile-clean/crates/ogre-assets" }
ogre-render = { path = "../ogre-web-mobile-clean/crates/ogre-render" }
```

### 3. iOS（Metal）

SwiftPM 清單指向尚未發佈的 ZIP。請在本機建置靜態框架，支援 arm64 裝置及 Apple 晶片的模擬器。

```bash
./scripts/build-ios.sh
```

在 Xcode 連結 `apps/mobile-shell/ios/build/OgreMobile.xcframework`，選擇 **Do Not Embed**。參考 [iOS 範例](apps/mobile-shell/README.md) 加入 `OgreMetalView.swift` 並設定橋接標頭檔。

### 4. Android（Vulkan 與 GLES）

使用 Gradle Wrapper 在本機建置支援 `arm64-v8a` 及 `armeabi-v7a` 的 AAR，無須從 Maven 下載 OgreWM。

```bash
./scripts/build-android.sh
(cd apps/mobile-shell/android && ./gradlew :ogre-sdk:assembleRelease)
```

將 `apps/mobile-shell/android/ogre-sdk/build/outputs/aar/ogre-sdk-release.aar` 複製到應用程式模組的 `libs/` 目錄，在該模組的 `build.gradle.kts` 加入本機依賴。

```kotlin
dependencies {
    implementation(files("libs/ogre-sdk-release.aar"))
}
```

---

## 從原始碼建置與驗證

### 1. 驗證 Rust 核心、GPU 離屏像素回歸與壓力基準

```bash
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets --all-features -- -D warnings
RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps
cargo test --locked --workspace --all-features -- --test-threads=1
cargo run --release -p ogre-render --example bench_v08_stress
```

### 2. 編譯雙 WASM 套件、驗證 TypeScript SDK 並啟動 Web Playground

```bash
rustup target add wasm32-unknown-unknown
./scripts/build-wasm.sh
npm ci
npm run typecheck
npm run test:ts
npm run dev:web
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
