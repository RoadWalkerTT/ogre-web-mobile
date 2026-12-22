# OgreWM API 參考手冊（v0.8.0）

本文件彙整 Web TypeScript SDK（`@ogre-wm/sdk`）、框架封裝 / Web Worker / WebXR 模組，以及行動端原生 FFI（iOS Swift / Android Kotlin）的公開介面。

---

## 一、 Web TypeScript SDK（`@ogre-wm/sdk`）

### 1. `OgreRoot`
* `static async create(options: EngineOptions): Promise<OgreRoot>`：自動偵測 WebGPU 並優先載入輕量 `wasm-webgpu`（< 400 KB gzip）；不支援時自動降級載入 `wasm-webgl`。
* `getSceneManager(): SceneManager`：取得主場景管理器。
* `setCameraPosition(x, y, z)` / `setCameraTarget(x, y, z)`：控制主相機位置與注視目標。
* `setClearColor(r, g, b, a)`：設定背景清除色。
* `setCompositor(options: CompositorOptions)`：即時切換 3 級聯 CSM 陰影、ACES Tone Mapping、Exposure、Bloom、FXAA、IBL 強度與 HDRI 環境預設（`"studio" | "sunset" | "night"`）。
* `loadHdrEnvironment(bytes: Uint8Array)`：即時上傳自訂 Radiance `.hdr` 環境貼圖並於 GPU 重建 5 層預濾波 Mipmap。
* `setDebugDraw({ wireframeAabb, lightGizmos })`：開關世界空間實體 AABB 線框與光源方向除錯 Gizmo。
* `resize(width, height)`：同步更新 Surface 與相機長寬比。
* `renderOneFrame(): FrameStats` / `startRenderingLoop(onFrame?)` / `stopRenderingLoop()`：執行單幀或啟動 / 停止 `requestAnimationFrame` 主迴圈。

### 2. `SceneManager` 與 `SceneNode`
* `getRootSceneNode(): SceneNode`：取得永久根節點（Handle `0n`）。
* `node.createChildSceneNode(name)`：建立子節點並繼承父節點轉換矩陣。
* `node.setPosition(x, y, z)` / `translate(dx, dy, dz)` / `setRotationEuler(pitch, yaw, roll)` / `setScale(sx, sy, sz)`：操作區域轉換，於底層 DOD SoA 緩衝批次更新。
* `node.attachNewEntity(name, meshId, materialId): Entity`：建立並掛載可視實體。
* `setEntityMaterial(entityHandle, materialId)` / `setEntityCastShadows(entityHandle, castShadows)`：動態更換材質或控制實體是否參與 CSM 陰影投射。
* `loadGltf(bytes, parent?)` / `async loadGltfWithTextures(bytes, parent?)`：解析 `.glb` / 內嵌 `.gltf` 階層、PBR / Clearcoat 材質、多骨架動畫；`loadGltfWithTextures` 會自動透過瀏覽器原生 `createImageBitmap` 解碼所有內嵌影像並更新對應 GPU 貼圖槽位。
* `loadOgreMaterialScript(script)`：以統一詞法器解析單行或多行 OGRE `.material` 腳本並轉譯為 PBR 材質。
* `loadOgreMeshXml(xml)` / `loadOgreBinaryMesh(bytes)` / `loadOgreDotSceneXml(xml, parent?)`：載入經典 OGRE 網格與 DotScene 階層。
* `loadOgreSkeletonXml(xml)` / `loadOgreCompositorScript(script)` / `loadOgreParticleScript(script, x, y, z, materialId)`：載入經典 OGRE 骨骼、後處理與 DOD 粒子系統腳本。
* `spawnSkinnedBeam(x, y, z, materialId, parent?)`：於獨立動態 GPU 骨架槽位（`1..N`）生成 3 關節程序蒙皮測試體。
* `playAnimation(clipIndex, blendDurationSec?)` / `stepAnimation(dtSec)`：播放或跨片段 Cross-Fade 骨骼動畫，並逐骨架上傳 GPU 關節調色盤。
* `stepParticles(dtSec)` / `addPhysicsBody(node, y, halfHeight?)` / `stepPhysics(dtSec)`：推進 DOD 粒子系統與解耦物理世界並回寫場景節點。
* `pickEntityAtScreen(normX, normY): RayPickHit | null`：由正規化螢幕座標投射 3D 射線並回傳最近命中實體與距離。
* `uploadTextureRgba(...)` / `uploadImageBitmap(...)` / `loadTextureFromUrl(url, srgb?)` / `loadKtx2Texture(name, bytes)` / `bindMaterialTextures(...)`：紋理載入與 PBR 貼圖插槽綁定。
* `spawnInstancedGrid(side, spacing, materialId, parent?)`：批次產生實例化立方體陣列（單一 GPU Draw Call）。
* `gcUnusedGpuResources(): number`：主動釋放未被引用的 GPU 網格與紋理 VRAM 資源。

### 3. 相機、框架封裝、Web Worker 與 WebXR
* `OrbitCameraController`：滑鼠拖曳、滾輪縮放與雙指捏合軌道相機。
* `@ogre-wm/sdk/adapters/react`（`mountOgreForReact`）與 `@ogre-wm/sdk/adapters/vue`（`mountOgreForVue` / `createOgreVueDirective`）：無額外執行期依賴之框架生命週期掛載封裝。
* `@ogre-wm/sdk/worker`（`OgreOffscreenWorkerClient`、`supportsOffscreenCanvas`）與 `@ogre-wm/sdk/worker-host`（`attachOgreWorkerHost`）：將 `OffscreenCanvas` 轉交專用 Web Worker 執行 `WasmOgreEngine.create_with_offscreen_canvas` 渲染迴圈。
* `@ogre-wm/sdk/xr`（`WebXrController`）：封裝 `immersive-vr` / `immersive-ar` WebXR 會話偵測與生命週期控制。

---

## 二、 行動端原生介面（`ogre-mobile`）

### 1. iOS（Swift / SPM `OgreMobile`）
透過根目錄 [Package.swift](file:///Users/eddylam/.gemini/antigravity/scratch/ogre-web-mobile/Package.swift) 與 C 標頭 [OgreMobile.h](file:///Users/eddylam/.gemini/antigravity/scratch/ogre-web-mobile/apps/mobile-shell/ios/OgreMobile.h) 提供 `OgreMetalView` 與 `OgreMobileEngine`（Metal 後端）：
* 生命週期與視口：`attach(view:width:height:)`、`pause()`、`resume()`、`detachSurface()`、`resize(logicalWidth:logicalHeight:dpr:)`。
* 相機與互動：`orbitCamera(deltaYaw:deltaPitch:zoomDelta:)`、`pickScreenPoint(normX:normY:)`、`onFrameStats`、`onEntityPicked`。
* 資產與渲染：`loadGltf(data:)`、`pendingImageCount()`、`replaceTextureRgba(...)`、`loadOgreMaterial(script:)`、`loadOgreCompositor(script:)`、`loadOgreParticle(script:x:y:z:materialId:)`、`loadHdrEnvironment(data:)`、`loadKtx2Texture(data:)`、`setEnvironmentPreset(_:)`、`playAnimation(clipIndex:blendDurationSec:)`、`setDebugDraw(wireframeAabb:lightGizmos:)`、`gcGpuResources()`。

### 2. Android（Kotlin / JNI `:ogre-sdk` 多 ABI `.aar`）
透過 `org.ogrewm.mobile.OgreSurfaceView`（[OgreSurfaceView.kt](file:///Users/eddylam/.gemini/antigravity/scratch/ogre-web-mobile/apps/mobile-shell/android/ogre-sdk/src/main/java/org/ogrewm/mobile/OgreSurfaceView.kt)）經由 [android_jni.rs](file:///Users/eddylam/.gemini/antigravity/scratch/ogre-web-mobile/crates/ogre-mobile/src/android_jni.rs) 綁定 `ANativeWindow*` 與單一後端順序探測（Vulkan 優先、OpenGL ES 3.0 降級）：
* 完整對齊上述生命週期（`onActivityPause` / `onActivityResume` / `releaseEngine`）、觸控與拾取（`onEntityPicked` / `pickScreenPoint`）、環境與動畫（`setEnvironmentPreset` / `playAnimation`）、glTF 與貼圖替換（`loadGltf` / `pendingImageCount` / `replaceTextureRgba` / `loadHdrEnvironment` / `loadKtx2Texture`）、OGRE 腳本（`loadOgreMaterial` / `loadOgreCompositor` / `loadOgreParticle`），以及 `setDebugDraw` 與 `gcGpuResources`。
