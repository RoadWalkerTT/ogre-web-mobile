# OgreWM 專案 Roadmap 與執行計畫

本文件記錄 OgreWM（Rust `wgpu` 核心 + TypeScript SDK）從架構骨架至 v1.0 完整交付的里程碑狀態、交付項目與驗證紀錄。

---

## 一、 里程碑完成總覽

| 里程碑 | 核心範疇 | 狀態 |
| :--- | :--- | :--- |
| **Milestone 0** | Monorepo 骨架、ADR、基礎 DOD 場景圖與 CI | 已完成 |
| **Milestone 1** | Web 真實 GPU 渲染閉環、雙 WASM 套件瘦身（209.2 KB gzip）與 Orbit 相機 | 已完成 |
| **Milestone 2** | Cook-Torrance GGX PBR、紋理與 KTX2、Shadow Map、glTF 階層與蒙皮、OGRE `.material`/`.mesh.xml`/`.scene` | 已完成 |
| **Milestone 3** | 行動端 Surface 生命週期狀態機、Swift/Kotlin SDK、SPM `Package.swift`、iOS XCFramework 與 Android `.so` 交叉編譯 | 已完成 |
| **Milestone 4** | Compositor 後處理（ACES / Bloom / FXAA）、GPU Instancing、Playground & Inspector、Release CI 與基準報告 | 已完成 |
| **Phase 2 (v0.2.0)** | GPU 硬體骨骼蒙皮動畫、Split-Sum HDRI IBL + BRDF LUT、KTX2 硬體壓縮紋理、3D 射線拾取與行動端 API 對齊 | 已完成 |

---

## 二、 各階段實際交付明細

### Milestone 1（M1）：Web 端真實 GPU 渲染閉環（已完成）
1. `ogre-render` 完成 `PbrRenderer`：`wgpu::Surface`、Depth Texture、`GpuMesh` / `GpuTexture` 資源池與動態對齊 Uniform Buffer。
2. 實作雙 WASM 套件建置（[build-wasm.sh](file:///Users/eddylam/.gemini/antigravity/scratch/ogre-web-mobile/scripts/build-wasm.sh)）：純 WebGPU 輕量包壓縮後 **209.2 KB gzip**（低於 400 KB 門檻），WebGL 2 降級包按需動態載入。
3. `@ogre-wm/sdk` 完成 `OgreRoot.create` 雙包自動載入與 `OrbitCameraController`（滑鼠拖曳、滾輪縮放、行動端雙指捏合）。

### Milestone 2（M2）：現代 PBR 資產管線與 OGRE 資產相容層（已完成）
1. `ogre-assets` 移除 `gltf` 預設軟體影像編解碼依賴，實作 KTX2 標頭解析器、程序紋理生成、glTF 2.0 完整節點階層與蒙皮動畫（`Skeleton` / `AnimationClip`）。
2. 擴充 OGRE 資產相容器：`.material` 支援 `texture_unit`、`scene_blend`、`alpha_rejection`、`depth_write`；新增 `.mesh.xml` 與 DotScene `.scene` 解析器。
3. `ogre-render` 升級 [pbr.wgsl](file:///Users/eddylam/.gemini/antigravity/scratch/ogre-web-mobile/crates/ogre-render/src/shaders/pbr.wgsl) 為完整 Cook-Torrance GGX BRDF、多光源陣列（最多 4 盞）、程序半球 IBL、切線空間法線貼圖與 3x3 PCF 方向光陰影貼圖（[shadow.wgsl](file:///Users/eddylam/.gemini/antigravity/scratch/ogre-web-mobile/crates/ogre-render/src/shaders/shadow.wgsl)）。

### Milestone 3（M3）：行動端原生渲染閉環（已完成）
1. `ogre-mobile` 實作 `SurfaceLifecycleState` 狀態機（`Detached` / `Attached` / `Paused`）與 `raw-window-handle` 原生視窗綁定（iOS `UiKitWindowHandle`、Android `AndroidNdkWindowHandle`），並通過 15 輪連續背景暫停 / 恢復 / 旋轉 / 卸載單元測試。
2. 完成 Swift（[OgreMetalView.swift](file:///Users/eddylam/.gemini/antigravity/scratch/ogre-web-mobile/apps/mobile-shell/ios/OgreMetalView.swift)）、C 標頭（[OgreMobile.h](file:///Users/eddylam/.gemini/antigravity/scratch/ogre-web-mobile/apps/mobile-shell/ios/include/OgreMobile.h)）、SPM（[Package.swift](file:///Users/eddylam/.gemini/antigravity/scratch/ogre-web-mobile/Package.swift)）與 Kotlin（[OgreSurfaceView.kt](file:///Users/eddylam/.gemini/antigravity/scratch/ogre-web-mobile/apps/mobile-shell/android/app/src/main/java/org/ogrewm/mobile/OgreSurfaceView.kt)）觸控手勢與生命週期封裝。
3. 本機實測產出 `OgreMobile.xcframework`（arm64 實機 + 模擬器）與 Android `arm64-v8a/libogre_mobile.so`。

### Milestone 4（M4）：Ogre-Next 進階管線與開源發佈基建（已完成）
1. 實作宣告式 Compositor 管線（[compositor.rs](file:///Users/eddylam/.gemini/antigravity/scratch/ogre-web-mobile/crates/ogre-render/src/compositor.rs) 與 [postprocess.wgsl](file:///Users/eddylam/.gemini/antigravity/scratch/ogre-web-mobile/crates/ogre-render/src/shaders/postprocess.wgsl)）：HDR 離屏著色、Bloom、FXAA 與 ACES Filmic Tone Mapping。
2. 實作 GPU Instancing 批次器（`VertexStepMode::Instance`）與視錐裁剪（`Frustum` / `Aabb`），50,000 節點單幀 CPU 處理僅 0.987 ms。
3. 完成互動式 Web Playground 與 Scene Graph Inspector（[index.html](file:///Users/eddylam/.gemini/antigravity/scratch/ogre-web-mobile/apps/web-demo/index.html) / [main.ts](file:///Users/eddylam/.gemini/antigravity/scratch/ogre-web-mobile/apps/web-demo/src/main.ts)）。
4. 完成 CI 體積預算卡關（[ci.yml](file:///Users/eddylam/.gemini/antigravity/scratch/ogre-web-mobile/.github/workflows/ci.yml)）、Tag 自動發佈工作流（[release.yml](file:///Users/eddylam/.gemini/antigravity/scratch/ogre-web-mobile/.github/workflows/release.yml)）與實測基準報告（[BENCHMARKS.md](BENCHMARKS.md)）。
