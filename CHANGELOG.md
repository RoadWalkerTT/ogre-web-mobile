# 變更紀錄

[English](CHANGELOG.en.md) · **繁體中文** · [简体中文](CHANGELOG.zh-Hans.md)　|　[文件目錄](docs/README.md)

## 尚未發佈（審查修正）

- Procedural 場景走訪、變換及複製改用迭代方式，設有節點、深度及循環限制。
- 幾何快取正確辨識屬性身分、版本、拓撲及包圍球變更；相容動態串流原位更新。已淘汰串流保留在資源預算內，於 renderer reset 時回收。
- Rapier 射線排除獨立地面 collider；場景同步將世界位姿轉換為父節點相對 TRS 並保留局部縮放，遇奇異、反射或不可表示的剪切變換時不改動節點。
- glTF 貼圖座標遵守 extension override；未支援的有效 UV 組明確拒絕，避免默默採樣 UV0。
- Release 候選分支可執行既有 CI，毋須建立 PR，完整歷史私隱關卡保持不變。

## v1.3.0 (2026-12-26)

### 跨平台 GPU Pass 耗時剖析、SSIM 黃金影像回歸、獨立 Rapier 物理外掛與多框架啟動樣板
* **跨平台 GPU `TIMESTAMP_QUERY` 剖析與資源統計**：
  * [pipeline.rs](crates/ogre-render/src/pipeline.rs) 擴大啟用 `GpuTimer`（覆蓋 WebGPU、iOS Metal 與 Android Vulkan 等支援 `TIMESTAMP_QUERY` 之後端），量測 Shadow、PBR 主場景、Pre-Skinning 與後處理通道毫秒耗時。
  * [lib.rs](crates/ogre-wasm/src/lib.rs)、[engine.ts](packages/sdk/src/engine.ts) 與 [types.ts](packages/sdk/src/types.ts) 新增 `setGpuProfilingEnabled`、`getGpuTimings`（`GpuPassTimings`）與 `getResourceStats`（`EngineResourceStats`）；[index.html](apps/web-demo/index.html) 與 [main.ts](apps/web-demo/src/main.ts) 於 Playground Inspector 與 HUD 補齊 GPU Pass 剖析開關、MSAA 4x 與 Skybox 控制項及常駐資源顯示。
  * [lib.rs](crates/ogre-mobile/src/lib.rs)、[android_jni.rs](crates/ogre-mobile/src/android_jni.rs)、[OgreMobile.h](apps/mobile-shell/ios/OgreMobile.h)、[OgreMetalView.swift](apps/mobile-shell/ios/OgreMetalView.swift) 與 [OgreSurfaceView.kt](apps/mobile-shell/android/ogre-sdk/src/main/java/org/ogrewm/mobile/OgreSurfaceView.kt) 同步新增 `ogre_mobile_set_compositor_v2`、`ogre_mobile_set_gpu_profiling`、`ogre_mobile_get_gpu_timings` 與 `ogre_mobile_resident_asset_bytes`（Swift / Kotlin `GpuTimings`）。
* **SSIM 黃金影像 GPU 視覺回歸測試**：
  * [headless.rs](crates/ogre-render/src/headless.rs) 新增 8×8 視窗 SSIM 指標（`OffscreenFrame::ssim_rgb`）與 `gpu_v12_skybox_kawase_bloom_msaa4_and_spot_shadow_visual_regression` 整合測試，驗證聚光燈透視陰影、HDRI Skybox、Dual Kawase Bloom、MSAA 4x 可重現性（`SSIM > 0.999`）、`KHR_materials_unlit`、`KHR_texture_transform` 與顯式頂點 `TANGENT`。
* **獨立純 Rust 物理外掛與多框架最小啟動樣板**：
  * 新增獨立工作區套件 [crates/ogre-physics-rapier](crates/ogre-physics-rapier/src/lib.rs)（基於純 Rust `rapier3d 0.36` 實作 `ogre_core::PhysicsWorld`，提供剛體幾何形狀 `Cuboid` / `Ball` / `CapsuleY`、靜態地面、衝量施加、3D 射線檢測與 `SceneManager` 位姿回寫），不增加核心與輕量 WebGPU WASM 體積。
  * 新增 [examples/react-starter](examples/react-starter/README.md)、[examples/vue-starter](examples/vue-starter/README.md) 與 [examples/nextjs-starter](examples/nextjs-starter/README.md) 最小啟動樣板，並補齊三語教學 [05-v130-rendering-profiling-physics.md](docs/tutorials/05-v130-rendering-profiling-physics.md)。

## v1.2.0 (2026-12-26)

### HDRI Skybox、多級 Dual Kawase Bloom、可選 MSAA 4x、聚光燈陰影、glTF 擴充與 KTX2 Zstd 轉碼
* **現代渲染品質升級**：
  * 新增 [skybox.wgsl](crates/ogre-render/src/shaders/skybox.wgsl) 複用 Split-Sum IBL 預濾波環境貼圖（可調粗糙度模糊）與 [bloom.wgsl](crates/ogre-render/src/shaders/bloom.wgsl) 多級 Dual Kawase 降／升取樣 Bloom 金字塔。
  * [compositor.rs](crates/ogre-render/src/compositor.rs)、[pipeline.rs](crates/ogre-render/src/pipeline.rs) 與 [headless.rs](crates/ogre-render/src/headless.rs) 支援執行期切換可選 MSAA 4x（`msaa_samples: 1 | 4`，WebGL 2 與不支援 4x 裝置自動降級為 `1x + FXAA`）。
  * 陰影圖集擴充為 4 分區（`2048 × 512`：分區 0..2 為方向光 3 級聯 CSM，分區 3 為首盞聚光燈透視陰影 + 3×3 PCF）。
* **glTF 2.0 擴充與顯式頂點切線（維持 WebGL 2 16 屬性上限）**：
  * [gltf_loader.rs](crates/ogre-assets/src/gltf_loader.rs)、[material.rs](crates/ogre-assets/src/material.rs) 與 [pbr.wgsl](crates/ogre-render/src/shaders/pbr.wgsl) 新增 `KHR_materials_unlit`、四貼圖槽位獨立 `KHR_texture_transform`（Offset / Scale / Rotation）與顯式頂點 `TANGENT` 讀取（以 13-bit 八面體編碼 + 1-bit 手性封裝於 `@location(9) color_tangent: vec4<f32>`，`StreamVertex` 為 120 bytes、`MaterialUniform` 為 288 bytes，零新增頂點屬性）。
* **可選 KTX2 Zstd 超壓縮轉碼**：
  * [texture.rs](crates/ogre-assets/src/texture.rs) 新增 Feature-Gated `ktx2-transcode`（預設關閉，純 Rust `ruzstd`、`MAX_KTX2_UNCOMPRESSED_BYTES = 64 MiB` 串流限額防護解壓炸彈），不影響輕量 WebGPU WASM 體積預算。

## v1.1.0 (2026-12-25)

### 程序化渲染管線、`MeshRenderer`、`FramePacer`、GPU 預蒙皮與角色外觀分區
* 新增 `@ogre-wm/sdk/procedural` 零相依程序化場景圖、疊加動畫控制器、阻尼彈簧、`TwoBoneIK` 與 `ParadeRing` 展示環。
* 新增雙 WASM 匯出之 `MeshRenderer` 串流渲染介面、WebGPU `FramePacer` 畫格排程、WebGPU Compute 預蒙皮姿勢復用、鏡頭光軸偏移（`ShiftedPerspective`）、`setNodeTransforms` 批次變換、`seekAnimation` / `getSkinMatrices` 重播支援與 `CharacterAppearance` 分區上色。

## v1.0.6 (2026-12-24)

### glTF 所有權真實回滾、雙重失敗交易式畫布還原、原生鎖內預扣與獨立 Mac CI / 原子發佈
* **解析期聯合預算與真實資源所有權回滾（P1）**：
  * [gltf_loader.rs](crates/ogre-assets/src/gltf_loader.rs) 新增 `load_gltf_from_slice_with_budget`，於解析期直接依引擎剩餘常駐預算控管，將材質、網格中繼資料、節點與名稱、實體紀錄、骨架關節名稱及內嵌影像中繼資料納入計費；同步於 WASM 與行動端強制引擎級存活節點（`65,536`）與骨架（`256`）上限。
  * [lib.rs](crates/ogre-wasm/src/lib.rs)、[scene_manager.rs](crates/ogre-core/src/scene_manager.rs) 與 [scene-manager.ts](packages/sdk/src/scene-manager.ts) 建立穩定 `import_id` 對應之 `GltfImportRecord`、墓碑槽位回收與尾部空槽釋放；新增 `take_last_gltf_import_id`、`rollback_gltf_import`、`resident_decoded_texture_bytes`、`active_mesh_count`、`active_material_count` 與 `active_texture_count`，於失敗回滾、0 根節點匯入、嵌套／重掛父節點與祖先移除時真實釋放無外部參照之 CPU / GPU 資源與骨架，且僅依實際釋放量扣減常駐資產與解碼紋理預算（保留相鄰存活匯入之穩定 ID）。
* **雙重失敗交易式畫布還原與框架轉接器清理（P2）**：
  * [engine.ts](packages/sdk/src/engine.ts) 將預設 DOM 替換改為交易式，若 WebGPU 失敗後替換畫布且 WebGL 2 亦失敗，立即還原原始 `<canvas>` 並以 `WeakSet` 追蹤已污染畫布避免後續重試直接切換上下文模式。
  * [react.ts](packages/sdk/src/adapters/react.ts) 防護 `onCanvasReplaced` / `onReady` 拋錯與初始化中途 `dispose()`，統一釋放資源、還原預設替換畫布並通知 ref 擁有者同步；文件明確界定自訂 `createFallbackCanvas` 歸屬呼叫端管理。
* **原生鎖內解碼預扣、Web 未知格式 Fail-Closed 與獨立 Mac CI / 原子發佈**：
  * [OgreMetalView.swift](apps/mobile-shell/ios/OgreMetalView.swift) 與 [OgreSurfaceView.kt](apps/mobile-shell/android/ogre-sdk/src/main/java/org/ogrewm/mobile/OgreSurfaceView.kt) 改為在鎖內解碼前先原子預扣 `residentDecodedTextureBytes`，並於失敗／世代過期時歸還；明確標註原生端 `strictTextures` 屬非交易性回報。
  * [scene-manager.ts](packages/sdk/src/scene-manager.ts) 預設於解碼前 Fail-Closed 拒絕非 PNG / JPEG / WebP / GIF 之未知格式（需顯式 `allowUnknownImageFormats: true` 才放行）。
  * [ci.yml](.github/workflows/ci.yml) 移除 Mac 工作保持純 Linux 執行；新增獨立 [macos-ios.yml](.github/workflows/macos-ios.yml)（僅於 native / Rust / iOS PR 路徑、`release/**`、RC 標籤或手動觸發執行，並具同分支並行取消機制）；[release.yml](.github/workflows/release.yml) 拆分為「5 平台全數驗證與打包」完全通過後才執行任何對外發佈之原子化流程。

## v1.0.5 (2026-12-23)

### React / Vue 降級畫布生命週期、稀疏多骨架動畫表、64 關節強制檢核與 Release 嚴格門檻
* **React / Vue 轉接器降級畫布重新綁定（P1）**：
  * [react.ts](packages/sdk/src/adapters/react.ts) 與 [vue.ts](packages/sdk/src/adapters/vue.ts) 於 `"auto"` 後期降級替換畫布後，將尺寸同步、`OrbitCameraController`、射線拾取、`ResizeObserver` 與清除程序全數改綁至活躍畫布（`session.canvas`），新增 `onCanvasReplaced` 回呼並於預設 DOM 替換的 `dispose()` 自動還原原始畫布節點，確保框架卸載與嚴格模式重新掛載零衝突。
  * [orbit-camera.ts](packages/sdk/src/orbit-camera.ts) 防護合成或脫離 `PointerEvent` 之 `setPointerCapture` / `releasePointerCapture` 例外。
* **稀疏多骨架動畫儲存與 GPU 64 關節強制邊界（P1 & P2）**：
  * [skeleton.rs](crates/ogre-assets/src/skeleton.rs) 與 [gltf_loader.rs](crates/ogre-assets/src/gltf_loader.rs) 導入稀疏 `SkinAnimationTable`（$O(\text{skins} + \text{targeted channels})$），徹底消除 256 × 256 多骨架無關動畫之平方級記憶體成長，同時維持穩定全域動畫槽位索引。
  * 強制共用 `MAX_GPU_SKIN_JOINTS = 64`（與 [uniforms.rs](crates/ogre-render/src/uniforms.rs) `MAX_SKIN_JOINTS` 編譯期靜態斷言鎖定一致），預檢骨架關節數並驗證所有非零權重 `JOINTS_0` 索引，杜絕靜默截斷與錯誤變形。
* **確定性 GPU CI 診斷與精確 SHA Release 門檻（發佈阻斷項）**：
  * [headless.rs](crates/ogre-render/src/headless.rs) 與 [pipeline.rs](crates/ogre-render/src/pipeline.rs) 輸出實際 `wgpu::AdapterInfo` 並支援 `OGRE_REQUIRE_GPU_TESTS=1` 禁止靜默略過 GPU 測試；[ci.yml](.github/workflows/ci.yml) 對 Ubuntu Lavapipe 連續執行兩輪序列 GPU 測試（`--test-threads=1 --nocapture`）。
  * [release.yml](.github/workflows/release.yml) 新增 `verify-rust` 與 `package-ios` Metal GPU 測試門檻，強制所有套件發佈與 `create-github-release` 依賴精確 `GITHUB_SHA` 全部通過。
* **預表面未觸碰復用、常駐資產預算、Fail-Closed 貼圖預檢與嚴格子樹回滾（P2）**：
  * [pipeline.rs](crates/ogre-render/src/pipeline.rs) 標記 `[pre_surface]` / `[post_surface]` 階段，[engine.ts](packages/sdk/src/engine.ts) 與 [ogre-worker-host.ts](packages/sdk/src/worker/ogre-worker-host.ts) 於預表面失敗時直接復用原畫布（包含脫離 DOM 畫布）。
  * [scene_node.rs](crates/ogre-core/src/scene_node.rs)、[scene_manager.rs](crates/ogre-core/src/scene_manager.rs)、[lib.rs](crates/ogre-wasm/src/lib.rs) 與 [lib.rs](crates/ogre-mobile/src/lib.rs) 新增跨重複匯入共用之 `256 MiB` 常駐資產上限與迭代式 `destroy_node_subtree` 子樹回滾。
  * [scene-manager.ts](packages/sdk/src/scene-manager.ts) 實作支援影像格式損毀標頭 Fail-Closed 攔截、單邊 `4096 px` 上限、跨並行匯入共用解碼預算、`loadGltfWithTexturesDetailed` 與 `strictTextures: true` 預設自動子樹回滾；iOS [OgreMetalView.swift](apps/mobile-shell/ios/OgreMetalView.swift) 與 Android [OgreSurfaceView.kt](apps/mobile-shell/android/ogre-sdk/src/main/java/org/ogrewm/mobile/OgreSurfaceView.kt) 同步補齊單邊 4096、累計 128 MiB 與可選 `strictTextures` 參數。

## v1.0.4 (2026-12-23)

### glTF 迭代遍歷與配置前預算、後期新畫布降級、Worker 交易式初始化與原生世代防護
* **glTF 深度階層安全與配置前預算（P1）**：
  * 將 [gltf_loader.rs](crates/ogre-assets/src/gltf_loader.rs)、[scene_node.rs](crates/ogre-core/src/scene_node.rs) 與 [skeleton.rs](crates/ogre-assets/src/skeleton.rs) 之環路偵測、節點展開、世界矩陣解析、場景樹輸出與關節變換全面改為顯式堆疊迭代，實測於 `wasm-webgpu` 與 `wasm-webgl` 雙套件皆可安全匯入並渲染 8,192 層合法階層。
  * 於 [gltf_loader.rs](crates/ogre-assets/src/gltf_loader.rs) 導入配置前預檢（含 Sparse Accessor、索引展開、Base64 Data URI、Morph、Skin、關鍵影格與內嵌影像）及 `Vec::try_reserve_exact`；並於 [scene-manager.ts](packages/sdk/src/scene-manager.ts)（PNG / JPEG / WebP / GIF 標頭）、[OgreMetalView.swift](apps/mobile-shell/ios/OgreMetalView.swift)（`CGImageSourceCopyPropertiesAtIndex`）與 [OgreSurfaceView.kt](apps/mobile-shell/android/ogre-sdk/src/main/java/org/ogrewm/mobile/OgreSurfaceView.kt)（`inJustDecodeBounds`）落實解碼前像素與累計記憶體預算攔截。
* **WebGPU 前置裝置初始化與雙路徑新畫布自動降級（P1）**：
  * [pipeline.rs](crates/ogre-render/src/pipeline.rs) 於 `BROWSER_WEBGPU` 改為先完成 Adapter / Device 請求再呼叫 `create_surface`，避免裝置初始化失敗鎖死畫布情境。
  * [engine.ts](packages/sdk/src/engine.ts)、[main.ts](apps/web-demo/src/main.ts)、[ogre-worker-host.ts](packages/sdk/src/worker/ogre-worker-host.ts) 與 [ogre-worker.ts](packages/sdk/src/worker/ogre-worker.ts) 支援 `createFallbackCanvas` / `root.canvas` 與 `fallback_required` 協定，在 `auto` 模式後期失敗時自動替換全新畫布並切換至 WebGL 2（嚴格 `webgpu` 模式絕不降級）。
* **Worker 交易式初始化與嚴格貼圖語意（P2）**：
  * [ogre-worker-host.ts](packages/sdk/src/worker/ogre-worker-host.ts) 僅於全數暫存指令與排程成功後才提交 `ready` 狀態；任一失敗即釋放候選引擎一次、清空緩衝並回報單一 `error`，維持可重試狀態。
  * [scene-manager.ts](packages/sdk/src/scene-manager.ts) 明確區分零紋理與缺少解碼器、畸形中繼資料、標頭尺寸炸彈與中途 `dispose()` 取消錯誤。
* **原生世代防護、多骨架獨立動畫槽位與支援矩陣（P2）**：
  * Android [OgreSurfaceView.kt](apps/mobile-shell/android/ogre-sdk/src/main/java/org/ogrewm/mobile/OgreSurfaceView.kt) 加入 `engineGeneration` 防護重建後上傳過期紋理；iOS [OgreMetalView.swift](apps/mobile-shell/ios/OgreMetalView.swift) 於銷毀後明確回傳 `-1`，並於 [Package.swift](Package.swift) 補齊 `ImageIO` 連結設定。
  * [gltf_loader.rs](crates/ogre-assets/src/gltf_loader.rs) 維持多骨架 `gltf.animations()` 1 對 1 槽位對齊，並跨 Rust、WASM、C-ABI、JNI、Swift、Kotlin 與 TypeScript 新增 `playSkeletonAnimation(skinSlot, clipIndex, blendDurationSec)` 與 `getSkeletonCount()`；同步更新 [API.md](docs/API.md) 與 [MIGRATION_FROM_OGRE.md](docs/MIGRATION_FROM_OGRE.md)。

## v1.0.3 (2026-12-23)

### 安全硬化、glTF / Worker 正確性修復與可重現發佈
* **資產匯入記憶體與資料安全**：
  * [ibl.rs](crates/ogre-render/src/ibl.rs) 新增 `DEFAULT_HDR_MAX_DECODED_BYTES`（64 MiB）與 `parse_radiance_hdr_with_budget`，於配置像素緩衝前執行最小掃描線負載檢核與零配置掃描線預驗證，並採 `Vec::try_reserve_exact` 配置；[main.ts](apps/web-demo/src/main.ts) 新增 64 MiB 上傳檔案上限攔截。
  * [ogre_binary_mesh.rs](crates/ogre-assets/src/ogre_binary_mesh.rs) 新增單檔 Submesh 上限（256）、累計頂點／索引／位元組預算、索引越界檢查與共用頂點 Submesh 按需壓縮重映射。
* **glTF 2.0 層級、多骨架動畫、拓撲與並行貼圖隔離**：
  * [gltf_loader.rs](crates/ogre-assets/src/gltf_loader.rs) 實作單一父節點與無環驗證、依選定場景以父優先前序輸出節點，徹底修復子節點先於父節點時層級被壓平的問題（同步覆蓋 WASM 與行動原生端）。
  * [skeleton.rs](crates/ogre-assets/src/skeleton.rs) 與 [gltf_loader.rs](crates/ogre-assets/src/gltf_loader.rs) 隔離多骨架 `skin_animations`、新增 `STEP` 插值支援並明確拒絕 `CUBICSPLINE` 與非關節動畫；獨立分配 `DefaultGltfMaterial` 不再誤借 0 號材質；支援展開 `TriangleStrip` / `TriangleFan` 並明確拒絕非三角形拓撲。
  * [scene-manager.ts](packages/sdk/src/scene-manager.ts) 改於第一個 `await` 之前同步抽離並清空 WASM 待解碼影像佇列，確保並行 `Promise.all` 載入不遺失貼圖，加入 `isDisposed()` 釋放保護與 `onTextureError` / `strictTextures` 錯誤回報。
* **Worker 自動降級、狀態機、真實後端回報與行動版 Playground**：
  * [wasm-bridge.ts](packages/sdk/src/wasm-bridge.ts)、[engine.ts](packages/sdk/src/engine.ts) 與 [ogre-worker-host.ts](packages/sdk/src/worker/ogre-worker-host.ts) 共用 `probeBrowserWebGpuAdapter` 與 `resolveWebBackendPlan`，修正 Worker `auto` 模式自動切換 `loadWebGlWasm`；導入 `idle` / `initializing` / `ready` / `disposed` 狀態機、就緒前訊息暫存與 `dispose` 競態清理；`OgreRoot` 一律回報真實橋接後端並於 `webgpu` 不可用時明確失敗。
  * [lib.rs](crates/ogre-wasm/src/lib.rs) 與 [scene-manager.ts](packages/sdk/src/scene-manager.ts) 改採結構化 JSON 序列化射線拾取結果，完整支援含 `|`、雙引號與 Unicode 之實體名稱。
  * [index.html](apps/web-demo/index.html) 與 [main.ts](apps/web-demo/src/main.ts) 實作 320 / 390 / 430 px 響應式行動介面（精簡安全區頂部 HUD、預設收合底部 Inspector 抽屜與 GPU 初始化錯誤重試遮罩）。
* **行動端執行緒契約與發佈可重現性**：
  * Android [OgreSurfaceView.kt](apps/mobile-shell/android/ogre-sdk/src/main/java/org/ogrewm/mobile/OgreSurfaceView.kt)（`nativeLock`）與 iOS [OgreMetalView.swift](apps/mobile-shell/ios/OgreMetalView.swift)（`NSLock` 與冪等 `destroy()`）同步保護全部 C ABI 呼叫與內嵌影像抽離，並於 [OgreMobile.h](apps/mobile-shell/ios/OgreMobile.h) 與 [crates/ogre-mobile/src/lib.rs](crates/ogre-mobile/src/lib.rs) 明定單一擁有者執行緒契約。
  * 納入 `Cargo.lock` 版控、全面採用 `--locked` 與 `npm ci`、釘選 GitHub Actions Commit SHA 與 Rust `1.100.1`、啟用 `wasm-pack` SHA-256 驗證、下放最小 Job 權限，並於 [release.yml](.github/workflows/release.yml) 強制 `OgreMobile.xcframework.zip` 雜湊與 `Package.swift` Fail-Closed 校驗。

## v1.0.2 (2026-12-23)

### 階段 A 跨平台套件生態分發閉環
* **iOS SwiftPM 遠端二進位正式化**：
  * 新增 [package-ios-xcframework.sh](scripts/package-ios-xcframework.sh)，確保 `OgreMobile.xcframework/` 位於壓縮檔根目錄（無 `__MACOSX` 殘留）並輸出 `swift package compute-checksum` SHA-256 驗證檔，修正舊版壓縮檔含 `apps/mobile-shell/ios/build/` 巢狀路徑導致 Xcode SPM 無法解析之問題。
  * 將 [Package.swift](Package.swift) 由本機 `path` 切換為遠端 GitHub Release `.binaryTarget(url:checksum:)`，外部 iOS 專案可零本機 Rust 工具鏈直接透過 Xcode / SwiftPM 導入。
* **Android Maven 封裝與 GitHub Packages 自動發佈**：
  * [ogre-sdk/build.gradle.kts](apps/mobile-shell/android/ogre-sdk/build.gradle.kts) 新增 `maven-publish` 外掛、`singleVariant("release") { withSourcesJar() }`、MIT POM 中繼資料與 GitHub Packages Maven Registry 目標（`org.ogrewm:ogre-sdk:1.0.2`），並由 [sync-version.sh](scripts/sync-version.sh) 自動同步版號。
  * [release.yml](.github/workflows/release.yml) 加入 `packages: write` 權限，於 Tag 發佈時自動將 `:ogre-sdk` 推送至 GitHub Packages、執行 `crates.io` 打包預演，並保留與 `Package.swift` SHA-256 一致之 `OgreMobile.xcframework.zip`。
* **Web npm 封裝完善與文件升級**：
  * 新增 [packages/sdk/README.md](packages/sdk/README.zh-Hant.md) 並納入 `@ogre-wm/sdk` tarball；更新 [README.md](README.md) 加入 CI / Pages / Release / MIT 徽章與四端一鍵安裝指南，同步更新 [ROADMAP.md](docs/ROADMAP.md) 後 `v1.0` 演進藍圖。

## v1.0.1 (2026-12-23)

### 深度稽核安全加固、渲染管線修正與行動端防洩漏
* **資產解析與邊界安全**：
  * [ogre_binary_mesh.rs](crates/ogre-assets/src/ogre_binary_mesh.rs) 與 [texture.rs](crates/ogre-assets/src/texture.rs) 全面導入 `checked_add` / `checked_mul` 與頂點 / 索引上限檢查，防止畸形 `.mesh` 與 `.ktx2` 在 `wasm32` 32 位元環境觸發整數溢位或 OOM。
  * [skeleton.rs](crates/ogre-assets/src/skeleton.rs) 與 [ogre_skeleton.rs](crates/ogre-assets/src/ogre_skeleton.rs) 改採三態遞迴狀態機（未訪問 / 訪問中 / 已解析），徹底防止循環骨骼父子圖造成堆疊溢位；同步修正 [ogre_xml_parser.rs](crates/ogre-assets/src/ogre_xml_parser.rs) 與 `ogre_skeleton.rs` 屬性名稱邊界比對（避免 `x="` 誤配 `qx="`）。
  * [gltf_loader.rs](crates/ogre-assets/src/gltf_loader.rs) 維持 `gltf.images()` 一對一索引對齊，確保前方含外部 URI 影像時不會錯移後續內嵌紋理槽位；[mesh.rs](crates/ogre-assets/src/mesh.rs) 忽略非有限 `NaN` Morph 權重。
* **核心場景圖與 GPU 渲染修正**：
  * [scene_node.rs](crates/ogre-core/src/scene_node.rs) 修正 `destroy_node` 重新掛載子節點時改以 `mark_subtree_dirty` 遞迴標記整棵子樹，確保孫節點世界矩陣正確重算；[camera.rs](crates/ogre-core/src/camera.rs) 與 [scene_manager.rs](crates/ogre-core/src/scene_manager.rs) 防護重合目標點、共線 `up` 向量與非有限寬高比。
  * [uniforms.rs](crates/ogre-render/src/uniforms.rs)、[pipeline.rs](crates/ogre-render/src/pipeline.rs) 與 [headless.rs](crates/ogre-render/src/headless.rs) 固定將主方向光（`LightType::Directional`）置入槽位 `0` 與 CSM 陰影通道對齊，不受光源新增順序影響。
  * [pbr.wgsl](crates/ogre-render/src/shaders/pbr.wgsl) 將 `perturb_normal` 導數運算移至 Alpha Mask `discard` 之前以嚴格符合 WGSL 一致性規範、以 `safe_normalize` 消除背光 `v + l == 0` 的 `NaN` 風險、於停用陰影時跳過 PCF 取樣並補齊 Clearcoat IBL 能量守恆；[postprocess.wgsl](crates/ogre-render/src/shaders/postprocess.wgsl) 改用 `textureSampleLevel(..., 0.0)` 並鉗制負值 HDR 輸入。
  * [pipeline.rs](crates/ogre-render/src/pipeline.rs) 修正 `render_instanced` 改採按需上傳現役網格 / 紋理，讓 `gc_unused_resources` 真正持續生效；強化 `GpuTexture::from_texture_data` 檢查硬體維度上限與無效 KTX2 回退至 1x1 安全紋理；[ibl.rs](crates/ogre-render/src/ibl.rs) 驗證 HDR 軸向並支援 `+Y +X` 垂直翻轉。
* **Web SDK、iOS Swift、Android Kotlin 與 CI 升級**：
  * `@ogre-wm/sdk`（[engine.ts](packages/sdk/src/engine.ts)、[orbit-camera.ts](packages/sdk/src/orbit-camera.ts)、[scene-manager.ts](packages/sdk/src/scene-manager.ts)、[ogre-worker.ts](packages/sdk/src/worker/ogre-worker.ts)、[ogre-worker-host.ts](packages/sdk/src/worker/ogre-worker-host.ts)、[react.ts](packages/sdk/src/adapters/react.ts)、[webxr-session.ts](packages/sdk/src/xr/webxr-session.ts)）新增冪等 `OgreRoot.dispose()` 釋放 WASM 記憶體、修復 `onFrame` 內停止迴圈競態、防護雙指捏合跳動、補齊 `OgreOffscreenWorkerClient.orbit()` / `onMessage()`，並讓 `loadGltfWithTextures` 支援 Worker `OffscreenCanvas` 與單張影像錯誤隔離。
  * `ogre-mobile`（[lib.rs](crates/ogre-mobile/src/lib.rs)）升級多骨架動態調色盤槽位（載入 `.glb` 不再覆寫內建骨架）、實作 `Drop` 確保先釋放 `wgpu` 表面再釋放 `ANativeWindow*`、全面攔截 FFI `NaN` 浮點輸入並以 `catch_unwind` 防護 `ogre_mobile_render_frame`。
  * iOS（[OgreMetalView.swift](apps/mobile-shell/ios/OgreMetalView.swift)）以弱參考 `DisplayLinkProxy` 打破 `CADisplayLink` 循環參考洩漏、去重複 SwiftUI 狀態 FFI 呼叫並於 `CGContext` 還原直通 Alpha；Android（[OgreSurfaceView.kt](apps/mobile-shell/android/ogre-sdk/src/main/java/org/ogrewm/mobile/OgreSurfaceView.kt) 與 [MainActivity.kt](apps/mobile-shell/android/app/src/main/java/org/ogrewm/mobile/MainActivity.kt)）修復雙指縮放後單指跳動、停用 `BitmapFactory` 預乘 Alpha 並同步動畫按鈕文字。
  * GitHub Actions（[ci.yml](.github/workflows/ci.yml)、[pages.yml](.github/workflows/pages.yml)、[release.yml](.github/workflows/release.yml)）全面升級至原生 Node 24 Actions 與直接下載 `wasm-pack v0.15.2`，消除所有 Node 20 棄用警告。

## v1.0.0 (2026-12-23)

### SemVer 1.0.0 公開 API 凍結與開源發佈標準化
* 凍結 Rust 核心（`ogre-core`、`ogre-assets`、`ogre-render`）、Web SDK（`@ogre-wm/sdk`）與行動端原生橋接（`OgreMobile` Swift / `:ogre-sdk` Android `.aar`）之 SemVer `1.0.0` 公開介面，全工作區同步至 `1.0.0`（Android `versionCode = 10000`）。
* 升級 [release.yml](.github/workflows/release.yml) 新增 `create-github-release` 工作流，於 Tag 發佈時自動掛載永久可下載之 `OgreMobile.xcframework.zip`、`ogre-sdk-release.aar` 與 `ogre-wm-sdk-1.0.0.tgz`。
* 補齊 [SECURITY.md](SECURITY.zh-Hant.md)、Issue / PR 範本、crates.io 中繼資料（`readme`、`keywords`、`categories`），並將全專案文件連結正規化為 GitHub 相對路徑。
* 完成全平台（WebGPU / WebGL 2 / iOS Metal / Android Vulkan）最終實機稽核與首次 GitHub 公開推送。

## v0.9.0 (2026-12-23)

### glTF 紋理色彩空間正確性與行動端解碼閉環
* 修正 [gltf_loader.rs](crates/ogre-assets/src/gltf_loader.rs)：改以 `texture().source().index()` 精確對映 `images[]` 索引，並依材質槽位區分色彩空間（Albedo / Emissive 為 sRGB，Normal / Metallic-Roughness / Occlusion 為 Linear），同步修正 Web [scene-manager.ts](packages/sdk/src/scene-manager.ts) `loadGltfWithTextures` 傳入正確 `srgb` 旗標。
* 補齊 `crates/ogre-mobile`（C-ABI 與 Android JNI）讀取待解碼影像中繼資料與位元組介面，並於 Swift（[OgreMetalView.swift](apps/mobile-shell/ios/OgreMetalView.swift) `CGContext`）與 Kotlin（[OgreSurfaceView.kt](apps/mobile-shell/android/ogre-sdk/src/main/java/org/ogrewm/mobile/OgreSurfaceView.kt) `BitmapFactory`）實作 `loadGltfWithTextures`。

### 複合 `.glb` 與 OffscreenCanvas Worker 自動化測試
* 新增含真實內嵌 PNG Albedo（sRGB）+ Normal（Linear）+ `KHR_materials_clearcoat` 之 `.glb` 單元測試與瀏覽器上傳端對端驗證（[verify-web-e2e.py](scripts/verify-web-e2e.py)）。
* 新增 [engine.test.ts](packages/sdk/src/engine.test.ts) `attachOgreWorkerHost` 完整生命週期單元測試與瀏覽器 `OffscreenCanvas` API 驗證。

### CI / Release 工作流與三端發佈封裝硬化
* 修正 [ci.yml](.github/workflows/ci.yml) 與 [release.yml](.github/workflows/release.yml)：補齊 Ubuntu `mesa-vulkan-drivers`（Lavapipe）、`cargo doc --workspace --no-deps`、macOS Metal GPU 測試、`armv7-linux-androideabi` 雙 ABI 與 Gradle `:ogre-sdk:assembleRelease` `.aar` 打包，以及 `crates.io` 發佈順序等待。
* 為 workspace 內部 crate 相依加上同步版號並由 [sync-version.sh](scripts/sync-version.sh) 自動維護；補齊 `@ogre-wm/sdk` 套件中繼資料與 `LICENSE`，並排除 tarball 內 `dist/**/*.test.*` 測試檔案。

## v0.8.0 (2026-12-23)

### 綜合壓力基準實測
* 新增 [bench_v08_stress.rs](crates/ogre-render/examples/bench_v08_stress.rs)：於 Release 模式完成五大壓力實測：
  * 50,000 節點 + 3 階距離 LOD + 視錐裁剪 + GPU Instancing：**1.357 ms / 幀**（24 Draw Calls）。
  * 16 獨立骨架 x 16 關節（256 根骨骼）動畫求值：**0.010 ms / 幀**。
  * 10,000 顆活躍 DOD 粒子積分與矩陣打包：**0.061 ms / 幀**。
  * 1,000 實體 3D 射線拾取：**16.31 us / 次**。
  * Metal 離屏全管線（`640 x 360`，3-CSM + 4 獨立骨架 + Clearcoat + Double-Sided + Morph）實機驗證通過。

### WebGPU WGSL 嚴格一致性修復與自動化防護
* 修正 [pbr.wgsl](crates/ogre-render/src/shaders/pbr.wgsl) 的 CSM 陰影取樣由隱式導數 `textureSampleCompare` 改為顯式零層取樣 `textureSampleCompareLevel`，通過 Chrome Dawn 嚴格 WGSL Uniformity Analysis 驗證並消除非一致控制流編譯錯誤。
* 強化 [verify-web-e2e.py](scripts/verify-web-e2e.py) 監控瀏覽器 `WGSL` / `GPUValidationError` 警告，防止著色器驗證錯誤於靜默狀態下漏過 CI。

### 完整文件同步、OGRE 遷移指南與三端實機最終稽核
* 新增 [MIGRATION_FROM_OGRE.md](docs/MIGRATION_FROM_OGRE.md)，完整對照 Classic OGRE / Ogre-Next 與 OgreWM 類別、資產格式相容範圍與三端生命週期差異。
* 全面同步 [README.md](README.md)、[API.md](docs/API.md)、[ARCHITECTURE.md](docs/ARCHITECTURE.md)、[BENCHMARKS.md](docs/BENCHMARKS.md) 與 [ROADMAP.md](docs/ROADMAP.md)。
* 透過 `./scripts/sync-version.sh 0.8.0` 同步全工作區版本號至 `0.8.0`（Android `versionCode = 800`），完成 Rust、雙 WASM、TypeScript、`npm pack`、WebGPU / WebGL 2 E2E、iOS Simulator Metal 與 Android Emulator Vulkan 三端實機與截圖稽核。

## v0.7.0 (2026-12-23)

### OGRE 統一語法詞法器
* 新增 [ogre_lexer.rs](crates/ogre-assets/src/ogre_lexer.rs)：支援 `//` 註解、雙引號識別符與大括號感知串流掃描（`tokenize_ogre_script` / `OgreTokenCursor`）。
* 全面重構 `.material`、`.particle` 與 `.compositor` 解析器，原生相容傳統多行與單行精簡 `{ ... }` 語法，並補齊單行解析單元測試與編譯後 WASM 整合驗證。

### 行動端 API 全對齊與除錯 HUD
* 於 `crates/ogre-mobile`（C-ABI、Android JNI）、Swift（[OgreMetalView.swift](apps/mobile-shell/ios/OgreMetalView.swift)）與 Kotlin（[OgreSurfaceView.kt](apps/mobile-shell/android/ogre-sdk/src/main/java/org/ogrewm/mobile/OgreSurfaceView.kt)）補齊 `set_debug_draw`、`load_ogre_compositor`、`load_ogre_particle`、`gc_gpu_resources` 與逐幀 DOD 粒子更新。
* iOS SwiftUI（[OgreDemoApp.swift](apps/mobile-shell/ios/OgreDemoApp/OgreDemoApp.swift)）與 Android（[MainActivity.kt](apps/mobile-shell/android/app/src/main/java/org/ogrewm/mobile/MainActivity.kt)）互動 HUD 新增 `AABB` 除錯線框切換按鈕。

### OffscreenCanvas Worker 實機引擎與版本同步
* `ogre-render` 與 `ogre-wasm` 新增 `PbrRenderer::from_offscreen_canvas` 及 `WasmOgreEngine::create_with_offscreen_canvas`，並於 `@ogre-wm/sdk` 新增 [ogre-worker-host.ts](packages/sdk/src/worker/ogre-worker-host.ts)（`attachOgreWorkerHost`）。
* 擴充 [verify-web-e2e.py](scripts/verify-web-e2e.py) 實測覆蓋 Debug AABB 疊層、OGRE 粒子系統、動畫 Cross-Fade 與畫布射線拾取；新增 [sync-version.sh](scripts/sync-version.sh) 統一同步 Rust / npm / Android 版本號至 `0.7.0`。

## v0.6.0 (2026-12-23)

### 多骨架獨立動態偏移 GPU 蒙皮
* 升級 [pipeline.rs](crates/ogre-render/src/pipeline.rs) 的 `u_skin` 綁定為動態偏移多骨架調色盤緩衝（`INITIAL_SKIN_CAPACITY = 8`，支援自動倍增擴容），槽位 `0` 保留給未蒙皮物件之單位矩陣，槽位 `1..N` 透過 `update_skin_palette(slot, matrices)` 驅動多角色獨立骨骼變形。
* 擴充 `ogre-core`（`Entity::skin_index`、`SceneManager::set_entity_skin`）與 `ogre-render`（`InstancedBatch` 依 `(material_id, mesh_id, skin_index, cast_shadows)` 分群批次），並新增 Metal 離屏雙骨架獨立變形 GPU 像素回歸測試（`gpu_v06_multi_skeleton_independent_deformation`）。

### glTF 內嵌紋理自動解碼橋接與 PBR Clearcoat 擴充
* [gltf_loader.rs](crates/ogre-assets/src/gltf_loader.rs) 啟用 `gltf` `extensions` 讀取 `KHR_materials_clearcoat`（`clearcoatFactor` / `clearcoatRoughnessFactor`），並保留節點 `skin_index`。
* `ogre-wasm`、`@ogre-wm/sdk`（`SceneManager::loadGltfWithTextures`）與 `ogre-mobile`（C-ABI / JNI / Swift / Kotlin）實作 glTF 內嵌影像佔位與零 WASM 解碼膨脹之平台原生解碼替換（`replace_texture_rgba`）。

### 陰影渲染品質與控制優化
* 新增 `SceneManager::set_entity_cast_shadows` 與 `InstancedBatch::cast_shadows`，於 Pass 1 CSM 陰影通道略過不投射陰影之幾何體（如接收地面）。
* [pbr.wgsl](crates/ogre-render/src/shaders/pbr.wgsl) 升級 `sample_csm_shadow_pcf` 加入級聯邊界 15% 平滑混合（Cascade Boundary Blending），消除級聯接縫跳變。

## v0.5.0 (2026-12-22)

### OGRE 經典生態深度相容
* 新增 [ogre_skeleton.rs](crates/ogre-assets/src/ogre_skeleton.rs)：支援 OGRE `.skeleton.xml` 與二進位 `.skeleton` 解析與逆綁定矩陣重建。
* 新增 [ogre_particle.rs](crates/ogre-assets/src/ogre_particle.rs)：支援 `.particle` 腳本解析與 DOD SoA 粒子模擬器，並透過 `RenderQueue::push_extra_instances` 以單一 GPU Instanced Draw Call 繪製。
* 新增 [ogre_compositor.rs](crates/ogre-assets/src/ogre_compositor.rs)：支援經典 `.compositor` 腳本直譯並套用至 `CompositorConfig`。

### 視覺化除錯繪製層、解耦物理介面與 Web Worker / WebXR
* 新增 [debug.wgsl](crates/ogre-render/src/shaders/debug.wgsl) 與 [debug_draw.rs](crates/ogre-render/src/debug_draw.rs)：世界空間深度測試 `LineList` 管線，支援實體 AABB 線框與光源方向 Gizmo 除錯疊層。
* 新增 [physics.rs](crates/ogre-core/src/physics.rs)：解耦 `PhysicsWorld` Trait（含 `physics` Feature Gate）與零依賴內建 `SimplePhysicsWorld` 剛體解算器。
* `@ogre-wm/sdk`（`0.5.0`）新增 `OffscreenCanvas` Web Worker 用戶端（[ogre-worker.ts](packages/sdk/src/worker/ogre-worker.ts)）與 WebXR 視口控制（[webxr-session.ts](packages/sdk/src/xr/webxr-session.ts)）。

## v0.4.0 (2026-12-22)

### Cascaded Shadow Maps（CSM）與進階 PBR 渲染
* 將方向光陰影升級為 3 級聯 CSM 圖集（`1536 x 512` `Depth32Float`，單一 `RenderPass` 搭配動態偏移 `ShadowCascadeUniform` 與 `set_viewport`），[pbr.wgsl](crates/ogre-render/src/shaders/pbr.wgsl) 依視空間深度自動選擇級聯執行 3x3 PCF 濾波，並實作聚光燈平滑錐角衰減（Spot Light Cone Attenuation）。
* 新增非均勻縮放法線矩陣（`cofactor_mat3` Inverse-Transpose）、PBR Clearcoat 雙層鏡面反射、Double-Sided 專用管線與背面法線翻轉（`@builtin(front_facing)`），以及 glTF / 程序 Morph Targets 變形網格（`MeshData::evaluate_morphed`），並通過 Metal 離屏 GPU 像素回歸測試。

### GPU 資源生命週期 GC 與自動 LOD
* [pipeline.rs](crates/ogre-render/src/pipeline.rs) 新增 `unload_mesh`、`unload_texture`、`gc_unused_resources` 與 `GpuResourceStats` 顯存監控。
* `ogre-core` 新增 `LodLevel` 與 `SceneManager::set_entity_lods`，於視錐裁剪抽取階段依相機距離自動切換網格細緻度。
* [build-wasm.sh](scripts/build-wasm.sh) 清除 `wasm-pack` 產生的內層 `.gitignore`，使 `npm pack` 完整封裝雙 WASM 套件。

## v0.3.0 (2026-12-22)

### 行動端互動 HUD 與多 ABI `.aar` 函式庫
* iOS [OgreMetalView.swift](apps/mobile-shell/ios/OgreMetalView.swift) 與 [OgreDemoApp.swift](apps/mobile-shell/ios/OgreDemoApp/OgreDemoApp.swift) 新增即時 FPS / Draw Call 回報、點擊射線拾取（`UITapGestureRecognizer`）、HDRI 環境分段切換器與動畫 Cross-Fade 按鈕。
* Android 拆分可重用函式庫模組 `:ogre-sdk`（`com.android.library`），[build-android.sh](scripts/build-android.sh) 同步編譯 `arm64-v8a`（16 KB 分頁對齊）與 `armeabi-v7a`，可透過 `./gradlew :ogre-sdk:assembleRelease` 產出標準多 ABI `.aar`；[MainActivity.kt](apps/mobile-shell/android/app/src/main/java/org/ogrewm/mobile/MainActivity.kt) 補齊即時互動 HUD。

### Web 框架封裝與套件發佈預演
* `@ogre-wm/sdk` 新增無額外執行期依賴之 React（`mountOgreForReact`）與 Vue 3（`mountOgreForVue` / `createOgreVueDirective`）封裝，補齊 `files` / `exports` 清單並通過 `npm pack --dry-run` 驗證。

## v0.2.0 (2026-12-22)

### GPU 骨骼蒙皮與動畫管線
* 擴充 `Vertex`（56 bytes，含 `JOINTS_0` `Uint16x4` 與 `WEIGHTS_0` `Float32x4`），[gltf_loader.rs](crates/ogre-assets/src/gltf_loader.rs) 完整提取並正規化 glTF 蒙皮權重。
* 新增 `AnimationPlayer`（支援循環播放、倍速與雙片段 Cross-Fade 混合）與 3 關節程序測試骨架（`MeshData::skinned_beam` + `Skeleton::procedural_wave_rig`）。
* [pbr.wgsl](crates/ogre-render/src/shaders/pbr.wgsl) 與 [shadow.wgsl](crates/ogre-render/src/shaders/shadow.wgsl) 接入 64 關節 `SkinUniform`（4096 bytes，相容 WebGL 2），動畫角色與即時陰影同步變形，並通過 Metal 離屏 GPU 像素回歸測試。

### 真實 Split-Sum HDRI IBL 與 KTX2 硬體壓縮紋理
* 新增 [ibl.rs](crates/ogre-render/src/ibl.rs)：零外部依賴 Radiance `.hdr` 解析器、5 層 Mipmap 粗糙度預濾波環境貼圖與 64x64 GGX BRDF 積分 LUT，取代程序半球近似。
* 擴充 [texture.rs](crates/ogre-assets/src/texture.rs) 與 `GpuTexture::from_texture_data`：支援 KTX2 Level-Index 解析與 BC7 / ETC2 / ASTC 硬體壓縮區塊直傳 GPU（依裝置能力自動降級）。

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
