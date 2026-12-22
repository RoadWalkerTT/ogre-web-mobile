# OgreWM API 參考手冊

本文件彙整 Web TypeScript SDK（`@ogre-wm/sdk`）、Rust 核心 crate 與行動端原生 FFI 的主要公開介面。

---

## 一、 Web TypeScript SDK（`@ogre-wm/sdk`）

### 1. `OgreRoot`
* `static async create(options: EngineOptions): Promise<OgreRoot>`：自動偵測 WebGPU 並優先載入輕量 `wasm-webgpu`（201.7 KB gzip）；不支援時自動降級載入 `wasm-webgl`。
* `getSceneManager(): SceneManager`：取得主場景管理器。
* `setCameraPosition(x, y, z)` / `setCameraTarget(x, y, z)`：控制主相機位置與注視目標。
* `setClearColor(r, g, b, a)`：設定背景清除色。
* `setCompositor(options: CompositorOptions)`：即時切換陰影、ACES Tone Mapping、Exposure、Bloom、FXAA 與 HDRI 環境預設（`"studio" | "sunset" | "night"`）。
* `resize(width, height)`：同步更新 Surface 與相機長寬比。
* `startRenderingLoop(onFrame?)` / `stopRenderingLoop()`：啟動或停止 `requestAnimationFrame` 主迴圈。

### 2. `SceneManager` 與 `SceneNode`
* `getRootSceneNode(): SceneNode`：取得永久根節點（Handle `0n`）。
* `node.createChildSceneNode(name)`：建立子節點並繼承父節點轉換矩陣。
* `node.setPosition(x, y, z)` / `translate(dx, dy, dz)` / `setRotationEuler(pitch, yaw, roll)` / `setScale(sx, sy, sz)`：操作區域轉換，於底層 DOD SoA 緩衝批次更新。
* `node.attachNewEntity(name, meshId, materialId): Entity`：建立並掛載可視實體。
* `loadGltf(bytes, parent?)`：解析 `.glb` / 內嵌 `.gltf` 並將節點樹、網格與 PBR 材質直接實例化入場景。
* `loadOgreMaterialScript(script)`：解析經典 OGRE `.material` 腳本並轉譯為 PBR 材質。
* `loadOgreMeshXml(xml)` / `loadOgreBinaryMesh(bytes)`：解析經典 OGRE `.mesh.xml` 或二進位 `.mesh` 檔案。
* `loadOgreDotSceneXml(xml, parent?)`：解析 OGRE DotScene `.scene` 階層並實例化入場景。
* `uploadTextureRgba(name, width, height, rgbaBytes, srgb?)` / `uploadImageBitmap(name, bitmap, srgb?)` / `loadTextureFromUrl(url, srgb?)`：將圖片上傳至 GPU 紋理快取。
* `bindMaterialTextures(materialId, { albedo, normal, orm, emissive })`：綁定 PBR 貼圖插槽。
* `spawnInstancedGrid(side, spacing, materialId, parent?)`：批次產生實例化立方體陣列（共享單一 Draw Call）。

### 3. `OrbitCameraController`
* `new OrbitCameraController(root, element, options?)`：自動掛載滑鼠拖曳、滾輪縮放與雙指捏合手勢。
* `reset(yaw?, pitch?, distance?)` / `dispose()`：重設視角或釋放事件監聽。

---

## 二、 行動端原生介面（`ogre-mobile`）

* **iOS（Swift / SPM）**：透過根目錄 [Package.swift](file:///Users/eddylam/.gemini/antigravity/scratch/ogre-web-mobile/Package.swift) 引入 `OgreMobile`，直接使用 `OgreMetalView` 或 `OgreMobileEngine`（底層自動對接 [OgreMobile.h](file:///Users/eddylam/.gemini/antigravity/scratch/ogre-web-mobile/apps/mobile-shell/ios/OgreMobile.h) 與 Metal 後端）。
* **Android（Kotlin / JNI）**：載入 `libogre_mobile.so`，透過 `org.ogrewm.mobile.OgreSurfaceView` 經由 [android_jni.rs](file:///Users/eddylam/.gemini/antigravity/scratch/ogre-web-mobile/crates/ogre-mobile/src/android_jni.rs) 自動轉換 `Surface -> ANativeWindow*` 並串接 Vulkan / OpenGL ES 3.0 後端。
