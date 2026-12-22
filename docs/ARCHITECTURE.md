# OgreWM 系統架構設計書

## 一、 設計目標與非目標

### 1. 核心目標
1. **單一核心覆蓋 Web 與 Mobile**：以 Rust 搭配 `wgpu` 實作唯一渲染與場景引擎核心，消除雙套程式碼維護成本。
2. **熟悉且低門檻的 OGRE 開發模型**：在 TypeScript 層提供經典 OGRE 物件導向 API（`OgreRoot`、`SceneManager`、`SceneNode`、`Entity`、`Camera`、`Light`）。
3. **現代 DOD 與 PBR 內部管線**：內部借鏡 Ogre-Next 設計，將轉換矩陣與渲染實例儲存於連續記憶體（SoA），減少 CPU 快取失誤與跨 WASM 邊界呼叫次數。
4. **資產平滑遷移**：優先支援 glTF 2.0，並提供 OGRE `.material` 腳本解析轉譯器，降低既有 OGRE 資產遷移成本。

### 2. 非目標（第一階段明確排除）
1. 不支援固定功能管線（Fixed-Function Pipeline）與 Direct3D 9 / OpenGL ES 2.0。
2. 不內建物理引擎、音訊引擎與 UI 系統（維持 OGRE「專注渲染引擎」的邊界定位）。
3. 不追求 100% 二進位 ABI 相容於 C++ `OGRECave/ogre`。

---

## 二、 分層架構圖

```text
+-------------------------------------------------------------------+
|                      應用程式與開發者介面層                         |
|  Web: @ogre-wm/sdk (TypeScript OOP API)                           |
|  iOS: Swift OgreMetalView   |   Android: Kotlin OgreSurfaceView   |
+-----------------------------+-------------------------------------+
                              |
            wasm-bindgen (JS) | C-ABI / UniFFI (Native)
                              v
+-------------------------------------------------------------------+
|                        平台橋接層                                  |
|         crates/ogre-wasm       |        crates/ogre-mobile        |
+--------------------------------+----------------------------------+
                                 |
                                 v
+-------------------------------------------------------------------+
|                        Rust 引擎核心層                             |
|                                                                   |
|  +------------------+  +------------------+  +-----------------+  |
|  |   crates/        |  |   crates/        |  |   crates/       |  |
|  |   ogre-core      |  |   ogre-assets    |  |   ogre-render   |  |
|  |                  |  |                  |  |                 |  |
|  | - GenerationId   |  | - glTF 2.0 Loader|  | - wgpu Backend  |  |
|  | - Transform SoA  |  | - .material AST  |  | - RenderQueue   |  |
|  | - SceneManager   |  | - PBR Material   |  | - WGSL PBR      |  |
|  | - Camera/Light   |  | - MeshData       |  | - WebGL2 Fallback| |
|  +------------------+  +------------------+  +-----------------+  |
+-------------------------------------------------------------------+
                                 |
                                 v
+-------------------------------------------------------------------+
|                       底層圖形 API（由 wgpu 轉譯）                  |
|   WebGPU (Web) | WebGL 2 (Web 降級) | Metal (iOS) | Vulkan (Android)|
+-------------------------------------------------------------------+
```

---

## 三、 核心模組職責與資料流

### 1. `ogre-core`：世代索引與 SoA 場景圖
1. **Handle 設計**：所有 `SceneNode`、`Entity`、`Camera`、`Light` 對外皆以輕量 64-bit `Handle`（32-bit `index` + 32-bit `generation`）識別，避免跨 WASM / FFI 邊界傳遞原始指標，同時杜絕懸垂參照（Use-After-Free）。
2. **SoA 轉換儲存（`TransformStorage`）**：
   * 平行陣列儲存 `local_positions`、`local_rotations`、`local_scales`、`world_matrices`、`parents`、`dirty_flags`。
   * 每幀呼叫 `SceneManager::update_scene_graph()` 時，依拓樸順序批次計算髒節點（Dirty Node）的世界矩陣，與 Ogre-Next DOD 思路一致。
3. **經典 OGRE 語意對映**：
   * `SceneManager::root_scene_node()` 永遠對應索引 `0` 之根節點。
   * 支援父子節點掛載（`create_child_scene_node`）、相對位移（`translate`）、旋轉（`rotate`）、縮放（`scale`）與物件附加（`attach_entity`）。

### 2. `ogre-assets`：統一資產中立表示（IR）
1. 所有外部資產載入後均正規化為統一的 `MeshData`（標準化交錯頂點：位置、法線、UV、切線）與 `PbrMaterial`（對齊 glTF 2.0 Metallic-Roughness 與 Ogre-Next `HlmsPbs` 語意）。
2. **glTF 2.0 載入器**：解析 `.glb` / `.gltf` 緩衝與材質參數。
3. **OGRE `.material` 解析轉譯器**：將經典 OGRE `material -> technique -> pass` 中的 `diffuse`、`specular`、`emissive`、`ambient` 參數轉換為近似 PBR `base_color`、`roughness` 與 `emissive_factor`。

### 3. `ogre-render`：零邏輯耦合渲染管線
1. **資料提取階段（Extract）**：每幀從 `SceneManager` 的連續記憶體緩衝提取可視 `DrawItem` 清單（包含 `world_matrix`、`mesh_handle`、`material_handle`），並依材質與距離排序。
2. **後端降級矩陣**：
   * Web 環境：優先初始化 `wgpu::Backends::BROWSER_WEBGPU`；若瀏覽器不支援 WebGPU，自動降級至 `wgpu::Backends::GL`（WebGL 2）並套用 `wgpu::Limits::downlevel_webgl2_defaults()`。
   * iOS 環境：強制鎖定 `wgpu::Backends::METAL`。
   * Android 環境：優先 `wgpu::Backends::VULKAN`，舊裝置降級至 `wgpu::Backends::GL`（OpenGL ES 3.0）。

### 4. `@ogre-wm/sdk`（TypeScript 層）
1. 封裝 `wasm-bindgen` 產生的扁平 Handle 呼叫，還原為 Web 開發者熟悉的經典 OGRE 物件介面（`root.createSceneManager()`、`node.createChildSceneNode()`、`node.setPosition(x, y, z)`）。
2. 提供 Mock / Software Fallback 模式或完整型別契約，方便在尚未編譯 WASM 前進行單元測試與介面驗證。

---

## 四、 跨邊界效能與風險控管

1. **減少 WASM 邊界往返**：批次轉換更新與矩陣乘法全數留於 Rust 執行，JS 端僅在狀態變更時發送數值指令，不在熱迴圈內逐一讀取矩陣。
2. **WASM 體積預算**：Release 模式啟用 `opt-level = "z"`、`lto = true` 與 `wasm-opt -Oz`，將核心 gzip 體積控制在目標門檻（1 MB 以內）以保障行動端瀏覽器載入速度。
3. **WebGL 2 限制防呆**：WGSL 著色器遵守 WebGL 2 統一緩衝對齊規則（16-byte alignment）與最多 16 組紋理取樣限制，避免 Naga 轉譯 GLSL 時發生執行期失敗。
