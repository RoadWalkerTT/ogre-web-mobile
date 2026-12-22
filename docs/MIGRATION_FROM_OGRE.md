# 從經典 OGRE 1.x / Ogre-Next 遷移至 OgreWM 指南

本指南為既有 OGRE（C++ `OGRECave/ogre` 或 `Ogre-Next`）開發者提供對照映射、資產相容範圍與跨平台生命週期注意事項，協助快速將既有場景與工作流遷移至 OgreWM（Rust `wgpu` 核心 + TypeScript / Swift / Kotlin 介面）。

---

## 一、 核心類別與 API 對照

| Classic OGRE / Ogre-Next（C++） | OgreWM Rust 核心（`ogre-core` / `ogre-render`） | OgreWM Web SDK（`@ogre-wm/sdk`） | 備註 |
| :--- | :--- | :--- | :--- |
| `Ogre::Root` | `PbrRenderer` + `SceneManager` | `OgreRoot.create(options)` | 自動選擇 WebGPU 輕量包，不支援時降級 WebGL 2 |
| `Ogre::SceneManager` | `ogre_core::SceneManager` | `root.getSceneManager()` | 外部維持經典 OOP 介面，內部採 SoA 連續記憶體 |
| `Ogre::SceneNode` | `NodeHandle`（64-bit 世代索引） | `SceneNode`（封裝 `bigint` Handle） | 杜絕懸垂指標與 Use-After-Free |
| `Ogre::Entity` | `EntityHandle` + `Entity` | `Entity` / `node.attachNewEntity(...)` | 支援獨立 `skin_index`、`cast_shadows` 與距離 LOD |
| `Ogre::Camera` | `ogre_core::Camera` | `root.setCameraPosition/Target` | 支援 `screen_point_to_ray` 與 3D 射線拾取 |
| `Ogre::Light` | `ogre_core::Light` | 內建多光源陣列（Directional / Point / Spot） | 方向光支援 3 級聯 CSM 與 15% 邊界平滑混合 |
| `Ogre::HlmsPbsDatablock` | `ogre_assets::PbrMaterial` | `loadOgreMaterialScript` / `loadGltfWithTextures` | 支援 Metallic-Roughness、Clearcoat、Double-Sided 與法線貼圖 |
| `Ogre::SkeletonInstance` | `Skeleton` + `AnimationPlayer` | `spawnSkinnedBeam` / `playAnimation` | 動態偏移多骨架 GPU 調色盤（槽位 `1..N`，每骨架最高 64 關節） |
| `Ogre::ParticleSystem` | `ogre_assets::ParticleSystem` | `sm.loadOgreParticleScript(...)` | DOD SoA 模擬並合併為單一 GPU Instanced Draw Call |
| `Ogre::CompositorWorkspace` | `ogre_render::CompositorConfig` | `root.setCompositor(...)` / `loadOgreCompositorScript` | 支援 HDR 離屏、Bloom、FXAA、ACES 與 Split-Sum HDRI IBL |

---

## 二、 經典 OGRE 資產格式相容矩陣（v0.8.0）

| 資產格式 | 解析器模組 | 支援程度與行為說明 |
| :--- | :--- | :--- |
| **glTF 2.0（`.glb` / 內嵌 `.gltf`）** | [gltf_loader.rs](file:///Users/eddylam/.gemini/antigravity/scratch/ogre-web-mobile/crates/ogre-assets/src/gltf_loader.rs) | 一等公民格式：完整節點階層、PBR 材質、`KHR_materials_clearcoat`、Morph Targets、多骨架蒙皮動畫，以及零 WASM 膨脹之內嵌貼圖原生解碼橋接（`loadGltfWithTextures`） |
| **OGRE `.material`** | [ogre_material_parser.rs](file:///Users/eddylam/.gemini/antigravity/scratch/ogre-web-mobile/crates/ogre-assets/src/ogre_material_parser.rs) | 採用統一詞法器 [ogre_lexer.rs](file:///Users/eddylam/.gemini/antigravity/scratch/ogre-web-mobile/crates/ogre-assets/src/ogre_lexer.rs)，同時支援多行與單行 `{ ... }` 語法；轉譯 `diffuse`、`specular`、`emissive`、`clearcoat`、`cull_hardware none`、`scene_blend`、`alpha_rejection`、`depth_write` 與 `texture_unit` |
| **OGRE `.mesh.xml` 與二進位 `.mesh`** | [ogre_xml_parser.rs](file:///Users/eddylam/.gemini/antigravity/scratch/ogre-web-mobile/crates/ogre-assets/src/ogre_xml_parser.rs) / [ogre_binary_mesh.rs](file:///Users/eddylam/.gemini/antigravity/scratch/ogre-web-mobile/crates/ogre-assets/src/ogre_binary_mesh.rs) | 支援經典 `MeshSerializer_v1.100` 區塊與 XML 子網格幾何、法線與 UV |
| **OGRE DotScene（`.scene`）** | [ogre_xml_parser.rs](file:///Users/eddylam/.gemini/antigravity/scratch/ogre-web-mobile/crates/ogre-assets/src/ogre_xml_parser.rs) | 支援巢狀 `<node>` 位置 / 旋轉 / 縮放與 `<entity>` 材質名稱對映 |
| **OGRE `.skeleton.xml` 與二進位 `.skeleton`** | [ogre_skeleton.rs](file:///Users/eddylam/.gemini/antigravity/scratch/ogre-web-mobile/crates/ogre-assets/src/ogre_skeleton.rs) | 支援骨骼階層重建、逆綁定矩陣計算與關鍵幀動畫載入 |
| **OGRE `.particle`** | [ogre_particle.rs](file:///Users/eddylam/.gemini/antigravity/scratch/ogre-web-mobile/crates/ogre-assets/src/ogre_particle.rs) | 支援 `particle_system`、`quota`、`emitter` 與 `affector`（`LinearForce`）腳本，同時相容多行與單行語法 |
| **OGRE `.compositor`** | [ogre_compositor.rs](file:///Users/eddylam/.gemini/antigravity/scratch/ogre-web-mobile/crates/ogre-assets/src/ogre_compositor.rs) | 支援 `shadows`、`tone_mapping`、`fxaa`、`exposure`、`bloom_intensity`、`ibl_intensity` 與 `environment` 宣告 |
| **KTX2（`.ktx2`）與 Radiance HDR（`.hdr`）** | [texture.rs](file:///Users/eddylam/.gemini/antigravity/scratch/ogre-web-mobile/crates/ogre-assets/src/texture.rs) / [ibl.rs](file:///Users/eddylam/.gemini/antigravity/scratch/ogre-web-mobile/crates/ogre-render/src/ibl.rs) | 支援 KTX2 Level-Index 與 BC7 / ETC2 / ASTC 硬體壓縮直傳；支援未壓縮與 RLE Radiance `.hdr` 動態預濾波環境貼圖 |

---

## 三、 架構差異與遷移注意事項

### 1. 記憶體模型與所有權（無裸指標）
1. Classic OGRE 直接在堆積配置 `SceneNode*` 與 `Entity*`，容易在刪除父節點後誤用懸垂指標。
2. OgreWM 所有場景物件皆回傳 64-bit 世代 Handle（`index` + `generation`）。物件刪除後，舊 Handle 操作會回傳明確錯誤，不會造成記憶體崩潰。

### 2. 非同步初始化與主執行緒卸載（Web）
1. WebGPU / WebGL 2 裝置請求屬於非同步操作，必須透過 `await OgreRoot.create({ canvas })` 初始化。
2. 若主執行緒 UI 負載高，可改用 `OgreOffscreenWorkerClient` 與 `attachOgreWorkerHost` 將 `OffscreenCanvas` 轉交專用 Web Worker 執行渲染迴圈。

### 3. 行動端 Surface 生命週期（iOS / Android）
1. iOS 不可在背景狀態提交 Metal Command Buffer；`OgreMetalView` 已自動監聽 `willResignActive` / `didBecomeActive` 並透過 `SurfaceLifecycleState` 狀態機阻斷背景提交。
2. Android 不可在單一 `wgpu::Instance` 同時啟用 Vulkan 與 GLES（會導致 `VK_ERROR_NATIVE_WINDOW_IN_USE_KHR`），且必須於 `surfaceDestroyed` 卸載 Surface 並釋放 `ANativeWindow*`；使用 `:ogre-sdk` 的 `OgreSurfaceView` 即可自動遵守此契約。

### 4. 固定功能管線與著色器遷移
1. OgreWM 移除所有固定功能管線（Fixed-Function Pipeline），統一採用 WGSL 單一來源並由 `wgpu` / `naga` 轉譯至各平台原生著色器語言。
2. 既有的 Blinn-Phong `.material` 腳本可直接透過 `loadOgreMaterialScript` 轉譯為 Metallic-Roughness PBR 參數，無需手動重寫所有材質檔。
