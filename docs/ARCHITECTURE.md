# OgreWM 系統架構設計書（v1.3.0）

[English](ARCHITECTURE.en.md) · **繁體中文** · [简体中文](ARCHITECTURE.zh-Hans.md)　|　[文件目錄](README.md)

## 一、 設計目標與邊界

### 1. 核心目標
1. **單一核心覆蓋 Web 與 Mobile**：以 Rust 搭配 `wgpu` 實作唯一渲染與場景引擎核心，統一輸出 WebGPU、WebGL 2、iOS Metal 與 Android Vulkan / GLES 3.0。
2. **熟悉且低門檻的 OGRE 開發模型**：在 TypeScript / Swift / Kotlin 層維持經典 OGRE 概念（`OgreRoot`、`SceneManager`、`SceneNode`、`Entity`、`Camera`、`Light`）。
3. **現代 DOD 與 PBR 內部管線**：內部借鏡 Ogre-Next，將轉換矩陣、視錐裁剪、距離 LOD、GPU Instancing 與粒子模擬置於 SoA 連續記憶體，消除 GC 停頓與跨邊界往返開銷。
4. **資產平滑遷移**：以 glTF 2.0 與 KTX2 為一等公民，同時透過統一大括號詞法器相容經典 OGRE `.material`、`.mesh`、`.scene`、`.skeleton`、`.particle` 與 `.compositor`。

### 2. 明確排除項目
1. 不支援固定功能管線（Fixed-Function Pipeline）與 Direct3D 9 / OpenGL ES 2.0。
2. 維持引擎輕量化邊界：核心不強制捆綁重量級物理引擎（核心僅提供解耦 `PhysicsWorld` Trait 與零依賴內建 `SimplePhysicsWorld`，另提供可選獨立外掛套件 `crates/ogre-physics-rapier`）與 UI 框架。
3. 不追求二進位 C++ ABI 相容於 `OGRECave/ogre`。

---

## 二、 分層架構圖

```text
+-------------------------------------------------------------------------+
|                        應用程式與開發者介面層                             |
|  Web: @ogre-wm/sdk (TS OOP / React & Vue / Worker Client+Host / WebXR)  |
|  iOS: Swift OgreMetalView (SPM)  |  Android: Kotlin OgreSurfaceView AAR |
+----------------------------------+--------------------------------------+
                                   |
        wasm-bindgen (Canvas /     |  C-ABI (iOS) / JNI ANativeWindow
        OffscreenCanvas Worker)    |  (Android arm64-v8a 16KB + armeabi-v7a)
                                   v
+-------------------------------------------------------------------------+
|                            平台橋接層                                    |
|            crates/ogre-wasm       |       crates/ogre-mobile            |
+-----------------------------------+-------------------------------------+
                                    |
                                    v
+-------------------------------------------------------------------------+
|                           Rust 引擎核心層                                |
|                                                                         |
|  +--------------------+  +--------------------+  +-------------------+  |
|  | crates/ogre-core   |  | crates/ogre-assets |  | crates/ogre-render|  |
|  |                    |  |                    |  |                   |  |
|  | - 64-bit Handle    |  | - glTF 2.0 + KHR   |  | - 4-Tile CSM+Spot |  |
|  | - Transform SoA    |  | - KTX2 + opt Zstd  |  | - Multi-Skin Pool |  |
|  | - Frustum + LOD    |  | - Unified Lexer    |  | - Skybox + IBL    |  |
|  | - 3D Raycast Pick  |  | - OGRE .material/  |  | - MSAA 4x + Morph |  |
|  | - PhysicsWorld     |  |   .mesh/.skeleton/ |  | - GpuTimer + SSIM |  |
|  |   (+ opt Rapier)   |  |   .particle/.comp  |  | - Kawase/ACES/FXAA|  |
|  +--------------------+  +--------------------+  +-------------------+  |
+-------------------------------------------------------------------------+
                                    |
                                    v
+-------------------------------------------------------------------------+
|                      底層圖形 API（由 wgpu 轉譯）                         |
|  WebGPU (Web) | WebGL 2 (Web 降級) | Metal (iOS) | Vulkan/GLES (Android)|
+-------------------------------------------------------------------------+
```

---

## 三、 核心模組與渲染管線設計

### 1. `ogre-core`：世代索引、SoA 場景圖、LOD 與射線拾取
1. **64-bit 世代 Handle**：所有 `SceneNode`、`Entity`、`Camera`、`Light` 以 32-bit `index` + 32-bit `generation` 識別，徹底杜絕跨語言邊界之 Use-After-Free。
2. **SoA 轉換儲存與批次裁剪**：每幀依拓樸順序批次計算髒節點世界矩陣，再以 Gribb-Hartmann 六平面視錐裁剪與相機距離 LOD（`LodLevel`）抽出可視實例。
3. **3D 射線拾取與解耦物理**：提供 `Camera::screen_point_to_ray` 與 AABB Slab 相交測試；`PhysicsWorld` Trait 允許外部替換任意物理引擎並透過 `sync_to_scene` 寫回節點轉換。

### 2. `ogre-assets`：統一資產中立表示與 OGRE 詞法器
1. **零軟體影像解碼器設計**：`gltf_loader.rs` 提取 `KHR_materials_clearcoat`、`KHR_materials_unlit`、四槽位 `KHR_texture_transform`（有效座標集僅限 `TEXCOORD_0`，其他 UV 座標選擇會明確拒絕）、顯式頂點 `TANGENT`、Morph Targets、多骨架與內嵌影像原始位元組，將 PNG / JPEG / WebP 解碼委派至平台原生介面（Web `createImageBitmap`、iOS `UIImage`、Android `BitmapFactory`），避免 WASM 體積膨脹；可選 Feature `ktx2-transcode`（預設關閉）額外提供純 Rust `ruzstd` KTX2 串流解壓。
2. **統一大括號詞法器（`ogre_lexer.rs`）**：以單一串流詞法器驅動 `.material`、`.particle` 與 `.compositor` 解析器，同時支援傳統多行與單行 `{ ... }` 語法。

### 3. `ogre-render`：多通道 PBR 與後處理管線
1. **Pass 1：4 分區 CSM + 聚光燈陰影圖集（`2048 x 512` `Depth32Float`）**：於單一 `RenderPass` 內透過動態偏移 `ShadowCascadeUniform` 與 `set_viewport` 繪製方向光 3 級聯（分區 0..2）與首盞聚光燈透視陰影（分區 3），略過 `cast_shadows == false` 批次，並於片元著色器執行 3x3 PCF 與 15% 級聯邊界平滑混合。
2. **Pass 2：Cook-Torrance GGX PBR、HDRI Skybox、可選 MSAA 4x 與除錯疊層**：
   * `u_skin` 採動態偏移多骨架調色盤緩衝（槽位 `0` 為單位矩陣，槽位 `1..N` 為獨立角色骨架，自動倍增擴容），批次器依 `(material_id, mesh_id, skin_index, cast_shadows)` 分群減少狀態切換。
   * 支援非均勻縮放法線矩陣（`cofactor_mat3` Inverse-Transpose）、13-bit 八面體封裝顯式頂點 `TANGENT`（於 `@location(9) color_tangent: vec4<f32>` 維持 WebGL 2 16 屬性上限）、`KHR_materials_unlit`、四槽位 `KHR_texture_transform`（有效座標集僅限 `TEXCOORD_0`，其他 UV 座標選擇會明確拒絕）、PBR Clearcoat、Double-Sided 專用管線、Split-Sum HDRI IBL + HDRI Skybox 背景（`skybox.wgsl`）、執行期可選 MSAA 4x（WebGL 2 自動降級 1x），以及透明物件由遠至近排序 Pass 與世界空間 `LineList` 除錯疊層。
3. **Pass 3：Compositor 與 Dual Kawase Bloom 後處理**：將 HDR 離屏紋理（`Rgba16Float`，WebGL 2 自動降級 `Rgba8Unorm`）經由多級 Dual Kawase Bloom（`bloom.wgsl`）、FXAA 與 ACES Filmic Tone Mapping 輸出至目標 Surface，並於支援 `TIMESTAMP_QUERY` 之後端（WebGPU / Metal / Vulkan）經由 `GpuTimer` 回報各通道毫秒耗時。
4. **顯存生命週期管理**：提供 `unload_mesh`、`unload_texture` 與 `gc_unused_resources` 主動回收未引用 VRAM。

---

## 四、 跨平台效能與穩定性控管

1. **雙 WASM 套件與體積卡關**：`wasm-webgpu`（純 WebGPU）維持於 400 KB gzip 門檻內，無 WebGPU 瀏覽器才按需載入 `wasm-webgl`。
2. **Web Worker 渲染隔離**：透過 `PbrRenderer::from_offscreen_canvas` 與 `attachOgreWorkerHost`，將場景更新與 GPU 命令編碼移出主 UI 執行緒。
3. **行動端安全狀態機**：
   * iOS 透過 `SurfaceLifecycleState` 於 `willResignActive` 立即阻斷 Metal 提交，防止背景崩潰。
   * Android 強制單一後端順序探測（`VulkanOnly -> WebGl2Fallback`），防止 `ANativeWindow` 同時連接 Vulkan 與 EGL 觸發 `VK_ERROR_NATIVE_WINDOW_IN_USE_KHR`，並以 `16 KB` 分頁對齊連結 `arm64-v8a` 滿足 Android 15+ 規範。
