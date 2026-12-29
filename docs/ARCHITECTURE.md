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
   * WebGPU 在兩種 WASM 中都會為三盞平行光按需建立片段著色器。一般表面依不透明、雙面及透明分組。只有同一組所有材質的透明塗層強度均為零時才移除第二層反射運算。改變光源類型、數量或不透明組的塗層狀態會使不相容的預錄指令失效。動畫實例的材質旗標剛好為 72 時，才會固定取樣分支。燈光、貼圖、顏色、花紋及陰影仍可即時變更。執行 `node scripts/verify-packed-web.mjs --lighting archive.tgz` 可核對直接繪製、畫面重用和預錄指令中的切換效果。
   * Android Vulkan 可選用 `ogre-render/android-specialized-lights`。這個 Cargo 功能對三盞平行光的一般表面及旗標為 72 的動畫實例按需建立包含常數的著色器。其他光源或動畫材質會使用通用管線。WebGL 2、Metal 和未啟用功能的 Vulkan 維持通用管線。
   * 整個場景的網格都符合條件，且未用骨骼或形變時，WebGL 2 只讀取繪製所需的頂點屬性。Metal 和 Vulkan 可透過 Cargo 功能 `ogre-render/native-rigid` 啟用同一路徑，並一併啟用 `native-paint`。此功能只適用於單一取樣，MSAA 沿用原有管線。若所有材質都只用法線貼圖（旗標 13）、不透明表面沒有透明塗層，而且場景使用一盞平行光和一盞點光，會快取專用的不透明著色器。即使材質資料未變，仍會逐幀確認條件。相機、法線貼圖、顏色、燈光及陰影仍可更新。
   * 上述平行光與點光的組合，以及三盞平行光的場景，在 WebGL 2 會展開直接光照迴圈。只有陣列索引固定，位置、顏色、強度、衰減、陰影過濾和累加順序均維持原有處理方式。其他組合沿用動態迴圈。封裝測試會一併核對生成的 GLSL 索引。
   * 只有 iOS Metal 模擬器會在首度繪製成組動畫網格時，先以同一組材質繪製一次，捨棄色彩和深度，再等候該次提交完成，以穩定首幀的紋理座標梯度。啟動測試須計入這次等候。實體裝置不會執行這個步驟。
   * WASM 以 14 個無須對齊的 64 位元整數逐位元比較每筆 112 位元組的實例資料，先檢查平移。畫面重用與差異上傳共用上次提交的實例副本。重新配置緩衝區會清除副本。排序、材質、相機、光源及提交成功與否仍須分別驗證。
   * `u_skin` 採動態偏移多骨架調色盤緩衝（槽位 `0` 為單位矩陣，槽位 `1..N` 為獨立角色骨架，自動倍增擴容），批次器依 `(material_id, mesh_id, skin_index, cast_shadows)` 分群減少狀態切換。
   * WebGPU 在 2 至 32 個角色共用頂點緩衝區且頂點數相同時，每個工作群組使用 64 個執行緒。每個執行緒只讀取一次頂點，依序套用每個角色獨立的骨骼矩陣、形變權重和模型變換。首項任務在 256 位元組的列內偏移 132 處記錄有效任務數，清單縮短後不會處理舊資料。來源不同或只繪製陰影時沿用逐姿勢路徑。
   * 對符合條件的單次取樣剛性場景，繪圖器會檢查所有接收陰影的物件邊界，包括不投射陰影的物件。只有整個場景超出第一層陰影的分界和安全距離，才略過最近一層。兩層的混合在分界前完成，每次深度比較均限制在該層的範圍。遇到未知邊界、形變、聚光燈陰影或接近分界的物件時保留完整貼圖。要擷取所有層，可呼叫 `set_shadow_receiver_culling(false)`。
   * 支援非均勻縮放法線矩陣（`cofactor_mat3` Inverse-Transpose）、13-bit 八面體封裝顯式頂點 `TANGENT`（於 `@location(9) color_tangent: vec4<f32>` 維持 WebGL 2 16 屬性上限）、`KHR_materials_unlit`、四槽位 `KHR_texture_transform`（有效座標集僅限 `TEXCOORD_0`，其他 UV 座標選擇會明確拒絕）、PBR Clearcoat、Double-Sided 專用管線、Split-Sum HDRI IBL + HDRI Skybox 背景（`skybox.wgsl`）、執行期可選 MSAA 4x（WebGL 2 自動降級 1x），以及透明物件由遠至近排序 Pass 與世界空間 `LineList` 除錯疊層。
3. **Pass 3：Compositor 與 Dual Kawase Bloom 後處理**：將 HDR 離屏紋理（`Rgba16Float`，WebGL 2 自動降級 `Rgba8Unorm`）經由多級 Dual Kawase Bloom（`bloom.wgsl`）、FXAA 與 ACES Filmic Tone Mapping 輸出至目標 Surface，並於支援 `TIMESTAMP_QUERY` 之後端（WebGPU / Metal / Vulkan）經由 `GpuTimer` 回報各通道毫秒耗時。
4. **顯存生命週期管理**：提供 `unload_mesh`、`unload_texture` 與 `gc_unused_resources` 主動回收未引用 VRAM。
5. **Android Vulkan 畫格提交**。 `PbrRenderer` 將有變動的骨架矩陣、實例變換與陰影參數寫入可重用的暫存緩衝區。預設先提交陰影、場景與泛光，再取得交換鏈影像，最後由同一佇列提交合成工作。若取得影像逾時，只重試一次，不會重複提交場景。若表面遺失或過期，則重新設定並回傳繪製次數為零的畫格。WebGPU、WebGL 2、Metal 與 Android GLES 維持單次提交。裝置須符合運算與儲存緩衝區限制才會共用姿勢計算，否則沿用頂點蒙皮。

   陰影繪製會在連續使用預先計算位置時沿用同一個位置緩衝區，以基底頂點選取角色。共用幾何資料時也能沿用索引緩衝區。運算著色器每次讀取兩個 32 位元數值，維持原本每個頂點 120 位元組的配置與變形、UV、權重及顏色的精度。

   執行 `bash scripts/build-android.sh` 時設定 `OGRE_ANDROID_VULKAN_QUEUE=1` 即可試用 Android 佇列最佳化。需要支援 `tomllib` 和 tar 資料過濾器的 Python 3.11.4 以上版本、`patch` 及 Cargo 本機快取中的鎖定套件。[建置輔助程式](../scripts/android-vulkan/stage.py) 比對 SDK 與應用程式的鎖定檔，在暫存目錄為 wgpu-core 24.0.5 和 wgpu-hal 24.0.4 的副本套用修補程式。一般 Cargo 建置沿用上游套件。更新相依套件時需重新驗證修補程式。

   啟用後會先記錄陰影、場景與泛光指令，取得交換鏈影像後將合成指令加入同一個指令緩衝區，只提交一次。若取得影像失敗，仍會提交一次已記錄的上傳與離屏指令，讓 GPU 與 CPU 的副本保持一致。佇列在提交前持有柵欄鎖並查詢進度，清理時只回收驅動程式已確認完成的工作。查詢失敗時沿用一般的提交後輪詢。主動等待仍會查詢即時進度。每個時間軸號誌會快取已確認的最大完成值，只有無法確認前一次使用結束時才會等待，逾時則避免過早重用號誌。

   設定 `OGRE_ANDROID_VULKAN_QUEUE=overlap` 後會先提交場景，再等待交換鏈影像。此模式沿用時間軸檢查，只允許標記過的離屏場景延後一次資源清理輪詢。合成時會執行輪詢，若無法取得影像則由渲染器主動輪詢。兩次提交都保留柵欄和資源追蹤。

   `OGRE_ANDROID_VULKAN_QUEUE=adaptive` 會在執行時選擇提交方式。顯示畫格預設沿用上述兩次提交。呼叫 `PbrRenderer::set_offscreen_capture(true)` 後，場景、合成及全尺寸紋理複製會一起提交，省去交換鏈影像的取得與呈現。渲染器會重用目標、紋理視圖和快照，直到尺寸變更或停止擷取。繪製後可透過 `captured_frame()` 存取使用表面格式的最新快照。如要保留快照，請在下一畫格前複製。將擷取設定為 `false` 即可恢復顯示。這些方法僅適用於 Android，擷取需要 Vulkan。

   可獨立設定 `OGRE_ANDROID_VULKAN_COVERAGE=1`，在色彩通道過濾不透明動畫實例的三角形。運算著色器依據視埠大小與裝置的次像素精度計算覆蓋範圍，精度上限為 8 位元。每個方向預留一格的距離，另加 0.0075 像素容納投影誤差。`portable` 設定使用 4 位元網格。過濾時保留索引順序，陰影沿用完整網格。此功能需要標準取樣位置、單一樣本、寬高均為偶數且每邊不超過 2048 像素、最多 32 個實例共用索引、支援運算、間接繪製及完整的 32 位元繪製索引，以及足夠的緩衝區容量。其他情況沿用一般實例繪製。`PbrRenderer::coverage_stats()` 會等待 GPU 完成，回傳輸入和提交的三角形數量及暫存區位元組數，僅供診斷結束後使用。 [ADR 0003](adr/0003-animated-instances.md)

   建置時設定 `OGRE_ANDROID_VULKAN_COVERAGE=fused`，可在分類三角形時直接投影，並在計算前綴和時重設每個實例的計數器。這會把運算派送次數由四次減至三次，也省去暫存螢幕座標的讀寫。共用頂點可能需要多次投影，建議在目標裝置上比較兩種模式。`1` 和 `portable` 仍使用投影快取。取樣位置、裁剪規則、保留邊界和輸出順序均維持不變。

   在 Android Vulkan 建置中，可同時啟用單次提交、覆蓋範圍過濾、非同步影像取得和批次動畫。這些選項不影響 WebGPU、WebGL 2 或 Metal。

   ```bash
   OGRE_ANDROID_VULKAN_QUEUE=1 OGRE_ANDROID_VULKAN_COVERAGE=1 \
   OGRE_ANDROID_VULKAN_PACING=1 OGRE_ANDROID_VULKAN_ANIMATION=1 \
   bash scripts/build-android.sh
   ```

   設定 `OGRE_ANDROID_VULKAN_PACING=1` 後，單次提交模式會在錄製指令時由背景執行緒取得當前畫格的交換鏈影像。一次只允許一個待處理的請求，合成前才等待結果。若無法建立執行緒，則改用同步取得。呼叫 `set_offscreen_capture(true)` 後會略過交換鏈，繪製後可透過 `captured_frame()` 讀取快照。下一畫格會覆寫快照。

   設定 `OGRE_ANDROID_VULKAN_ANIMATION=1` 後，共用同一頂點緩衝區且頂點數相同的 2 至 32 個相容姿勢可透過一次二維 GPU 派發計算。每個實例保留各自的骨骼矩陣、變形權重和模型變換。若資料或裝置限制不符，則逐一計算姿勢。覆蓋範圍過濾會在計算前綴和時一併產生各材質的間接繪製指令。

   渲染圖從顯示或快照輸出回溯所需的通道，並重用最近一次的執行計畫。場景通道結束時保留解析後的色彩，並以 `StoreOp::Discard` 捨棄暫用的深度和多重取樣附件。

   Android 的 HDR 泛光在尺寸足夠時，使用同一張 RGBA16Float 紋理上兩個 mip 層級的獨立視圖。預先過濾與降採樣時會清除各自的目標，升採樣時則載入半解析度的結果作加法混合。三組濾鏡參數共用一個依裝置要求對齊的 uniform 緩衝區。

   **Vulkan 自動排程。** 建置時搭配 `adaptive` 和 `auto`，即可比較分兩次提交與提早取得影像後單次提交的效果。

   ```bash
   OGRE_ANDROID_VULKAN_QUEUE=adaptive OGRE_ANDROID_VULKAN_PACING=auto \
   OGRE_ANDROID_VULKAN_ANIMATION=1 OGRE_ANDROID_VULKAN_COVERAGE=1 \
   bash scripts/build-android.sh
   ```

   啟用以上建置選項後，`PbrRenderer::set_android_submission("auto")` 會選擇預設的自動排程。傳入 `"single"` 可在錄製指令時並行取得影像，再一次提交。傳入 `"split"` 則先提交場景，再取得顯示影像。建置設定、後端或參數不支援時會回傳 `false` 並保留目前策略。離屏擷取始終只提交一次。

   自動模式從單次提交開始，重設後略過前 8 個間隔。每 20 幀中，若至少 10 幀在錄製指令後仍需等待取得影像達 2.5 毫秒，且完成通知延遲少於 5 幀，就試用分段提交。取樣間隔至少 4 幀，同一輪取樣最多只有一個未完成的回呼。若再提交兩幀仍未收到通知，就逐幀計為延遲，直到收到為止。通知時間受 wgpu 處理回呼的時機影響，只能提示佇列可能積壓，無法直接量度 GPU 執行時間。取樣無需額外等候或輪詢 GPU。

   切換時預留兩個間隔，再取 20 個間隔，以中位數的兩倍加上第 90 百分位數評分。試用策略的分數須降低超過 8% 才會勝出。試用分段提交時若有至少 5 幀完成通知延遲，也會回到單次提交。選定後維持 120 個間隔再恢復量測。若分段提交勝出，下一輪量測後會再次試用單次提交。取得影像失敗、間隔達 500 毫秒、調整尺寸、更改策略或切換擷取模式會重設量測並保留手動選擇。

   `PbrRenderer::android_scheduler_pressure()` 依次回傳錄製後等待取得影像至少 2.5 毫秒的幀數、完成通知延遲的幀數及試用次數。計數跨重設累積。只有自動模式會取樣完成通知並試用其他策略。

   `PbrRenderer::android_schedule_stats()` 回傳 `([combined, split, switches], driver_us)`。前三項分別累計單次和兩次提交模式下成功取得顯示影像的次數，以及策略切換次數（含試用切換）。重新取樣會保留計數。最近一次驅動程式取得影像的耗時以微秒計，包含重試，可能與指令錄製重疊，與渲染執行緒剩餘的等待時間有別。

   覆蓋範圍過濾在僅有一個候選像素中心時只測試一次。前綴和掃描交替使用兩列暫存資料，每步同步一次。若頂點著色器可讀取儲存緩衝區，已備妥姿勢且共用索引緩衝區和索引數的相容投影物件可用實例化方式繪製深度，各自保留世界座標位置的偏移量。其他物件沿用原有陰影路徑。

   `profile(true)` 成功後，可透過 `gpu_profile()` 非阻塞地讀取最新結果。每個 `times.frame` 只計一次。`times.scene_ms` 已包含 `visibility_ms` 與 `main_ms`。`bloom_ms` 涵蓋三個泛光通道，`times.post_ms` 僅量測合成。選用通道可能沒有樣本。兩個時間戳記可相同，解讀零值前請確認 `pre_skin_recorded`。`skipped_frames` 累計回讀槽佔滿、映射失敗及時間戳記無效造成的樣本缺失。只讀取最新結果時還可能漏掉較早完成的樣本。

---

## 四、 跨平台效能與穩定性控管

1. **雙 WASM 套件與體積卡關**：`wasm-webgpu`（純 WebGPU）維持於 400 KB gzip 門檻內，無 WebGPU 瀏覽器才按需載入 `wasm-webgl`。
2. **Web Worker 渲染隔離**：透過 `PbrRenderer::from_offscreen_canvas` 與 `attachOgreWorkerHost`，將場景更新與 GPU 命令編碼移出主 UI 執行緒。
3. **行動端安全狀態機**：
   * iOS 透過 `SurfaceLifecycleState` 於 `willResignActive` 立即阻斷 Metal 提交，防止背景崩潰。
   * Android 強制單一後端順序探測（`VulkanOnly -> WebGl2Fallback`），防止 `ANativeWindow` 同時連接 Vulkan 與 EGL 觸發 `VK_ERROR_NATIVE_WINDOW_IN_USE_KHR`，並以 `16 KB` 分頁對齊連結 `arm64-v8a` 滿足 Android 15+ 規範。
