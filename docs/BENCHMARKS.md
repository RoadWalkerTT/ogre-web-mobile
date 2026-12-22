# OgreWM 實測效能與產物體積基準報告

本報告記錄於本機環境（macOS Apple Silicon `aarch64-apple-darwin`、Rust 1.100.1、`wasm-pack` 0.15.2、Vite 6.4.6）實際量測之建置產物體積與 DOD 場景管線效能數據。

---

## 一、 DOD 場景圖、視錐裁剪與 GPU Instancing 批次化基準

測試程式：[bench_dod.rs](file:///Users/eddylam/.gemini/antigravity/scratch/ogre-web-mobile/crates/ogre-render/examples/bench_dod.rs)（`cargo run --release -p ogre-render --example bench_dod`）

每幀強制旋轉所有節點（最壞全髒情境），依序量測 SoA 世界矩陣傳播、Gribb-Hartmann 六平面視錐裁剪與 `(material_id, mesh_id)` GPU Instancing 批次合併耗時：

| 節點與實體總數 | 材質種類 | 世界矩陣更新（ms） | 裁剪 + 批次合併（ms） | 單幀 CPU 總耗時（ms） | 可見實體 | 裁剪實體 | 最終 Draw Calls |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 1,000 | 4 | 0.014 ms | 0.029 ms | **0.043 ms** | 388 | 612 | **4** |
| 10,000 | 4 | 0.078 ms | 0.124 ms | **0.202 ms** | 2,317 | 7,683 | **4** |
| 50,000 | 8 | 0.392 ms | 0.595 ms | **0.987 ms** | 9,963 | 40,037 | **8** |

**關鍵觀察**：
1. 在 50,000 個動態更新節點下，單幀 CPU 端場景更新、視錐裁剪與 Instancing 批次總耗時仍低於 **1 ms**（符合 120 FPS 8.33 ms 幀預算要求）。
2. 透過 `(material_id, mesh_id)` 實例批次合併，9,963 個可見實體僅需提交 **8 次** GPU Draw Call。

---

## 二、 跨平台建置產物體積實測

| 平台與產物 | 未壓縮大小 | gzip 壓縮大小 | 備註 |
| :--- | ---: | ---: | :--- |
| Web 主套件（`wasm-webgpu/ogre_wasm_bg.wasm`） | 508.7 KB | **206.6 KB** | 純 WebGPU 薄層，低於 400 KB 預算門檻 |
| Web 降級套件（`wasm-webgl/ogre_wasm_bg.wasm`） | 1,980.5 KB | 761.5 KB | 含 `wgpu-core` + `naga`，僅於無 WebGPU 瀏覽器按需載入 |
| Web Playground 應用 JS（`index.js`） | 17.6 KB | 5.9 KB | Vite 6.4.6 生產建置（191 ms） |
| iOS 原生套件（`OgreMobile.xcframework`） | 雙架構靜態函式庫 | N/A | 涵蓋 `aarch64-apple-ios` 與 `aarch64-apple-ios-sim` |
| Android 原生動態函式庫（`arm64-v8a/libogre_mobile.so`） | 8.2 MB | N/A | 以 Android NDK 27.1 編譯，含 Vulkan + GLES 3.0 後端 |

---

## 三、 與既有方案之架構特性對照

（註：下表為架構層級實證對照，未執行未安裝之第三方引擎同場跑分。）

| 比較項目 | OgreWM（Rust `wgpu` + TS SDK） | Classic OGRE 14（C++ Emscripten） | 原生 JS 引擎（Three.js / Babylon.js） |
| :--- | :--- | :--- | :--- |
| 跨平台核心統一性 | 單一 Rust 核心涵蓋 WebGPU / WebGL 2 / Metal / Vulkan | 單一 C++ 核心，Web 限 WebGL 1 / 2 | 僅限 Web 執行環境 |
| 場景圖與記憶體模型 | 外部 OGRE OOP API，內部 SoA DOD 批次化 | 傳統 OOD 堆積物件 | JS 物件樹，受 GC 停頓影響 |
| 著色器維護成本 | 單一 WGSL 來源經 Naga 自動轉譯 | GLSL / HLSL / Metal 多套維護 | GLSL / WGSL 雙軌維護 |
| 行動端原生支援 | 原生 Metal（iOS）與 Vulkan（Android） | iOS GLES / Metal、Android GLES | 需透過 WebView 或獨立原生轉譯層 |
