# Changelog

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
