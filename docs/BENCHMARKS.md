# OgreWM 實測效能與產物體積基準報告（v0.8.0）

本報告記錄於本機環境（macOS Apple Silicon `aarch64-apple-darwin`、Rust 1.100.1、`wasm-pack` 0.15.2、Vite 6.4.6、Android NDK 27.1）於 `--release` 模式實際量測之壓力基準與三端建置產物體積。

---

## 一、 v0.8.0 綜合壓力基準（Release）

測試程式：[bench_v08_stress.rs](file:///Users/eddylam/.gemini/antigravity/scratch/ogre-web-mobile/crates/ogre-render/examples/bench_v08_stress.rs)（`cargo run --release -p ogre-render --example bench_v08_stress`）

| 壓力項目 | 測試規模與條件 | 實測耗時 | 關鍵吞吐 / 狀態 |
| :--- | :--- | ---: | :--- |
| **DOD 場景圖 + 3 階距離 LOD + 批次化** | 50,000 動態旋轉節點、8 材質 x 3 LOD 層級 | **1.357 ms / 幀** | 轉換 0.500 ms + 裁剪/LOD/批次 0.856 ms；可見 10,069、裁剪 39,931、僅 **24** Draw Calls |
| **多骨架獨立骨骼動畫求值** | 16 角色 x 16 關節（共 256 根骨骼，200 幀平均） | **0.010 ms / 幀** | 單幀僅 10 微秒，可支撐大規模群體角色蒙皮 |
| **DOD 粒子模擬與實例矩陣打包** | 10,000 顆活躍粒子（100 幀平均，共 100 萬樣本） | **0.061 ms / 幀** | 物理積分 0.030 ms + `Mat4` 打包 0.030 ms，單一 Instanced Draw Call 繪製 |
| **3D 射線拾取查詢** | 1,000 個場景實體 AABB Slab 相交（500 次查詢） | **16.31 us / 次** | 命中率 486 / 500，單次點擊拾取低於 0.02 ms |
| **Metal 實機離屏全管線渲染** | `640 x 360`，3-CSM + 4 獨立骨架 + Clearcoat + Double-Sided + Morph + 讀回 | **224.56 ms**（冷啟動含裝置初始化） | 平均亮度 `121.26`，驗證多通道著色器與動態偏移無異常 |

### 基準對照：純 DOD 節點縮放線性度（[bench_dod.rs](file:///Users/eddylam/.gemini/antigravity/scratch/ogre-web-mobile/crates/ogre-render/examples/bench_dod.rs)）

| 節點與實體總數 | 材質種類 | 世界矩陣更新（ms） | 裁剪 + 批次合併（ms） | 單幀 CPU 總耗時（ms） | 可見實體 | 裁剪實體 | 最終 Draw Calls |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 1,000 | 4 | 0.014 ms | 0.029 ms | **0.043 ms** | 388 | 612 | **4** |
| 10,000 | 4 | 0.078 ms | 0.124 ms | **0.202 ms** | 2,317 | 7,683 | **4** |
| 50,000 | 8 | 0.392 ms | 0.595 ms | **0.987 ms** | 9,963 | 40,037 | **8** |

---

## 二、 跨平台建置產物體積與實機幀率（v0.8.0）

| 平台與產物 | 未壓縮大小 | gzip 壓縮大小 | 實機 / 模擬器實測備註 |
| :--- | ---: | ---: | :--- |
| Web 主套件（`wasm-webgpu/ogre_wasm_bg.wasm`） | 617.8 KB | **251.4 KB** | 純 WebGPU 薄層，遠低於 400 KB 預算門檻；Playwright WebGPU **60 FPS** |
| Web 降級套件（`wasm-webgl/ogre_wasm_bg.wasm`） | 2,047.8 KB | 791.3 KB | 含 `wgpu-core` + `naga`，按需載入；Playwright WebGL 2 **60 FPS** |
| Web Playground 應用 JS（`index.js`） | 24.8 KB | 8.1 KB | Vite 6.4.6 生產建置（183 ms），含即時 Inspector 與 OGRE 腳本編輯器 |
| iOS 原生套件（`OgreMobile.xcframework`） | 雙架構靜態函式庫 | N/A | `aarch64-apple-ios` + `aarch64-apple-ios-sim`，iOS 模擬器 Metal 即時渲染通過 |
| Android 多 ABI 函式庫（`ogre-sdk-release.aar`） | 4.1 MB | N/A | 含 `arm64-v8a`（16 KB 分頁對齊）+ `armeabi-v7a`，Android Emulator Vulkan 即時渲染通過 |

---

## 三、 與既有方案之架構特性對照

（註：下表為架構層級實證對照，未執行未安裝之第三方引擎同場跑分。）

| 比較項目 | OgreWM（Rust `wgpu` + TS / Swift / Kotlin） | Classic OGRE 14（C++ Emscripten） | 原生 JS 引擎（Three.js / Babylon.js） |
| :--- | :--- | :--- | :--- |
| 跨平台核心統一性 | 單一 Rust 核心涵蓋 WebGPU / WebGL 2 / Metal / Vulkan | 單一 C++ 核心，Web 限 WebGL 1 / 2 | 僅限 Web 執行環境 |
| 場景圖與記憶體模型 | 外部 OGRE OOP API，內部 SoA DOD 批次化 | 傳統 OOD 堆積物件 | JS 物件樹，受 GC 停頓影響 |
| 著色器維護成本 | 單一 WGSL 來源經 Naga 自動轉譯 | GLSL / HLSL / Metal 多套維護 | GLSL / WGSL 雙軌維護 |
| 行動端原生支援 | 原生 Metal（iOS SPM）與 Vulkan（Android `.aar`） | iOS GLES / Metal、Android GLES | 需透過 WebView 或獨立原生轉譯層 |
