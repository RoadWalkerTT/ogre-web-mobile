# OgreWM 專案 Roadmap 與執行計畫

[English](ROADMAP.en.md) · **繁體中文** · [简体中文](ROADMAP.zh-Hans.md)　|　[文件目錄](README.md)

本文件記錄 OgreWM（Rust `wgpu` 核心 + TypeScript SDK）從架構骨架至 v1.0 完整交付的里程碑狀態、交付項目與驗證紀錄。

## 動畫角色和大型地圖的下一輪瀏覽器工作

本機 SDK 按繪圖數量及指令穩定度選擇 WebGPU 提交方式。共用幾何的角色可以合併蒙皮運算，保留各自的動作。關節更新略過尾端未使用的資料。可用 `root.frameBudget.startProfiling()` 記錄主機各階段耗時，GPU 時間戳另行量度。

WebGPU 最多可篩選 32 組連續、邊界已確認在單位立方體內的不透明剛性繪圖，每組至少 128 個實例，合計 2,048 至 16,384 個。局部更新只重算涉及的繪圖範圍，鏡頭改變則重新檢查全部。陰影和點選保留原始資料。其他場景沿用一般繪圖路徑。可用 `node scripts/verify-packed-web.mjs --indirect "$PREVIOUS" "$CURRENT"` 比較兩個已驗證套件。

模擬更新速度比畫面慢時，網頁可用 `root.setSceneReuse(true)`，Rust 可用 `renderer.set_scene_reuse(true)`。完全相同的剛性場景能保留 HDR 結果和泛光，每幀仍會合成及顯示。分別記錄 `lastSceneReused()` 和繪圖次數，並以連續移動鏡頭或動畫量度完整繪製的耗時。執行 `node scripts/verify-packed-web.mjs "$CURRENT"`，用打包後的 SDK 檢查變換、鏡頭、材質、背景色、合成器、尺寸和可見性變動。

共用蒙皮網格保留所有非零關節權重的順序與數值。相鄰運算工作群組會為不同角色讀取同一組來源頂點。WebGPU 在派發上限容許時每組處理 32 個頂點。Metal 預設每組 64 個，可透過 `ogre-render/metal-crowd-32` 試用每組 32 個。兩個後端在派發上限不足時均使用每組 64 個。剛性場景可選用 Cargo 功能 `ogre-render/native-paint`，在 Metal 與 Vulkan 啟用網頁版的顏色合批。只有連續且不透明、網格、陰影設定、紋理和其他材質位元組都相同的實例可合併。分別比較原生繪製次數、回讀畫面、顯示幀距和 GPU 完成時間。保持渲染目標精度、抗鋸齒及後製效果一致。

WebGL 2 在只有剛性網格的場景使用精簡頂點輸入。剛性網格的深度繪製只讀取位置與變換，不透明物件和顏色合批會另讀取法線、UV 及顏色。骨骼、明確切線或位移權重保留完整輸入。寫入共用緩衝區後會使相關網格的分類失效。

選用 `native-shadow-batch` 時，只有不會改動且無骨架的網格才會在逐位元組比對一致後共用緩衝區。暫存上限為 8 MiB 及 2,048 筆。深度繪製只合併相同幾何與陰影分區的實例，不改動主繪圖的資料。若同時啟用 `native-paint`，由顏色合批管理繪圖範圍。這兩個選項應獨立量度。本機 14 個角色的測試在不同模擬器上結果不一，預設關閉。

串流介面完成形變目標的繫結後，WebGPU 可為已預先處理的大型投影網格另建陰影索引。Metal 和 Vulkan 原生程式可選用 `ogre-render/depth-locality`。引擎按每 64 個三角形估計頂點讀取次數，全網格預計減少至少 5% 才保留重排結果。三角形方向、重複圖元、頂點編號及彩色繪圖次序均保持原樣。每份合資格的共用網格會為三角形的每個角多用一個 32 位元索引。估算值不能預測 FPS，啟用前應比較配置容量、載入時間、陰影耗時和整幀間距。

分析 Vulkan 時應同時檢查各階段的樣本數。部分模擬器會為同一次運算的開始和結束記錄相同時間。在支援的 Android 裝置上，引擎改用指令編碼器的時間戳涵蓋這段工作，無需額外的繪製階段或 CPU 等候。缺少讀數或讀數相同，均無法判定運算耗時為零。

### 量度場景更新、索引容量和排隊時間

* 物件移入或移出視野時，可只重查移動的物件。相機或場景結構改變時，仍須重新查詢。新版橋接介面在成功設定單一變換屬性後省去回傳陣列的成本。
* 網頁版啟用 `ogre-render/compact-indices`，原生應用可自行開啟。符合條件的網格使用 16 位元索引，保留三角形次序。運算用的串流、超過 65,535 個頂點或含無效索引的網格仍用 32 位元。載入後比較 `resources().indexBytes` 和 `equivalentIndexBytes32`，或呼叫 `PbrRenderer::index_buffer_stats()`。實際容量包括對齊所需的空間，共用緩衝區只計一次。
* 剛性網格的頂點與索引各不超過 192 個時，陰影繪製可在 UV 或法線的接縫共用頂點。上傳時逐位元比較位置、關節、權重與形變資料。只有引用的不同索引數量至少減少 25% 時才啟用。主畫面索引及三角形次序不變。額外的陰影緩衝區使用相同的索引寬度，所有實例共用。修改共用頂點串流時會清除衍生索引與已錄製的繪圖指令。執行 `node scripts/verify-packed-web.mjs --casters "$ARCHIVE"` 可比較方塊的直接繪製及錄製指令所綁定的索引。原生應用可選用 `ogre-render/native-caster-seams` 做實驗，會一併啟用共用上色功能。Vulkan 模擬器實測較慢。
* 建立原生離屏目標後，可用 `set_capture_latency(n)` 限制等候完成的提交數量。設為 0 時由驅動程式調度，1 至 64 可能令繪圖執行緒等候。調整尺寸或更換目標會重設上限。總耗時包括最後一次等待，實際顯示幀距另行量度。

| 優先度 | 下一步 | 驗收方法 |
| --- | --- | --- |
| P0 | 在固定模擬步數下重播一分鐘的建造、存檔和鏡頭操作，按幀對齊主機與 GPU 記錄。 | 比對每次存檔、收入和隊列，報告各階段 P95、P99 及超過 25 和 50 ms 的次數。 |
| P0 | 在多款 GPU 比較四種提交方式和後製成本。 | 固定解析度、取樣、光照與陰影，交替執行次序。列出主繪圖及後製的有效時間戳數量和延遲。 |
| P1 | 進一步壓縮關節槽位內部的空白，追蹤每次實際上傳量。 | 用 14 組獨立骨架核對姿勢、花紋、倒影和陰影，檢查兩個後端的長幀。 |
| P1 | 量度多網格剔除在不同可見比例下的成本。 | 在移動鏡頭和局部編輯下核對畫面與點選，確認何時直接繪圖較快。 |
| P1 | 在多層園區驗證快照匯入及增量更新。 | 編輯後保留座標和物件 ID，使用已授權地圖核對彎軌、斜坡、水面和步道。 |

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
| **v1.0.0** | SemVer API 凍結、跨平台 Release 永久資產掛載、開源倉庫標準化與 GitHub 首次公開推送 | 已完成（v1.0.0 正式發佈） |
| **v1.0.1** | 三輪全棧深度稽核修復（解析器安全邊界、WGSL 一致性與 `NaN` 防護、GPU GC 修正、iOS / Android 記憶體與手勢硬化、Node 24 CI） | 已完成（v1.0.1 正式發佈） |
| **v1.0.2** | 階段 A 生態分發閉環：遠端 SwiftPM `Package.swift`（修正根目錄 XCFramework 壓縮格式與 SHA-256 校驗）、Android `maven-publish`（GitHub Packages）、npm 專用 README 與四端安裝文件 | 已完成（v1.0.2 正式發佈） |
| **v1.0.3** | 外部深度檢討全量硬化：HDR 零配置驗證與 64 MiB 預算、Binary Mesh 總額度與壓縮、glTF 父優先層級／多骨架隔離／獨立預設材質／拓撲轉換、並行貼圖批次隔離、Worker 降級與狀態機、390 px 響應式介面、JSON 射線拾取、Android / iOS 原生執行緒契約與鎖定可重現發佈 | 已完成（v1.0.3 正式發佈） |
| **v1.0.4** | v1.0.3 複審硬化：glTF／場景圖／骨架全鏈路迭代化與配置前預算（含解碼前影像標頭驗證）、WebGPU 前置裝置請求與雙路徑新畫布自動降級、Worker 交易式初始化、`strictTextures` 明確語意、Android 世代防護、iOS 中止回報與多骨架穩定動畫槽位 | 已完成（v1.0.4 正式發佈） |
| **v1.0.5** | v1.0.4 複審收斂：React / Vue 降級畫布重新綁定與卸載還原、稀疏 `SkinAnimationTable` 與 64 關節強制邊界、預表面脫離畫布復用、引擎 256 MiB 常駐預算、Fail-Closed 貼圖標頭與嚴格子樹回滾、Lavapipe 序列 GPU CI 與精確 SHA Release 門檻 | 已完成（v1.0.5 正式發佈） |
| **v1.0.6** | v1.0.5 複審收斂：解析期聯合預算與中繼資料計費、WASM 墓碑槽位與 `import_id` 所有權真實回滾、雙重失敗交易式畫布還原與已污染畫布追蹤、原生 iOS / Android 鎖內預扣與 Web 未知影像格式 Fail-Closed、獨立 macOS CI 工作流與原子化 Release 發佈 | 已完成（v1.0.6 正式發佈） |
| **v1.1.0** | 程序化渲染管線：`@ogre-wm/sdk/procedural`、`MeshRenderer`、`FramePacer`、WebGPU 預蒙皮姿勢復用、鏡頭偏移、`setNodeTransforms`、`seekAnimation` 與 `CharacterAppearance` | 已完成（v1.1.0） |
| **v1.2.0** | 階段 B 渲染品質升級：HDRI Skybox 通道、多級 Dual Kawase Bloom、可選 MSAA 4x（WebGL 2 安全降級 1x）、聚光燈透視陰影、glTF `KHR_materials_unlit` / `KHR_texture_transform` / 顯式 `TANGENT` 與可選 `ktx2-transcode`（Zstd） | 已完成（v1.2.0 本機驗證） |
| **v1.3.0** | 階段 C 效能剖析與生態擴充：跨平台 GPU `TIMESTAMP_QUERY` 耗時分析（Web / iOS / Android）、SSIM 黃金影像 GPU 回歸測試、獨立 `ogre-physics-rapier` 物理外掛與 React / Vue / Next.js 啟動樣板 | 已完成（v1.3.0 本機驗證） |

> 專案策略紀錄：`v0.1.0` 至 `v0.9.0` 全部於本機完成開發、封版與三端實機驗證，並於 `v1.0.0` 正式凍結公開 API 後統一推送至 GitHub 與啟用 CI / Pages / Release。

---

## 二、 各階段實際交付明細

### Milestone 1（M1）：Web 端真實 GPU 渲染閉環（已完成）
1. `ogre-render` 完成 `PbrRenderer`：`wgpu::Surface`、Depth Texture、`GpuMesh` / `GpuTexture` 資源池與動態對齊 Uniform Buffer。
2. 實作雙 WASM 套件建置（[build-wasm.sh](../scripts/build-wasm.sh)）：純 WebGPU 輕量包壓縮後 **209.2 KB gzip**（低於 400 KB 門檻），WebGL 2 降級包按需動態載入。
3. `@ogre-wm/sdk` 完成 `OgreRoot.create` 雙包自動載入與 `OrbitCameraController`（滑鼠拖曳、滾輪縮放、行動端雙指捏合）。

### Milestone 2（M2）：現代 PBR 資產管線與 OGRE 資產相容層（已完成）
1. `ogre-assets` 移除 `gltf` 預設軟體影像編解碼依賴，實作 KTX2 標頭解析器、程序紋理生成、glTF 2.0 完整節點階層與蒙皮動畫（`Skeleton` / `AnimationClip`）。
2. 擴充 OGRE 資產相容器：`.material` 支援 `texture_unit`、`scene_blend`、`alpha_rejection`、`depth_write`；新增 `.mesh.xml` 與 DotScene `.scene` 解析器。
3. `ogre-render` 升級 [pbr.wgsl](../crates/ogre-render/src/shaders/pbr.wgsl) 為完整 Cook-Torrance GGX BRDF、多光源陣列（最多 4 盞）、程序半球 IBL、切線空間法線貼圖與 3x3 PCF 方向光陰影貼圖（[shadow.wgsl](../crates/ogre-render/src/shaders/shadow.wgsl)）。

### Milestone 3（M3）：行動端原生渲染閉環（已完成）
1. `ogre-mobile` 實作 `SurfaceLifecycleState` 狀態機（`Detached` / `Attached` / `Paused`）與 `raw-window-handle` 原生視窗綁定（iOS `UiKitWindowHandle`、Android `AndroidNdkWindowHandle`），並通過 15 輪連續背景暫停 / 恢復 / 旋轉 / 卸載單元測試。
2. 完成 Swift（[OgreMetalView.swift](../apps/mobile-shell/ios/OgreMetalView.swift)）、C 標頭（[OgreMobile.h](../apps/mobile-shell/ios/include/OgreMobile.h)）、SPM（[Package.swift](../Package.swift)）與 Kotlin（[OgreSurfaceView.kt](../apps/mobile-shell/android/ogre-sdk/src/main/java/org/ogrewm/mobile/OgreSurfaceView.kt)）觸控手勢與生命週期封裝。
3. 本機實測產出 `OgreMobile.xcframework`（arm64 實機 + 模擬器）與 Android `arm64-v8a/libogre_mobile.so`。

### Milestone 4（M4）：Ogre-Next 進階管線與開源發佈基建（已完成）
1. 實作宣告式 Compositor 管線（[compositor.rs](../crates/ogre-render/src/compositor.rs) 與 [postprocess.wgsl](../crates/ogre-render/src/shaders/postprocess.wgsl)）：HDR 離屏著色、Bloom、FXAA 與 ACES Filmic Tone Mapping。
2. 實作 GPU Instancing 批次器（`VertexStepMode::Instance`）與視錐裁剪（`Frustum` / `Aabb`），50,000 節點單幀 CPU 處理僅 0.987 ms。
3. 完成互動式 Web Playground 與 Scene Graph Inspector（[index.html](../apps/web-demo/index.html) / [main.ts](../apps/web-demo/src/main.ts)）。
4. 完成 CI 體積預算卡關（[ci.yml](../.github/workflows/ci.yml)）、Tag 自動發佈工作流（[release.yml](../.github/workflows/release.yml)）與實測基準報告（[BENCHMARKS.md](BENCHMARKS.md)）。

### Phase 2（v0.2.0）：GPU 硬體蒙皮、Split-Sum IBL 與射線拾取（已完成）
1. 實作 64 關節 GPU 骨骼蒙皮管線（`Vertex` 56 bytes、`SkinUniform` 4096 bytes）、`AnimationPlayer` 雙片段 Cross-Fade 與 Metal 離屏蒙皮像素回歸測試。
2. 實作零依賴 Radiance `.hdr` 解析器、5 層預濾波環境貼圖與 64x64 GGX BRDF LUT（[ibl.rs](../crates/ogre-render/src/ibl.rs)），以及 KTX2 Level-Index 與 BC7 / ETC2 / ASTC 硬體壓縮紋理上傳。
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
1. 建立大括號感知串流詞法器 [ogre_lexer.rs](../crates/ogre-assets/src/ogre_lexer.rs)，使 `.material` / `.particle` / `.compositor` 同步支援單行與多行語法。
2. 行動端（C-ABI / JNI / Swift / Kotlin）全面補齊 Debug Draw、OGRE Compositor / Particle、GPU GC 與 iOS / Android HUD `AABB` 切換按鈕。
3. 完成 `PbrRenderer::from_offscreen_canvas`、`attachOgreWorkerHost`、擴充版 Web Playwright E2E 與跨語言版本同步腳本 [sync-version.sh](../scripts/sync-version.sh)。

### v0.8.0：綜合壓力基準、文件全面同步與三端實機稽核（已完成）
1. 新增 [bench_v08_stress.rs](../crates/ogre-render/examples/bench_v08_stress.rs) 完成 50,000 節點 LOD、16 骨架、10,000 粒子、1,000 實體射線拾取與 Metal 離屏全管線實測。
2. 新增 [MIGRATION_FROM_OGRE.md](MIGRATION_FROM_OGRE.md) 並全面同步 `README.md`、`docs/API.md`、`docs/ARCHITECTURE.md`、`docs/BENCHMARKS.md` 與 `CHANGELOG.md`。
3. 通過 Rust、雙 WASM、TypeScript、`npm pack`、WebGPU / WebGL 2 E2E、iOS Simulator Metal 與 Android Emulator Vulkan 三端實機稽核。

### v0.9.0：Release Candidate 硬化與 CI / 封裝就緒（已完成）
1. 修正 glTF 內嵌紋理索引與 sRGB / Linear 色彩空間分類，並補齊 iOS CoreGraphics 與 Android BitmapFactory `loadGltfWithTextures` 解碼閉環。
2. 補齊含真實內嵌 PNG 與 Clearcoat 之複合 `.glb` 瀏覽器 E2E 上傳測試，以及 `attachOgreWorkerHost` 生命週期單元測試。
3. 修復 CI / Release 工作流（Lavapipe、雙 ABI Android `.aar`、crate 內部版本相依、`cargo doc` 零警告與乾淨 `npm pack` tarball）。

### v1.0.0：API 凍結、開源標準化與 GitHub 首次公開發佈（已完成）
1. 凍結 SemVer 1.0.0 公開 API（`ogre-core`、`ogre-assets`、`ogre-render`、`@ogre-wm/sdk`、C-ABI / Swift / Kotlin），補齊 crates.io `readme`/`keywords`/`categories` 與 `SECURITY.md` / Issue / PR 範本。
2. 升級 `release.yml` 自動建立 GitHub Release 並永久掛載 `OgreMobile.xcframework.zip`、`ogre-sdk-release.aar` 與 `ogre-wm-sdk-1.0.0.tgz`。
3. 清除全部文件中之本機絕對路徑為 GitHub 相對連結，通過三端實機與自動化終審並推送至 GitHub 公開倉庫。

---

## 四、 後 v1.0 演進計畫（v1.0.1 至 v1.3.0）

### v1.0.1：全棧深度稽核與安全硬化（已完成）
1. 完成 Rust 解析器溢位 / OOM / 循環骨架防護、WGSL 一致性與 `safe_normalize` 修正、按需上傳 GPU 資源 GC 修復，以及 iOS `DisplayLinkProxy` 與 Android 多指手勢 / 直通 Alpha 硬化。
2. 全工作流升級至原生 Node 24 Actions 與 `wasm-pack v0.15.2`，消除全部 Node 20 警告，達成 `CI`、`Pages` 與 `Release` 全綠。

### v1.0.2：階段 A 生態分發閉環（已完成）
1. 新增 [package-ios-xcframework.sh](../scripts/package-ios-xcframework.sh) 修正 `OgreMobile.xcframework.zip` 頂層目錄結構（使 `OgreMobile.xcframework/Info.plist` 位於壓縮檔根目錄），並將 [Package.swift](../Package.swift) 切換為遠端 `.binaryTarget(url:checksum:)` 通過真實 `swift package resolve` 驗證。
2. 為 Android `:ogre-sdk` 補齊 `maven-publish`（含 `sourcesJar`、MIT POM 與 GitHub Packages Maven Registry 自動發佈），並為 `@ogre-wm/sdk` 新增專用 [packages/sdk/README.md](../packages/sdk/README.zh-Hant.md)。
3. 驗證 `ogre-core`、`ogre-assets` 與 `ogre-render` crates.io 封裝預演，並於 `README.md` 補齊 CI / Pages / Release 狀態徽章與四端標準安裝指南。

### v1.0.3：安全硬化、glTF / Worker 正確性與可重現發佈（已完成）
1. 完成外部深度檢討全部 13 項修補與 iOS 原生執行緒契約同步：HDR 64 MiB 預算與零配置掃描線預驗證、Binary Mesh 共用頂點壓縮與總額度、glTF 選定場景父優先層級／多骨架動畫隔離／`STEP` 插值／獨立預設材質／`TriangleStrip` 與 `TriangleFan` 展開，以及並行 glTF 內嵌貼圖批次隔離與釋放保護。
2. 修正 Offscreen Worker `auto` 降級至 WebGL 2 與生命週期狀態機、`OgreRoot` 真實後端回報與明確失敗介面、結構化 JSON 射線拾取，以及 320 / 390 / 430 px 響應式行動 Playground。
3. 納入 `Cargo.lock` 版控、全面採用 `--locked` 與 `npm ci`、釘選 GitHub Actions Commit SHA 與 Rust `1.100.1`、啟用 `wasm-pack` SHA-256 校驗與 `release.yml` Checksum Fail-Closed 保護。

### v1.0.4：複審全量硬化與多骨架契約完備（已完成）
1. 將 glTF 匯入器、場景圖世界矩陣與骨架解析全面迭代化，並在配置與解碼前完成 Accessor / Sparse / 索引展開 / 影像標頭尺寸預算檢核。
2. 調整 WebGPU 裝置初始化順序先於 Surface 建立，並於 Window 與 Worker 雙路徑補齊 `auto` 新畫布自動降級至 WebGL 2（嚴格 `webgpu` 不降級）。
3. 落實 Worker 交易式初始化與 `strictTextures` 嚴格語意，補齊 Android `engineGeneration` 防護、iOS 中止回報與多骨架 1 對 1 動畫槽位及 `playSkeletonAnimation` 介面。

### v1.0.5：轉接器降級生命週期、稀疏動畫表、常駐預算與精確 SHA 發佈門檻（已完成）
1. 修復 React / Vue 轉接器於後期畫布降級後事件與尺寸脫鉤，新增 `onCanvasReplaced`、`session.canvas` 與預設 DOM 替換卸載還原；同步支援預表面未觸碰畫布（含脫離 DOM 畫布）直接復用啟動 WebGL 2。
2. 將多骨架動畫表重構為稀疏 `SkinAnimationTable` 消除 256 × 256 平方級記憶體成長，強制 64 關節 GPU 調色盤與非零權重索引驗證，並於 WASM 與行動端導入 256 MiB 常駐資產預算、支援格式 Fail-Closed 標頭預檢與 `strictTextures` 子樹自動回滾。
3. 強化 GPU CI 輸出實際 `wgpu::AdapterInfo`、以 `OGRE_REQUIRE_GPU_TESTS=1` 禁止靜默略過並序列執行 Lavapipe 測試，且於 `release.yml` 納入完整 Rust／Lavapipe／macOS Metal 精確 SHA 發佈門檻。

### v1.0.6：所有權真實回滾、交易式畫布還原、原生鎖內預扣與原子化發佈（已完成）
1. 新增 `load_gltf_from_slice_with_budget` 與中繼資料完整計費，並於 WASM 導入 `GltfImportRecord`、墓碑槽位與尾部回收，讓嚴格失敗回滾、0 根節點匯入與祖先刪除皆真實釋放未共用 CPU / GPU 資源、骨架與精確常駐位元組。
2. 實作 `OgreRoot.create` 雙重失敗交易式畫布還原、`WeakSet` 已污染畫布追蹤，以及 React / Vue 轉接器 `onReady` / `onCanvasReplaced` 拋錯與中途 `dispose()` 清理及 ref 還原通知。
3. 補齊 iOS / Android 鎖內解碼前原子預扣、Web 未知影像格式 Fail-Closed 預設策略；將 macOS CI 拆分至獨立 `macos-ios.yml` 消除與正式 Release 的 Mac Runner 爭用，並將 `release.yml` 升級為全平台驗證全數通過後才發佈之原子流程。

### v1.1.0：程序化渲染管線、`MeshRenderer` 與 WebGPU 效能最佳化（已完成）
1. 新增 `@ogre-wm/sdk/procedural` 零相依程序化場景圖、疊加動畫、阻尼彈簧、`TwoBoneIK` 與 `ParadeRing`，並於雙 WASM 匯出 `MeshRenderer` 串流介面與 `FramePacer` 畫格排程。
2. 實作 WebGPU Compute 預蒙皮姿勢復用、`ShiftedPerspective` 鏡頭偏移、`setNodeTransforms` 批次變換、`seekAnimation` / `getSkinMatrices` 重播 API 與 `CharacterAppearance` 區域花紋上色。

### v1.2.0：階段 B 渲染品質與資產標準升級（已完成）
1. 新增複用 Split-Sum IBL 環境貼圖之 HDRI Skybox 通道（[skybox.wgsl](../crates/ogre-render/src/shaders/skybox.wgsl)）、多級 Dual Kawase Bloom（[bloom.wgsl](../crates/ogre-render/src/shaders/bloom.wgsl)）與可選 MSAA 4x（WebGL 2 自動降級 1x + FXAA）。
2. 擴充 4 分區陰影圖集補齊聚光燈透視陰影投影；實作 glTF `KHR_materials_unlit`、四槽位獨立 `KHR_texture_transform`、13-bit 八面體封裝顯式頂點 `TANGENT`，以及 Feature-Gated `ktx2-transcode`（純 Rust `ruzstd` 串流限額解壓）。

### v1.3.0：階段 C GPU 剖析、黃金影像與生態外掛（已完成）
1. 跨平台接入 `wgpu::Features::TIMESTAMP_QUERY`（WebGPU / iOS Metal / Android Vulkan），於 Web Playground Inspector / HUD 與行動端 Swift / Kotlin 介面輸出 Pre-Skinning / Shadow / Scene / PostProcess 分段毫秒耗時與常駐資產統計。
2. 於 `headless.rs` 實作 8×8 視窗 SSIM 指標與 `v1.2.0` 全功能視覺回歸測試；新增獨立純 Rust [crates/ogre-physics-rapier](../crates/ogre-physics-rapier/src/lib.rs) 物理外掛與 [examples/react-starter](../examples/react-starter/README.md) / [examples/vue-starter](../examples/vue-starter/README.md) / [examples/nextjs-starter](../examples/nextjs-starter/README.md) 最小啟動樣板。
