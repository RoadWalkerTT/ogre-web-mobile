# OgreWM（OGRE for Web & Mobile）

[English](README.en.md) · [繁體中文](README.md) · **简体中文**　|　[文档目录](docs/README.zh-Hans.md)

[![CI](https://github.com/RoadWalkerTT/ogre-web-mobile/actions/workflows/ci.yml/badge.svg)](https://github.com/RoadWalkerTT/ogre-web-mobile/actions/workflows/ci.yml)
[![Deploy Playground](https://github.com/RoadWalkerTT/ogre-web-mobile/actions/workflows/pages.yml/badge.svg)](https://roadwalkertt.github.io/ogre-web-mobile/)
[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)

OgreWM 是一个采用 Rust（`wgpu`）单一内核与 TypeScript / Swift / Kotlin 高级封装的开源跨平台 3D 渲染引擎（源码版本为 `v1.3.0`）。

[第一个 3D 场景](docs/tutorials/01-hello-cube.zh-Hans.md) · [TypeScript SDK](packages/sdk/README.zh-Hans.md) · [iOS 与 Android](apps/mobile-shell/README.zh-Hans.md) · [API 参考](docs/API.zh-Hans.md)

* **在线交互 WebGPU / WebGL 2 Playground**：https://roadwalkertt.github.io/ogre-web-mobile/

> **正式发布暂缓。** 当前版本尚未提供预构建的软件包，部分旧版下载也已下架。请从 `main` 构建。

## 工作原理

1. **对外开发接口**：沿用经典 OGRE 场景图概念（`OgreRoot`、`SceneManager`、`SceneNode`、`Entity`、`Camera`、`Light`），面向 Web 开发者提供类型安全的 TypeScript SDK（`@ogre-wm/sdk`，内含 React / Vue 组件封装、`OffscreenCanvas` Web Worker 与 WebXR 控制器），并向移动端提供原生 Swift（本地构建的 `XCFramework`）与 Kotlin（多 ABI Android `.aar`）。
2. **内部现代渲染管线**：借鉴 Ogre-Next 的面向数据设计（DOD，SoA 连续内存布局、64-bit 世代 Handle、视锥裁剪、距离 LOD 与 GPU Instancing）与 Cook-Torrance GGX PBR 管线，支持 4 分区阴影图集（3 级联方向光 CSM + 聚光灯透视阴影）、动态偏移多骨架 GPU 蒙皮、Split-Sum HDRI IBL + HDRI Skybox、Clearcoat / Unlit / Double-Sided / Morph Targets、可选 MSAA 4x（WebGL 2 自动降级 1x）、GPU 调试线框叠加层、跨平台 GPU `TIMESTAMP_QUERY` 耗时剖析与 Compositor 后处理（ACES / Dual Kawase Bloom / FXAA）。
3. **资产兼容策略**：以 glTF 2.0（含 `KHR_materials_clearcoat`、`KHR_materials_unlit`、四槽位 `KHR_texture_transform`（有效坐标集仅限 `TEXCOORD_0`，其他 UV 坐标选择会明确拒绝）、显式顶点 `TANGENT`、多骨架动画与零 WASM 解码膨胀之平台原生贴图桥接）与 KTX2 硬件压缩纹理（另附可选 Feature `ktx2-transcode` 支持 Zstd 超压缩）为一等公民，并通过统一大括号词法器深度兼容经典 OGRE `.material`、`.mesh.xml`、二进制 `.mesh`、`.scene`、`.skeleton.xml` / `.skeleton`、`.particle` 与 `.compositor`。

---

## 目录结构

```text
ogre-web-mobile/
├── crates/
│   ├── ogre-core/        # DOD SoA 场景图、世代 Handle、视锥裁剪、距离 LOD、射线拾取与解耦 PhysicsWorld
│   ├── ogre-assets/      # glTF 2.0、KTX2、OGRE 统一词法器与 .material/.mesh/.scene/.skeleton/.particle/.compositor
│   ├── ogre-render/      # 统一 wgpu 渲染管线（3-CSM、多骨架蒙皮、Split-Sum IBL、Clearcoat、Debug LineList、Compositor）
│   ├── ogre-wasm/            # wasm-bindgen 桥接层（支持 HTMLCanvasElement 与 Worker OffscreenCanvas 双包输出）
│   ├── ogre-mobile/          # iOS Metal C-ABI 与 Android JNI / ANativeWindow 桥接层 + SurfaceLifecycleState
│   └── ogre-physics-rapier/  # 独立纯 Rust Rapier 3D 物理插件（实现 ogre_core::PhysicsWorld）
├── packages/
│   └── sdk/                  # @ogre-wm/sdk（TS SDK、Procedural、React/Vue 封装、Worker、WebXR、双 WASM 包）
├── examples/
│   ├── react-starter/        # React 18/19 最小启动样板
│   ├── vue-starter/          # Vue 3 最小启动样板
│   └── nextjs-starter/       # Next.js App Router 最小启动样板
├── apps/
│   ├── web-demo/         # Vite + WebGPU/WebGL 2 交互 Playground & Scene Inspector
│   └── mobile-shell/     # iOS SwiftUI App（Metal）与 Android :ogre-sdk / :app（Vulkan / GLES）
├── docs/
│   ├── ARCHITECTURE.md          # 完整技术架构设计书
│   ├── API.md                   # Web / Rust / Mobile 公开接口参考手册
│   ├── BENCHMARKS.md            # Release 压力基准与跨平台产物体积报告
│   ├── MIGRATION_FROM_OGRE.md   # Classic OGRE / Ogre-Next 迁移指南
│   ├── ROADMAP.md               # 里程碑交付与验证记录
│   └── adr/                     # 架构决策记录（ADR）
└── scripts/              # WASM、iOS、Android、Web E2E 与版本同步脚本
```

---

## 系统需求

* 安装 Git、Bash，并使用 `rustup` 安装 Rust。CI 使用 Rust 1.100.1。
* Web SDK 需要 Node.js 和 npm（CI 使用 Node.js 24）、Python 3、`tar` 及 `wasm-pack` 0.15.2。
* iOS 需要 macOS 和 Xcode。Android 需要 JDK 17、Android SDK Platform 36 及 NDK 27。将 `ANDROID_HOME` 和 `ANDROID_NDK_HOME` 分别设为 SDK 和 NDK 目录。

---

## 安装方式（Web / Rust / iOS / Android）

在旧工作目录以外的新目录克隆 `main`，不要合并旧分支。请在新仓库的根目录运行构建命令。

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

将下方的 `FILE.tgz` 换成 `pack:web` 显示的完整文件名。本地版本包含内容指纹。如果需要传输软件包，请保留命令显示的 SHA-256 以便核对。在仓库根目录运行以下命令，使用 Chromium 验证打包后的 SDK。

```bash
npx playwright install chromium
node scripts/verify-packed-web.mjs target/web-sdk/FILE.tgz
```

切换到与 `ogre-web-mobile-clean` 同级的**应用目录**，安装已验证的软件包。如果目录结构不同，请调整相对路径。

```bash
npm install ../ogre-web-mobile-clean/target/web-sdk/FILE.tgz
```

### 2. Rust

如果项目与 `ogre-web-mobile-clean` 同级，可在项目的 `Cargo.toml` 中加入本地依赖。请以该清单文件所在的目录为基准调整路径。

```toml
[dependencies]
ogre-core = { path = "../ogre-web-mobile-clean/crates/ogre-core" }
ogre-assets = { path = "../ogre-web-mobile-clean/crates/ogre-assets" }
ogre-render = { path = "../ogre-web-mobile-clean/crates/ogre-render" }
```

### 3. iOS（Metal）

SwiftPM 清单指向尚未发布的 ZIP。请在本地构建静态框架，支持 arm64 设备及 Apple 芯片的模拟器。

```bash
./scripts/build-ios.sh
```

在 Xcode 中链接 `apps/mobile-shell/ios/build/OgreMobile.xcframework`，选择 **Do Not Embed**。参照 [iOS 示例](apps/mobile-shell/README.zh-Hans.md) 添加 `OgreMetalView.swift` 并设置桥接头文件。

### 4. Android（Vulkan 和 GLES）

使用 Gradle Wrapper 在本地构建支持 `arm64-v8a` 及 `armeabi-v7a` 的 AAR，无需从 Maven 下载 OgreWM。

```bash
./scripts/build-android.sh
(cd apps/mobile-shell/android && ./gradlew :ogre-sdk:assembleRelease)
```

将 `apps/mobile-shell/android/ogre-sdk/build/outputs/aar/ogre-sdk-release.aar` 复制到应用模块的 `libs/` 目录，在该模块的 `build.gradle.kts` 中添加本地依赖。

```kotlin
dependencies {
    implementation(files("libs/ogre-sdk-release.aar"))
}
```

---

## 从源代码构建与验证

### 1. 验证 Rust 内核、GPU 离屏像素回归与压力基准

```bash
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets --all-features -- -D warnings
RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps
cargo test --locked --workspace --all-features -- --test-threads=1
cargo run --release -p ogre-render --example bench_v08_stress
```

### 2. 编译双 WASM 包、验证 TypeScript SDK 并启动 Web Playground

```bash
rustup target add wasm32-unknown-unknown
./scripts/build-wasm.sh
npm ci
npm run typecheck
npm run test:ts
npm run dev:web
```

---

## 架构文档索引

* [TypeScript SDK 与 3D 沙圈](packages/sdk/README.zh-Hans.md)
* [移动端原生示例](apps/mobile-shell/README.zh-Hans.md)
* [系统架构设计书](docs/ARCHITECTURE.zh-Hans.md)
* [API 参考手册](docs/API.zh-Hans.md)
* [从 OGRE 1.x / Ogre-Next 迁移指南](docs/MIGRATION_FROM_OGRE.zh-Hans.md)
* [性能与产物体积基准报告](docs/BENCHMARKS.zh-Hans.md)
* [项目路线图与实施计划](docs/ROADMAP.zh-Hans.md)
* 教程：[01 Hello Cube](docs/tutorials/01-hello-cube.zh-Hans.md) / [02 glTF PBR 贴图](docs/tutorials/02-gltf-pbr-textures.zh-Hans.md) / [03 迁移 OGRE 资产](docs/tutorials/03-migrating-ogre-assets.zh-Hans.md) / [04 React / Vue 与移动端 HUD](docs/tutorials/04-react-vue-mobile-hud.zh-Hans.md) / [05 v1.3.0 高级渲染、GPU 剖析与 Rapier 物理](docs/tutorials/05-v130-rendering-profiling-physics.zh-Hans.md)
* 框架启动样板：[React Starter](examples/react-starter/README.md) / [Vue Starter](examples/vue-starter/README.md) / [Next.js Starter](examples/nextjs-starter/README.md)
* [安全策略（SECURITY）](SECURITY.zh-Hans.md)
* [变更记录（CHANGELOG）](CHANGELOG.zh-Hans.md)
* [ADR-0001：采用 Rust 与 wgpu 作为单一跨平台渲染内核](docs/adr/0001-rust-wgpu-core.zh-Hans.md)
* [ADR-0002：对外经典 OGRE 场景图 API 与内部 DOD PBR 管线分离](docs/adr/0002-hybrid-ogre-api.zh-Hans.md)
* [贡献指南](CONTRIBUTING.zh-Hans.md)

---

## 授权条款

本项目采用 [MIT License](LICENSE)，与上游 OGRE 授权兼容。
