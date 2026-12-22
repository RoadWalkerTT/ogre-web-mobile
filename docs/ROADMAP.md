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
| **Milestone 4** | Compositor 後處理（ACES / Bloom / FXAA）、GPU Instancing、Playground & Inspector、Release CI 與基準報告 | 已完成（v0.1.0 本機提交） |
| **Phase 2 (v0.2.0)** | GPU 硬體骨骼蒙皮動畫、Split-Sum HDRI IBL + BRDF LUT、KTX2 硬體壓縮紋理、3D 射線拾取與行動端 API 對齊 | 已完成（v0.2.0 本機提交） |
| **v0.3.0** | 行動端互動 HUD 對齊、多 ABI Android `.aar` 打包、React / Vue 元件封裝與本機套件發佈預演 | 已完成（v0.3.0 本機提交） |
| **v0.4.0** | Cascaded Shadow Maps（CSM）、進階 PBR（Clearcoat / Double-Sided / Morph Targets / Inverse-Transpose Normal）、GPU 資源生命週期 GC 與 LOD | 已完成（v0.4.0 本機提交） |
| **v0.5.0** | OGRE `.skeleton`/`.particle`/`.compositor` 擴充、`OffscreenCanvas` Worker、可選物理介面與視覺化除錯層 | 已完成（v0.5.0 本機提交） |
| **v0.6.0** | 多骨架動態偏移 GPU 蒙皮、glTF 內嵌紋理自動解碼橋接 + `KHR_materials_clearcoat`、`cast_shadows` 過濾與 CSM 級聯平滑混合 | 已完成（v0.6.0 本機提交） |
| **v0.7.0** | OGRE 統一語法詞法器、行動端 v0.5/v0.6 API 全對齊與除錯 HUD、`OffscreenCanvas` Worker 實機引擎與版本同步腳本 | 已完成（v0.7.0 本機提交） |
| **v0.8.0** | 綜合壓力基準測試、完整文件同步、`MIGRATION_FROM_OGRE.md` 與三端實機最終稽核 | 已完成（v0.8.0 本機提交） |
| **v0.9.0** | Release Candidate 硬化：glTF sRGB / Linear 修正、行動端貼圖解碼閉環、複合 `.glb` 與 Worker E2E、CI / Release 與套件封裝修復 | 已完成（v0.9.0 本機提交） |
| **v1.0.0** | SemVer API 凍結、大型複雜 glTF 場景壓力基準、GitHub 公開倉庫首推、CI / Pages / Release 上線與三端套件庫上架 | 規劃中（唯一對外推送節點） |

> 專案策略約束：所有 `v0.1.0` 至 `v0.9.x` 開發與三端驗證均在本機 Git 倉庫完成並以本機 Tag 封版，待 `v1.0.0` 全部驗收通過後再統一推送至 GitHub 與公開發佈。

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

### Phase 2（v0.2.0）：GPU 硬體蒙皮、Split-Sum IBL 與射線拾取（已完成）
1. 實作 64 關節 GPU 骨骼蒙皮管線（`Vertex` 56 bytes、`SkinUniform` 4096 bytes）、`AnimationPlayer` 雙片段 Cross-Fade 與 Metal 離屏蒙皮像素回歸測試。
2. 實作零依賴 Radiance `.hdr` 解析器、5 層預濾波環境貼圖與 64x64 GGX BRDF LUT（[ibl.rs](file:///Users/eddylam/.gemini/antigravity/scratch/ogre-web-mobile/crates/ogre-render/src/ibl.rs)），以及 KTX2 Level-Index 與 BC7 / ETC2 / ASTC 硬體壓縮紋理上傳。
3. 完成 3D 射線拾取（`Camera::screen_point_to_ray` / `SceneManager::pick_entity_at_screen`）與 Web / iOS / Android 三端 API 對齊。

---

## 三、 後續本機開發計畫（v0.3.0 至 v1.0.0）

### v0.3.0：行動端互動 HUD、多 ABI `.aar` 與框架封裝（本機驗證）
1. iOS（SwiftUI）與 Android（Kotlin）Demo App 補齊互動控制面板（HDRI 環境切換、動畫 Cross-Fade、螢幕點擊拾取回饋、即時 FPS 與 Draw Call 統計）。
2. Android 擴充為標準 `.aar` 函式庫打包（含 `arm64-v8a` + `armeabi-v7a` 且維持 `16 KB` 分頁對齊）。
3. Web 新增 React / Vue 輕量元件封裝範例與本機 `npm pack` 套件結構驗證。

### v0.4.0：進階渲染品質與大規模場景管理（本機驗證）
1. 實作方向光 Cascaded Shadow Maps（CSM）與聚光燈陰影貼圖。
2. 實作 PBR Clearcoat、Double-Sided 材質、Morph Targets 與非均勻縮放法線矩陣（Inverse-Transpose）。
3. 實作 GPU Mesh / Texture / Material 動態卸載與參考計數 GC、LOD 自動切換與可選 KTX2 BasisU / Zstd 獨立轉碼模組。

### v0.5.0：OGRE 生態深度相容、多執行緒與除錯層（本機驗證）
1. 擴充 OGRE `.skeleton`、`.particle` 與 `.compositor` 腳本支援。
2. 新增 Web `OffscreenCanvas` + Web Worker 背景渲染、WebXR 視口介面與可選物理橋接（Feature Gate）。
3. 實作 Wireframe / AABB / Skeleton 視覺化除錯繪製層與 GPU Pass 耗時統計。

### v0.6.0：多骨架動態偏移蒙皮、glTF 貼圖橋接與 CSM 平滑混合（已完成）
1. 升級 `u_skin` 為動態偏移多骨架調色盤（槽位 `1..N`），並通過 Metal 離屏雙骨架獨立變形回歸測試。
2. 實作 glTF `KHR_materials_clearcoat` 提取與零 WASM 解碼膨脹之內嵌影像原生解碼替換（`loadGltfWithTextures` / `replace_texture_rgba`）。
3. 新增 `set_entity_cast_shadows` 陰影投射過濾與 CSM 級聯邊界 15% 平滑混合。

### v0.7.0：OGRE 統一詞法器、行動端全對齊與 OffscreenCanvas Worker（已完成）
1. 建立大括號感知串流詞法器 [ogre_lexer.rs](file:///Users/eddylam/.gemini/antigravity/scratch/ogre-web-mobile/crates/ogre-assets/src/ogre_lexer.rs)，使 `.material` / `.particle` / `.compositor` 同步支援單行與多行語法。
2. 行動端（C-ABI / JNI / Swift / Kotlin）全面補齊 Debug Draw、OGRE Compositor / Particle、GPU GC 與 iOS / Android HUD `AABB` 切換按鈕。
3. 完成 `PbrRenderer::from_offscreen_canvas`、`attachOgreWorkerHost`、擴充版 Web Playwright E2E 與跨語言版本同步腳本 [sync-version.sh](file:///Users/eddylam/.gemini/antigravity/scratch/ogre-web-mobile/scripts/sync-version.sh)。

### v0.8.0：綜合壓力基準、文件全面同步與三端實機稽核（已完成）
1. 新增 [bench_v08_stress.rs](file:///Users/eddylam/.gemini/antigravity/scratch/ogre-web-mobile/crates/ogre-render/examples/bench_v08_stress.rs) 完成 50,000 節點 LOD、16 骨架、10,000 粒子、1,000 實體射線拾取與 Metal 離屏全管線實測。
2. 新增 [MIGRATION_FROM_OGRE.md](file:///Users/eddylam/.gemini/antigravity/scratch/ogre-web-mobile/docs/MIGRATION_FROM_OGRE.md) 並全面同步 `README.md`、`docs/API.md`、`docs/ARCHITECTURE.md`、`docs/BENCHMARKS.md` 與 `CHANGELOG.md`。
3. 通過 Rust、雙 WASM、TypeScript、`npm pack`、WebGPU / WebGL 2 E2E、iOS Simulator Metal 與 Android Emulator Vulkan 三端實機稽核。

### v0.9.0：Release Candidate 硬化與 CI / 封裝就緒（已完成）
1. 修正 glTF 內嵌紋理索引與 sRGB / Linear 色彩空間分類，並補齊 iOS CoreGraphics 與 Android BitmapFactory `loadGltfWithTextures` 解碼閉環。
2. 補齊含真實內嵌 PNG 與 Clearcoat 之複合 `.glb` 瀏覽器 E2E 上傳測試，以及 `attachOgreWorkerHost` 生命週期單元測試。
3. 修復 CI / Release 工作流（Lavapipe、雙 ABI Android `.aar`、crate 內部版本相依、`cargo doc` 零警告與乾淨 `npm pack` tarball）。

### v1.0.0：API 凍結、真機壓力基準與 GitHub 首次公開推送
1. 凍結 SemVer 公開 API（Rust crates、`@ogre-wm/sdk`、C-ABI / Swift / Kotlin）。
2. 通過複雜 glTF 場景（如 `DamagedHelmet` / `Sponza` / 多蒙皮角色）在 Web / iOS / Android 的穩定 `60 FPS` 壓力基準測試。
3. 執行唯一對外發佈節點：建立 GitHub 公開倉庫並推送完整提交歷史與 `v1.0.0` Tag，啟用 GitHub Actions CI、GitHub Pages 線上 Playground 與三端套件庫發佈。
