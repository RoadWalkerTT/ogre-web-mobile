# OgreWM API 參考手冊

[English](API.en.md) · **繁體中文** · [简体中文](API.zh-Hans.md)　|　[文件目錄](README.md)

本文件彙整 Web TypeScript SDK（`@ogre-wm/sdk`）、框架封裝 / Web Worker / WebXR 模組，以及行動端原生 FFI（iOS Swift / Android Kotlin）的公開介面。

---

## 一、 Web TypeScript SDK（`@ogre-wm/sdk`）

### 1. `OgreRoot`
* `static async create(options: EngineOptions): Promise<OgreRoot>`：自動偵測 WebGPU 並優先載入輕量 `wasm-webgpu`（< 400 KB gzip）；不支援時自動降級載入 `wasm-webgl`。
* `getSceneManager(): SceneManager`：取得主場景管理器。
* `setCameraPosition(x, y, z)` / `setCameraTarget(x, y, z)`：控制主相機位置與注視目標。
* `setClearColor(r, g, b, a)`：設定背景清除色。
* `setCompositor(options: CompositorOptions)`：即時切換 3 級聯 CSM 與聚光燈透視陰影、ACES Tone Mapping、Exposure、多級 Dual Kawase Bloom、FXAA、IBL 強度、HDRI Skybox 背景（`skyboxEnabled` / `skyboxRoughness`）、可選 MSAA 4x（`msaaSamples: 1 | 4`，WebGL 2 自動降級 1x）與 HDRI 環境預設（`"studio" | "sunset" | "night"`）。
* `setShadowReceiverCulling(enabled: boolean): boolean` 在所有不透明剛性物件都超出最近一級陰影的取樣範圍時，省略該級的繪製。預設開啟，傳入 false 可擷取完整三級陰影。渲染器無法使用或不支援時回傳 false。
* `setGpuProfilingEnabled(enabled: boolean): boolean` / `getGpuTimings(): GpuPassTimings | null` / `getResourceStats(): EngineResourceStats`：開關 WebGPU `TIMESTAMP_QUERY` 分段耗時剖析（Pre-Skinning / Shadow / Scene / PostProcess），並查詢常駐資源數量、位元組與生效 MSAA 倍率。
* `getGpuProfile(): GpuProfile | null` 會從同一個非同步樣本讀出原有四項耗時、`mainMs`、`visibilityMs`、`bloomMs`、`preSkinRecorded` 和累計的 `skippedFrames`。舊版橋接或尚未收到樣本時回傳 `null`。程序式渲染器的 `profiler.latest?.gpu` 也會在支援時提供這些額外欄位。場景計時包含可見性運算。泛光計時從預濾開始，至加法上採樣結束。最後合成另記為 `postMs`。跳過可見性運算或泛光時，該欄位為 `null`，有執行但低於時鐘解析度時可為零。各項耗時可能重疊，不能直接相加推算 FPS。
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
* `loadGltf(bytes, parent?)` / `async loadGltfWithTextures(bytes, parent?, options?)` / `async loadGltfWithTexturesDetailed(bytes, parent?, options?)`：解析 `.glb` / 內嵌 `.gltf` 階層、PBR / Clearcoat 材質、稀疏多骨架動畫；`loadGltfWithTextures` 預設採 Fail-Closed 策略僅允許 PNG / JPEG / WebP / GIF 等可標頭預檢格式（未知格式須顯式設定 `allowUnknownImageFormats: true` 方能解碼），搭配引擎級解碼預算與瀏覽器原生 `createImageBitmap` 解碼；於 `strictTextures: true` 失敗時預設透過匯入所有權紀錄（`rollback_gltf_import`）完整回滾本次匯入之場景節點、實體、未共用之網格／材質／紋理／骨架與精確常駐位元組計數（可透過 `rollbackOnTextureError: false` 停用）。
* `setResidentAssetBudgetBytes(maxBytes)` / `getResidentAssetBytes()` / `getResidentDecodedTextureBytes()` / `getActiveMeshCount()` / `getActiveTextureCount()` / `destroyNodeSubtree(nodeHandle)`：設定與查詢跨匯入共用之引擎常駐資產位元組上限（解析期與常駐累計聯合控管，預設 `256 MiB`），查詢實際存活資源池計數，或迭代移除指定子樹並於整筆匯入節點完全失效時回收未共用資源。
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

只改材質時，向 `updateInstances` 傳入受影響物件的控制代碼和材質編號即可，保留未更改的變換。排序後，可見實例的位置仍可能改變。可用以下方法量度資料傳輸。

* `setInstanceRelocation(true)` 讓 WebGPU 和 WebGL 2 在裝置上複製上幀連續移位的實例，保留繪製順序。預設關閉，未支援時回傳 false。傳入 false 可釋放暫存緩衝區。
* `getInstanceUploadStats()` 的 `changedInstances`、`uploadedBytes`、`writes` 分別表示上一個渲染幀改變的可見實例數、主機上傳位元組和寫入次數。
* `getInstanceCopyStats()` 回傳 `relocatedInstances`、`copiedBytes` 和 `copies`，表示重用的實例數、裝置複製位元組和複製次數，包含進出暫存緩衝區的兩段複製。舊版橋接層回傳零。啟用前請一併比較主機流量和末幀等候時間。

單面、不透明的剛性場景使用正交陰影時，WebGL 2 可用三組屬性傳送仿射變換。聚光燈透視陰影或非仿射變換會選用完整格式。大型網格的形變完全由 GPU 運算時，WebGPU 和 WebGL 2 可加用共用的深度索引，彩色繪圖保留原始索引。CPU 修改頂點後，所有共用該緩衝區的網格都會停止共用接縫上的深度頂點。

### 3. 相機、框架封裝、Web Worker 與 WebXR
* `OrbitCameraController`：滑鼠拖曳、滾輪縮放與雙指捏合軌道相機。
* `@ogre-wm/sdk/adapters/react`（`mountOgreForReact`）與 `@ogre-wm/sdk/adapters/vue`（`mountOgreForVue` / `createOgreVueDirective`）：無額外執行期依賴之框架生命週期掛載封裝，支援 `onCanvasReplaced`、`createFallbackCanvas` 與 `session.canvas` 同步；預設 DOM 替換具交易性，當 WebGPU 與 WebGL 2 雙重初始化失敗、`onCanvasReplaced` / `onReady` 拋錯或 `dispose()` 時皆會自動還原原 `<canvas>` 並通知 ref 擁有者，避免孤兒節點或框架卸載衝突；若使用自訂 `createFallbackCanvas`，其生命週期與回滾由呼叫端負責。
* `@ogre-wm/sdk/worker`（`OgreOffscreenWorkerClient`、`supportsOffscreenCanvas`）與 `@ogre-wm/sdk/worker-host`（`attachOgreWorkerHost`）：將 `OffscreenCanvas` 轉交專用 Web Worker 執行 `WasmOgreEngine.create_with_offscreen_canvas` 渲染迴圈。
* `@ogre-wm/sdk/xr`（`WebXrController`）：封裝 `immersive-vr` / `immersive-ar` WebXR 會話偵測與生命週期控制。

---

## 二、 行動端原生介面（`ogre-mobile`）

### 1. iOS（Swift / SPM `OgreMobile`）
透過根目錄 [Package.swift](../Package.swift) 與 C 標頭 [OgreMobile.h](../apps/mobile-shell/ios/OgreMobile.h) 提供 `OgreMetalView` 與 `OgreMobileEngine`（Metal 後端）：
* 生命週期與視口：`attach(view:width:height:)`、`pause()`、`resume()`、`detachSurface()`、`resize(logicalWidth:logicalHeight:dpr:)`。
* 相機與互動：`orbitCamera(deltaYaw:deltaPitch:zoomDelta:)`、`pickScreenPoint(normX:normY:)`、`onFrameStats`、`onEntityPicked`。
* 資產與渲染：`loadGltf(data:)`、`pendingImageCount()`、`replaceTextureRgba(...)`、`loadOgreMaterial(script:)`、`loadOgreCompositor(script:)`、`loadOgreParticle(script:x:y:z:materialId:)`、`loadHdrEnvironment(data:)`、`loadKtx2Texture(data:)`、`setEnvironmentPreset(_:)`、`setCompositorV2(...)`（Skybox / MSAA 4x / Dual Kawase Bloom）、`setGpuProfiling(_:)`、`gpuTimings()`（`GpuTimings`）、`residentAssetBytes()`、`playAnimation(clipIndex:blendDurationSec:)`、`setDebugDraw(wireframeAabb:lightGizmos:)`、`gcGpuResources()`。

### 2. Android（Kotlin / JNI `:ogre-sdk` 多 ABI `.aar`）
透過 `org.ogrewm.mobile.OgreSurfaceView`（[OgreSurfaceView.kt](../apps/mobile-shell/android/ogre-sdk/src/main/java/org/ogrewm/mobile/OgreSurfaceView.kt)）經由 [android_jni.rs](../crates/ogre-mobile/src/android_jni.rs) 綁定 `ANativeWindow*` 與單一後端順序探測（Vulkan 優先、OpenGL ES 3.0 降級）：
* 完整對齊上述生命週期（`onActivityPause` / `onActivityResume` / `releaseEngine`）、觸控與拾取（`onEntityPicked` / `pickScreenPoint`）、環境、Compositor 與剖析（`setEnvironmentPreset` / `setCompositorV2` / `setGpuProfiling` / `getGpuTimings` / `getResidentAssetBytes` / `playAnimation` / `playSkeletonAnimation`）、glTF 與貼圖替換（`loadGltf` / `loadGltfWithTextures` / `pendingImageCount` / `replaceTextureRgba` / `loadHdrEnvironment` / `loadKtx2Texture`）、OGRE 腳本（`loadOgreMaterial` / `loadOgreCompositor` / `loadOgreParticle`），以及 `setDebugDraw` 與 `gcGpuResources`。

---

## 三、 程序化渲染、獨立物理外掛與可選 KTX2 轉碼（v1.1.0 – v1.3.0）

* **程序化渲染**：請參閱 [TypeScript SDK 指南](../packages/sdk/README.zh-Hant.md) 中的 `MeshRenderer`、`FramePacer`、`CharacterAppearance`、`EquipmentSlots` 與 `ParadeRing`。
* **獨立物理外掛（`ogre-physics-rapier`）**：[crates/ogre-physics-rapier](../crates/ogre-physics-rapier/src/lib.rs) 基於純 Rust `rapier3d 0.36` 實作 `ogre_core::PhysicsWorld`，提供 `RapierPhysicsWorld`、`ColliderShape`（`Cuboid` / `Ball` / `CapsuleY`）、`add_static_ground`、`add_shaped_body`、`raycast` 與 `sync_to_scene`，零 WASM 膨脹。
* **可選 KTX2 Zstd 轉碼（`ogre-assets` Feature `ktx2-transcode`）**：啟用 `--features ktx2-transcode` 後可使用 `TextureData::from_ktx2_bytes_transcoded(bytes, Ktx2TranscodeTarget)` 安全串流解壓 Zstd 超壓縮 KTX2（受 64 MiB `MAX_KTX2_UNCOMPRESSED_BYTES` 炸彈限額保護）。
* **框架最小啟動樣板**：請參閱 [examples/react-starter](../examples/react-starter/README.md)、[examples/vue-starter](../examples/vue-starter/README.md) 與 [examples/nextjs-starter](../examples/nextjs-starter/README.md)，以及教學 [05 v1.3.0 進階渲染、GPU 剖析與 Rapier 物理](tutorials/05-v130-rendering-profiling-physics.md)。

---

## 四、 資產匯入預算與 glTF 2.0 支援矩陣

1. **單次匯入與引擎常駐資源預算（配置前 Preflight 驗證）**：
   * 引擎常駐累計上限：WASM 與行動端引擎實例預設跨重複／並行匯入共用 `256 MiB` 常駐資產預算（可透過 `setResidentAssetBudgetBytes` 調整），並透過 `load_gltf_from_slice_with_budget` 於解析階段即聯合限制剩餘預算，同步計入節點、節點名稱、實體、材質、網格中繼資料與內嵌影像標頭；引擎級活體節點上限 `65,536`、活體骨架上限 `256`。
   * Radiance `.hdr`：預設解碼預算 `64 MiB`（`DEFAULT_HDR_MAX_DECODED_BYTES`），支援透過 `parse_radiance_hdr_with_budget` 自訂上限；截斷或超額檔案於零像素配置前即拒絕。
   * glTF 2.0 / `.glb`：頂點上限 `2,000,000`、索引上限 `6,000,000`、總解碼預算 `128 MiB`、內嵌影像總編碼上限 `128 MiB`、節點數上限 `65,536`、階層深度上限 `16,384`、實例化實體上限 `65,536`、單 Primitive Morph Targets 上限 `64`、骨架上限 `256`、單骨架關節上限 `64`（與 GPU `MAX_SKIN_JOINTS` 一致）、動畫上限 `1,024`、動畫頻道上限 `65,536`、關鍵影格上限 `1,000,000`；多骨架動畫採稀疏 `SkinAnimationTable` 儲存（$O(\text{skins} + \text{targeted channels})$），避免平方級記憶體成長。
   * OGRE 二進位 `.mesh`：Submesh 上限 `256`、累計頂點 `2,000,000`、索引 `6,000,000`、解碼位元組 `128 MiB`，共用頂點依各 Submesh 實引用索引壓縮。
   * 瀏覽器與行動端解碼貼圖預算：單邊上限 `4096 px`、單張上限 `4096 x 4096` 像素、引擎累計解碼 RGBA 上限 `128 MiB`；Web 端預設僅接受可標頭預檢之 PNG / JPEG / WebP / GIF 格式（未知格式須顯式開啟 `allowUnknownImageFormats: true`），標頭損毀或截斷時於呼叫解碼器前即 Fail-Closed 拒絕；行動端 iOS / Android 於鎖內解碼前即原子預扣預算，避免併行解碼超配峰值記憶體。
2. **glTF 2.0 功能支援與明確拒絕項目**：
   * **完整支援**：選定場景（`default_scene` 或首個場景）父優先層級、獨立預設 PBR 材質、`KHR_materials_clearcoat`、`KHR_materials_unlit`、四貼圖槽位獨立 `KHR_texture_transform`（有效座標集僅限 `TEXCOORD_0`，其他 UV 座標選擇會明確拒絕）（Offset / Scale / Rotation）、顯式頂點 `TANGENT`（13-bit 八面體封裝維持 WebGL 2 16 屬性上限）、sRGB / Linear 內嵌 PNG / JPEG / WebP 紋理、`Triangles` / `TriangleStrip` / `TriangleFan` 拓撲、多骨架稀疏隔離固定槽位動畫（`LINEAR` 與 `STEP` 插值）與單骨架指定播放（`playSkeletonAnimation`）。
   * **明確拒絕（回傳結構化錯誤而非靜默損毀或錯誤變形）**：循環或多重父節點圖、超過 64 關節之骨架或具非零權重之越界關節索引、`Points` / `Lines` / `LineLoop` / `LineStrip` 拓撲、`CUBICSPLINE` 插值、非關節節點變換動畫與 Morph 權重動畫。
3. **WebGPU 降級、部分匯入語意與行動端執行緒契約**：
   * `OgreRoot.create` 與 `attachOgreWorkerHost` 區分 `[pre_surface]` 與 `[post_surface]` 失敗：未觸碰畫布之預表面失敗可直接於原畫布（包含脫離 DOM 畫布）復用啟動 WebGL 2；僅於畫布遭 WebGPU 鎖定時透過 `createFallbackCanvas` / 交易式原地 DOM 替換或 `fallback_required` 切換新畫布。若預設 DOM 替換後 WebGL 2 亦失敗，`OgreRoot.create` 會立即還原原 `<canvas>` 並將該畫布標記為 WebGPU 已污染，確保後續重試不會直接於已污染畫布切換不同上下文模式；嚴格 `preferredBackend: "webgpu"` 絕不降級。
   * Web 端 `loadGltfWithTextures` 預設在 `strictTextures: true` 失敗時透過穩定 `import_id` 執行所有權回滾（`rollback_gltf_import`），真實釋放該次匯入且未被其他活體實體共用之節點、實體、CPU / GPU 網格、材質、紋理與骨架（保留其他已匯入物件之穩定 ID，且僅在資源確實釋放後才扣減常駐資產與解碼紋理預算）；亦可改用 `loadGltfWithTexturesDetailed` 檢視完整成功／失敗貼圖清單。
   * Android `OgreSurfaceView`（`nativeLock` + `engineGeneration`）與 iOS `OgreMobileEngine`（`NSLock`）均支援可選 `strictTextures` 參數（失敗回傳 `-2`、引擎銷毀中止回傳 `-1`），強制單邊 `4096 px` 與鎖內預扣之累計 `128 MiB` 解碼預算；行動端 `strictTextures` 屬**非交易性**回報（幾何提交後僅回報錯誤碼，不自動回滾已提交之原生場景節點）。
