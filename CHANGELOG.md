# Changelog

## v0.9.0 (2026-12-23)

### glTF 紋理色彩空間正確性與行動端解碼閉環
* 修正 [gltf_loader.rs](file:///Users/eddylam/.gemini/antigravity/scratch/ogre-web-mobile/crates/ogre-assets/src/gltf_loader.rs)：改以 `texture().source().index()` 精確對映 `images[]` 索引，並依材質槽位區分色彩空間（Albedo / Emissive 為 sRGB，Normal / Metallic-Roughness / Occlusion 為 Linear），同步修正 Web [scene-manager.ts](file:///Users/eddylam/.gemini/antigravity/scratch/ogre-web-mobile/packages/sdk/src/scene-manager.ts) `loadGltfWithTextures` 傳入正確 `srgb` 旗標。
* 補齊 `crates/ogre-mobile`（C-ABI 與 Android JNI）讀取待解碼影像中繼資料與位元組介面，並於 Swift（[OgreMetalView.swift](file:///Users/eddylam/.gemini/antigravity/scratch/ogre-web-mobile/apps/mobile-shell/ios/OgreMetalView.swift) `CGContext`）與 Kotlin（[OgreSurfaceView.kt](file:///Users/eddylam/.gemini/antigravity/scratch/ogre-web-mobile/apps/mobile-shell/android/ogre-sdk/src/main/java/org/ogrewm/mobile/OgreSurfaceView.kt) `BitmapFactory`）實作 `loadGltfWithTextures`。

### 複合 `.glb` 與 OffscreenCanvas Worker 自動化測試
* 新增含真實內嵌 PNG Albedo（sRGB）+ Normal（Linear）+ `KHR_materials_clearcoat` 之 `.glb` 單元測試與瀏覽器上傳端對端驗證（[verify-web-e2e.py](file:///Users/eddylam/.gemini/antigravity/scratch/ogre-web-mobile/scripts/verify-web-e2e.py)）。
* 新增 [engine.test.ts](file:///Users/eddylam/.gemini/antigravity/scratch/ogre-web-mobile/packages/sdk/src/engine.test.ts) `attachOgreWorkerHost` 完整生命週期單元測試與瀏覽器 `OffscreenCanvas` API 驗證。

### CI / Release 工作流與三端發佈封裝硬化
* 修正 [ci.yml](file:///Users/eddylam/.gemini/antigravity/scratch/ogre-web-mobile/.github/workflows/ci.yml) 與 [release.yml](file:///Users/eddylam/.gemini/antigravity/scratch/ogre-web-mobile/.github/workflows/release.yml)：補齊 Ubuntu `mesa-vulkan-drivers`（Lavapipe）、`cargo doc --workspace --no-deps`、macOS Metal GPU 測試、`armv7-linux-androideabi` 雙 ABI 與 Gradle `:ogre-sdk:assembleRelease` `.aar` 打包，以及 `crates.io` 發佈順序等待。
* 為 workspace 內部 crate 相依加上同步版號並由 [sync-version.sh](file:///Users/eddylam/.gemini/antigravity/scratch/ogre-web-mobile/scripts/sync-version.sh) 自動維護；補齊 `@ogre-wm/sdk` 套件中繼資料與 `LICENSE`，並排除 tarball 內 `dist/**/*.test.*` 測試檔案。

## v0.8.0 (2026-12-23)

### 綜合壓力基準實測
* 新增 [bench_v08_stress.rs](file:///Users/eddylam/.gemini/antigravity/scratch/ogre-web-mobile/crates/ogre-render/examples/bench_v08_stress.rs)：於 Release 模式完成五大壓力實測：
  * 50,000 節點 + 3 階距離 LOD + 視錐裁剪 + GPU Instancing：**1.357 ms / 幀**（24 Draw Calls）。
  * 16 獨立骨架 x 16 關節（256 根骨骼）動畫求值：**0.010 ms / 幀**。
  * 10,000 顆活躍 DOD 粒子積分與矩陣打包：**0.061 ms / 幀**。
  * 1,000 實體 3D 射線拾取：**16.31 us / 次**。
  * Metal 離屏全管線（`640 x 360`，3-CSM + 4 獨立骨架 + Clearcoat + Double-Sided + Morph）實機驗證通過。

### WebGPU WGSL 嚴格一致性修復與自動化防護
* 修正 [pbr.wgsl](file:///Users/eddylam/.gemini/antigravity/scratch/ogre-web-mobile/crates/ogre-render/src/shaders/pbr.wgsl) 的 CSM 陰影取樣由隱式導數 `textureSampleCompare` 改為顯式零層取樣 `textureSampleCompareLevel`，通過 Chrome Dawn 嚴格 WGSL Uniformity Analysis 驗證並消除非一致控制流編譯錯誤。
* 強化 [verify-web-e2e.py](file:///Users/eddylam/.gemini/antigravity/scratch/ogre-web-mobile/scripts/verify-web-e2e.py) 監控瀏覽器 `WGSL` / `GPUValidationError` 警告，防止著色器驗證錯誤於靜默狀態下漏過 CI。

### 完整文件同步、OGRE 遷移指南與三端實機最終稽核
* 新增 [MIGRATION_FROM_OGRE.md](file:///Users/eddylam/.gemini/antigravity/scratch/ogre-web-mobile/docs/MIGRATION_FROM_OGRE.md)，完整對照 Classic OGRE / Ogre-Next 與 OgreWM 類別、資產格式相容範圍與三端生命週期差異。
* 全面同步 [README.md](file:///Users/eddylam/.gemini/antigravity/scratch/ogre-web-mobile/README.md)、[API.md](file:///Users/eddylam/.gemini/antigravity/scratch/ogre-web-mobile/docs/API.md)、[ARCHITECTURE.md](file:///Users/eddylam/.gemini/antigravity/scratch/ogre-web-mobile/docs/ARCHITECTURE.md)、[BENCHMARKS.md](file:///Users/eddylam/.gemini/antigravity/scratch/ogre-web-mobile/docs/BENCHMARKS.md) 與 [ROADMAP.md](file:///Users/eddylam/.gemini/antigravity/scratch/ogre-web-mobile/docs/ROADMAP.md)。
* 透過 `./scripts/sync-version.sh 0.8.0` 同步全工作區版本號至 `0.8.0`（Android `versionCode = 800`），完成 Rust、雙 WASM、TypeScript、`npm pack`、WebGPU / WebGL 2 E2E、iOS Simulator Metal 與 Android Emulator Vulkan 三端實機與截圖稽核。

## v0.7.0 (2026-12-23)

### OGRE 統一語法詞法器
* 新增 [ogre_lexer.rs](file:///Users/eddylam/.gemini/antigravity/scratch/ogre-web-mobile/crates/ogre-assets/src/ogre_lexer.rs)：支援 `//` 註解、雙引號識別符與大括號感知串流掃描（`tokenize_ogre_script` / `OgreTokenCursor`）。
* 全面重構 `.material`、`.particle` 與 `.compositor` 解析器，原生相容傳統多行與單行精簡 `{ ... }` 語法，並補齊單行解析單元測試與編譯後 WASM 整合驗證。

### 行動端 API 全對齊與除錯 HUD
* 於 `crates/ogre-mobile`（C-ABI、Android JNI）、Swift（[OgreMetalView.swift](file:///Users/eddylam/.gemini/antigravity/scratch/ogre-web-mobile/apps/mobile-shell/ios/OgreMetalView.swift)）與 Kotlin（[OgreSurfaceView.kt](file:///Users/eddylam/.gemini/antigravity/scratch/ogre-web-mobile/apps/mobile-shell/android/ogre-sdk/src/main/java/org/ogrewm/mobile/OgreSurfaceView.kt)）補齊 `set_debug_draw`、`load_ogre_compositor`、`load_ogre_particle`、`gc_gpu_resources` 與逐幀 DOD 粒子更新。
* iOS SwiftUI（[OgreDemoApp.swift](file:///Users/eddylam/.gemini/antigravity/scratch/ogre-web-mobile/apps/mobile-shell/ios/OgreDemoApp/OgreDemoApp.swift)）與 Android（[MainActivity.kt](file:///Users/eddylam/.gemini/antigravity/scratch/ogre-web-mobile/apps/mobile-shell/android/app/src/main/java/org/ogrewm/mobile/MainActivity.kt)）互動 HUD 新增 `AABB` 除錯線框切換按鈕。

### OffscreenCanvas Worker 實機引擎與版本同步
* `ogre-render` 與 `ogre-wasm` 新增 `PbrRenderer::from_offscreen_canvas` 及 `WasmOgreEngine::create_with_offscreen_canvas`，並於 `@ogre-wm/sdk` 新增 [ogre-worker-host.ts](file:///Users/eddylam/.gemini/antigravity/scratch/ogre-web-mobile/packages/sdk/src/worker/ogre-worker-host.ts)（`attachOgreWorkerHost`）。
* 擴充 [verify-web-e2e.py](file:///Users/eddylam/.gemini/antigravity/scratch/ogre-web-mobile/scripts/verify-web-e2e.py) 實測覆蓋 Debug AABB 疊層、OGRE 粒子系統、動畫 Cross-Fade 與畫布射線拾取；新增 [sync-version.sh](file:///Users/eddylam/.gemini/antigravity/scratch/ogre-web-mobile/scripts/sync-version.sh) 統一同步 Rust / npm / Android 版本號至 `0.7.0`。

## v0.6.0 (2026-12-23)

### 多骨架獨立動態偏移 GPU 蒙皮
* 升級 [pipeline.rs](file:///Users/eddylam/.gemini/antigravity/scratch/ogre-web-mobile/crates/ogre-render/src/pipeline.rs) 的 `u_skin` 綁定為動態偏移多骨架調色盤緩衝（`INITIAL_SKIN_CAPACITY = 8`，支援自動倍增擴容），槽位 `0` 保留給未蒙皮物件之單位矩陣，槽位 `1..N` 透過 `update_skin_palette(slot, matrices)` 驅動多角色獨立骨骼變形。
* 擴充 `ogre-core`（`Entity::skin_index`、`SceneManager::set_entity_skin`）與 `ogre-render`（`InstancedBatch` 依 `(material_id, mesh_id, skin_index, cast_shadows)` 分群批次），並新增 Metal 離屏雙骨架獨立變形 GPU 像素回歸測試（`gpu_v06_multi_skeleton_independent_deformation`）。

### glTF 內嵌紋理自動解碼橋接與 PBR Clearcoat 擴充
* [gltf_loader.rs](file:///Users/eddylam/.gemini/antigravity/scratch/ogre-web-mobile/crates/ogre-assets/src/gltf_loader.rs) 啟用 `gltf` `extensions` 讀取 `KHR_materials_clearcoat`（`clearcoatFactor` / `clearcoatRoughnessFactor`），並保留節點 `skin_index`。
* `ogre-wasm`、`@ogre-wm/sdk`（`SceneManager::loadGltfWithTextures`）與 `ogre-mobile`（C-ABI / JNI / Swift / Kotlin）實作 glTF 內嵌影像佔位與零 WASM 解碼膨脹之平台原生解碼替換（`replace_texture_rgba`）。

### 陰影渲染品質與控制優化
* 新增 `SceneManager::set_entity_cast_shadows` 與 `InstancedBatch::cast_shadows`，於 Pass 1 CSM 陰影通道略過不投射陰影之幾何體（如接收地面）。
* [pbr.wgsl](file:///Users/eddylam/.gemini/antigravity/scratch/ogre-web-mobile/crates/ogre-render/src/shaders/pbr.wgsl) 升級 `sample_csm_shadow_pcf` 加入級聯邊界 15% 平滑混合（Cascade Boundary Blending），消除級聯接縫跳變。

## v0.5.0 (2026-12-22)

### OGRE 經典生態深度相容
* 新增 [ogre_skeleton.rs](file:///Users/eddylam/.gemini/antigravity/scratch/ogre-web-mobile/crates/ogre-assets/src/ogre_skeleton.rs)：支援 OGRE `.skeleton.xml` 與二進位 `.skeleton` 解析與逆綁定矩陣重建。
* 新增 [ogre_particle.rs](file:///Users/eddylam/.gemini/antigravity/scratch/ogre-web-mobile/crates/ogre-assets/src/ogre_particle.rs)：支援 `.particle` 腳本解析與 DOD SoA 粒子模擬器，並透過 `RenderQueue::push_extra_instances` 以單一 GPU Instanced Draw Call 繪製。
* 新增 [ogre_compositor.rs](file:///Users/eddylam/.gemini/antigravity/scratch/ogre-web-mobile/crates/ogre-assets/src/ogre_compositor.rs)：支援經典 `.compositor` 腳本直譯並套用至 `CompositorConfig`。

### 視覺化除錯繪製層、解耦物理介面與 Web Worker / WebXR
* 新增 [debug.wgsl](file:///Users/eddylam/.gemini/antigravity/scratch/ogre-web-mobile/crates/ogre-render/src/shaders/debug.wgsl) 與 [debug_draw.rs](file:///Users/eddylam/.gemini/antigravity/scratch/ogre-web-mobile/crates/ogre-render/src/debug_draw.rs)：世界空間深度測試 `LineList` 管線，支援實體 AABB 線框與光源方向 Gizmo 除錯疊層。
* 新增 [physics.rs](file:///Users/eddylam/.gemini/antigravity/scratch/ogre-web-mobile/crates/ogre-core/src/physics.rs)：解耦 `PhysicsWorld` Trait（含 `physics` Feature Gate）與零依賴內建 `SimplePhysicsWorld` 剛體解算器。
* `@ogre-wm/sdk`（`0.5.0`）新增 `OffscreenCanvas` Web Worker 用戶端（[ogre-worker.ts](file:///Users/eddylam/.gemini/antigravity/scratch/ogre-web-mobile/packages/sdk/src/worker/ogre-worker.ts)）與 WebXR 視口控制（[webxr-session.ts](file:///Users/eddylam/.gemini/antigravity/scratch/ogre-web-mobile/packages/sdk/src/xr/webxr-session.ts)）。

## v0.4.0 (2026-12-22)

### Cascaded Shadow Maps（CSM）與進階 PBR 渲染
* 將方向光陰影升級為 3 級聯 CSM 圖集（`1536 x 512` `Depth32Float`，單一 `RenderPass` 搭配動態偏移 `ShadowCascadeUniform` 與 `set_viewport`），[pbr.wgsl](file:///Users/eddylam/.gemini/antigravity/scratch/ogre-web-mobile/crates/ogre-render/src/shaders/pbr.wgsl) 依視空間深度自動選擇級聯執行 3x3 PCF 濾波，並實作聚光燈平滑錐角衰減（Spot Light Cone Attenuation）。
* 新增非均勻縮放法線矩陣（`cofactor_mat3` Inverse-Transpose）、PBR Clearcoat 雙層鏡面反射、Double-Sided 專用管線與背面法線翻轉（`@builtin(front_facing)`），以及 glTF / 程序 Morph Targets 變形網格（`MeshData::evaluate_morphed`），並通過 Metal 離屏 GPU 像素回歸測試。

### GPU 資源生命週期 GC 與自動 LOD
* [pipeline.rs](file:///Users/eddylam/.gemini/antigravity/scratch/ogre-web-mobile/crates/ogre-render/src/pipeline.rs) 新增 `unload_mesh`、`unload_texture`、`gc_unused_resources` 與 `GpuResourceStats` 顯存監控。
* `ogre-core` 新增 `LodLevel` 與 `SceneManager::set_entity_lods`，於視錐裁剪抽取階段依相機距離自動切換網格細緻度。
* [build-wasm.sh](file:///Users/eddylam/.gemini/antigravity/scratch/ogre-web-mobile/scripts/build-wasm.sh) 清除 `wasm-pack` 產生的內層 `.gitignore`，使 `npm pack` 完整封裝雙 WASM 套件。

## v0.3.0 (2026-12-22)

### 行動端互動 HUD 與多 ABI `.aar` 函式庫
* iOS [OgreMetalView.swift](file:///Users/eddylam/.gemini/antigravity/scratch/ogre-web-mobile/apps/mobile-shell/ios/OgreMetalView.swift) 與 [OgreDemoApp.swift](file:///Users/eddylam/.gemini/antigravity/scratch/ogre-web-mobile/apps/mobile-shell/ios/OgreDemoApp/OgreDemoApp.swift) 新增即時 FPS / Draw Call 回報、點擊射線拾取（`UITapGestureRecognizer`）、HDRI 環境分段切換器與動畫 Cross-Fade 按鈕。
* Android 拆分可重用函式庫模組 `:ogre-sdk`（`com.android.library`），[build-android.sh](file:///Users/eddylam/.gemini/antigravity/scratch/ogre-web-mobile/scripts/build-android.sh) 同步編譯 `arm64-v8a`（16 KB 分頁對齊）與 `armeabi-v7a`，可透過 `./gradlew :ogre-sdk:assembleRelease` 產出標準多 ABI `.aar`；[MainActivity.kt](file:///Users/eddylam/.gemini/antigravity/scratch/ogre-web-mobile/apps/mobile-shell/android/app/src/main/java/org/ogrewm/mobile/MainActivity.kt) 補齊即時互動 HUD。

### Web 框架封裝與套件發佈預演
* `@ogre-wm/sdk` 新增無額外執行期依賴之 React（`mountOgreForReact`）與 Vue 3（`mountOgreForVue` / `createOgreVueDirective`）封裝，補齊 `files` / `exports` 清單並通過 `npm pack --dry-run` 驗證。

## v0.2.0 (2026-12-22)

### GPU 骨骼蒙皮與動畫管線
* 擴充 `Vertex`（56 bytes，含 `JOINTS_0` `Uint16x4` 與 `WEIGHTS_0` `Float32x4`），[gltf_loader.rs](file:///Users/eddylam/.gemini/antigravity/scratch/ogre-web-mobile/crates/ogre-assets/src/gltf_loader.rs) 完整提取並正規化 glTF 蒙皮權重。
* 新增 `AnimationPlayer`（支援循環播放、倍速與雙片段 Cross-Fade 混合）與 3 關節程序測試骨架（`MeshData::skinned_beam` + `Skeleton::procedural_wave_rig`）。
* [pbr.wgsl](file:///Users/eddylam/.gemini/antigravity/scratch/ogre-web-mobile/crates/ogre-render/src/shaders/pbr.wgsl) 與 [shadow.wgsl](file:///Users/eddylam/.gemini/antigravity/scratch/ogre-web-mobile/crates/ogre-render/src/shaders/shadow.wgsl) 接入 64 關節 `SkinUniform`（4096 bytes，相容 WebGL 2），動畫角色與即時陰影同步變形，並通過 Metal 離屏 GPU 像素回歸測試。

### 真實 Split-Sum HDRI IBL 與 KTX2 硬體壓縮紋理
* 新增 [ibl.rs](file:///Users/eddylam/.gemini/antigravity/scratch/ogre-web-mobile/crates/ogre-render/src/ibl.rs)：零外部依賴 Radiance `.hdr` 解析器、5 層 Mipmap 粗糙度預濾波環境貼圖與 64x64 GGX BRDF 積分 LUT，取代程序半球近似。
* 擴充 [texture.rs](file:///Users/eddylam/.gemini/antigravity/scratch/ogre-web-mobile/crates/ogre-assets/src/texture.rs) 與 `GpuTexture::from_texture_data`：支援 KTX2 Level-Index 解析與 BC7 / ETC2 / ASTC 硬體壓縮區塊直傳 GPU（依裝置能力自動降級）。

### 3D 射線拾取與行動端 API 對齊
* 於 `ogre-core` 新增 `Ray`、`Camera::screen_point_to_ray` 與 `SceneManager::pick_entity_at_screen`（AABB Slab 交點拾取）。
* 於 `ogre-mobile`（C-ABI、Android JNI、Swift 與 Kotlin）全面對齊 `ogre_mobile_set_environment`、`ogre_mobile_load_hdr_environment`、`ogre_mobile_load_ktx2_texture`、`ogre_mobile_play_animation`、`ogre_mobile_pick_screen_point` 與完整 glTF 場景節點實例化。
* 更新 `@ogre-wm/sdk` 與 Web Playground，新增動畫 Cross-Fade 切換、`.hdr` 上傳與畫布點擊 3D 物件拾取，純 WebGPU WASM 壓縮體積維持 227.9 KB gzip（低於 400 KB 門檻）。

## v0.1.0 (2026-12-22)

### 核心引擎與渲染
* 建立 `ogre-core`：64-bit 世代 Handle、SoA `TransformStorage`、六平面視錐裁剪（`Frustum` / `Aabb`）、經典 OGRE `SceneManager` / `Camera` / `Light` / `Entity`。
* 建立 `ogre-render`：統一 `wgpu` 渲染管線，支援 Directional Shadow Map（3x3 PCF）、GPU Instancing 批次器、Cook-Torrance GGX PBR（Albedo / Normal / ORM / Emissive 貼圖與 3 種 HDRI 環境預設）、透明物件由遠至近排序 Pass，以及 Compositor 後處理（Bloom / FXAA / ACES Tone Mapping）。
* 新增無頭 GPU 離屏像素回歸測試（`render_offscreen_rgba`）。

### 資產管線
* 建立 `ogre-assets`：無軟體影像解碼器膨脹之 glTF 2.0 場景樹與蒙皮動畫載入器、KTX2 標頭解析器、經典 OGRE `.material` / `.mesh.xml` / 二進位 `.mesh` / DotScene `.scene` 解析器。

### Web 與 Mobile 跨平台
* 建立雙 WASM 套件建置（`wasm-webgpu` 201.7 KB gzip / `wasm-webgl` 743.7 KB gzip）與 `@ogre-wm/sdk`（含 `OrbitCameraController` 與 `createImageBitmap` 貼圖上傳）。
* 建立 `ogre-mobile`（iOS Metal C-ABI + Android JNI `ANativeWindow` 橋接 + `SurfaceLifecycleState` 狀態機）、Swift Package（`Package.swift`）與 iOS / Android 範例 App。
* 建立互動式 Web Playground & Scene Inspector、GitHub Actions CI / Release / Pages 工作流與實測效能基準報告。
