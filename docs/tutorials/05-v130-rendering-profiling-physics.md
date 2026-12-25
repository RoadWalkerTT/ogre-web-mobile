# 05 · v1.3.0 進階渲染、GPU 剖析、Rapier 物理外掛與框架樣板

[English](05-v130-rendering-profiling-physics.en.md) · **繁體中文** · [简体中文](05-v130-rendering-profiling-physics.zh-Hans.md)　|　[文件目錄](../README.md)

本手冊說明 OgreWM `v1.1.0` 至 `v1.3.0` 的完整升級功能，包含 HDRI Skybox、多級 Dual Kawase Bloom、可選 MSAA 4x、聚光燈陰影、glTF 2.0 擴充、可選 KTX2 Zstd 解壓模組、跨平台 GPU `TIMESTAMP_QUERY` 剖析、獨立 `ogre-physics-rapier` 物理外掛、SSIM 黃金影像回歸與多框架啟動樣板。

---

## 一、 HDRI Skybox、多級 Kawase Bloom 與可選 MSAA 4x

在 `OgreRoot.setCompositor` 中可即時開關背景 Skybox（直接複用既有 Split-Sum 預濾波環境貼圖，於 `z = 1.0` 深度測試下零過度繪製）、多級半解析度／四分之一解析度 Dual Kawase Bloom 與可選 MSAA 4x：

```ts
root.setCompositor({
  shadowsEnabled: true,
  toneMappingEnabled: true,
  exposure: 1.15,
  bloomIntensity: 0.28,
  fxaaEnabled: true,
  iblIntensity: 0.4,
  environment: "studio",
  skyboxEnabled: true,
  skyboxRoughness: 0.15, // 0.0 清晰天空盒，1.0 柔和散景背景
  msaaSamples: 4,        // WebGPU / Metal / Vulkan 啟用 4x；WebGL 2 自動安全降級為 1x
});
```

在原生行動端同樣透過向後相容介面啟用：

* **iOS（Swift）**：`engine.configureSkyboxAndMsaa(skyboxEnabled: true, skyboxRoughness: 0.15, msaaSamples: 4)`
* **Android（Kotlin）**：`ogreView.configureSkyboxAndMsaa(skyboxEnabled = true, skyboxRoughness = 0.15f, msaaSamples = 4)`

---

## 二、 聚光燈透視陰影與 glTF 2.0 擴充

1. **4 區塊陰影圖集（2048 × 512）**：前 3 區為方向光 CSM（3 級聯），第 4 區為主要 `LightType::Spot` 透視陰影貼圖，並支援 3×3 PCF 柔邊採樣，不額外增加著色器紋理綁定數（維持 WebGL 2 規範）。
2. **`KHR_materials_unlit`**：無光照材質於 `pbr.wgsl` 直接輸出 `albedo + emissive`，略過直接光、IBL 與陰影運算，同時保留 Alpha 遮罩／混合與 UV 轉換。
3. **`KHR_texture_transform`**：支援 `baseColorTexture`、`normalTexture`、ORM 與 `emissiveTexture` 四通道各自獨立的 `offset`、`rotation`、`scale` 仿射轉換。
4. **頂點 `TANGENT` 直讀**：`ogre-assets` 自動讀取 glTF `TANGENT`（`[tx, ty, tz, handedness]`）並以 13 位元八面體壓縮寫入頂點串流（不增加頂點屬性插槽數，完全相容 WebGL 2 16 屬性上限），於片元著色器執行 Gram-Schmidt 正交 MikkTSpace 法線貼圖。
5. **可選 KTX2 Zstd 轉碼模組（`ktx2-transcode` feature）**：預設關閉以維持純 WebGPU WASM 體積低於 400 KiB gzip；啟用後透過 `TextureData::from_ktx2_bytes_transcoded` 支援受 64 MiB 上限保護的串流式 Zstd 解壓（防止解壓炸彈）。

---

## 三、 跨平台 GPU 效能剖析（`TIMESTAMP_QUERY`）

`PbrRenderer::profile(true)` 在任何支援 `wgpu::Features::TIMESTAMP_QUERY` 的後端（WebGPU、Metal、Vulkan）皆可非阻塞讀取四階段毫秒耗時（`preSkinMs`、`shadowMs`、`sceneMs`、`postMs`）：

```ts
const supported = root.setGpuProfilingEnabled(true);
root.startRenderingLoop((stats) => {
  const res = root.getResourceStats();
  const timings = supported ? root.getGpuTimings() : null;
  if (timings) {
    console.log(
      `Frame #${timings.frame} | MSAA ${res.activeMsaaSamples}x | ` +
      `Shadow ${timings.shadowMs.toFixed(2)}ms | Scene ${timings.sceneMs.toFixed(2)}ms | Post ${timings.postMs.toFixed(2)}ms`
    );
  }
});
```

* **iOS（Swift）**：`engine.setGpuProfilingEnabled(true)` 與 `engine.gpuTimings()`、`engine.residentAssetBytes()`。
* **Android（Kotlin）**：`ogreView.setGpuProfilingEnabled(true)` 與 `ogreView.getGpuTimings()`、`ogreView.residentAssetBytes()`。

---

## 四、 獨立 `ogre-physics-rapier` 物理外掛

`ogre-physics-rapier` 實作 `ogre_core::PhysicsWorld`，完全獨立於 `ogre-wasm`，不增加預設瀏覽器套件體積：

```rust
use ogre_core::{PhysicsWorld, RigidBodyDesc, SceneManager, Vec3};
use ogre_physics_rapier::RapierPhysicsWorld;

let mut scene = SceneManager::new("PhysicsDemo");
let root = scene.root_scene_node();
let crate_node = scene.create_scene_node(root, "Crate").unwrap();

let mut physics = RapierPhysicsWorld::default();
physics.add_static_ground(0.0, 25.0);
let body = physics.add_body(RigidBodyDesc {
    node: crate_node,
    position: Vec3::new(0.0, 4.0, 0.0),
    velocity: Vec3::ZERO,
    half_height: 0.5,
    mass: 1.0,
    restitution: 0.5,
    is_static: false,
});

physics.apply_impulse(body, Vec3::new(3.0, 0.0, 0.0));
physics.step(1.0 / 60.0);
physics.sync_to_scene(&mut scene);
scene.update_scene_graph();
```

---

## 五、 SSIM 黃金影像回歸與多框架啟動樣板

1. **SSIM 視覺回歸**：`ogre_render::OffscreenFrame::ssim_rgb(&other)` 以 8×8 區塊結構相似性指標驗證 Metal 與 Lavapipe 離屏渲染結果，覆蓋 Skybox、Kawase Bloom、MSAA 4x、聚光燈陰影、無光照材質、UV 轉換與顯式切線。
2. **最小啟動樣板**：
   * React 19 + Vite：[examples/react-starter](../../examples/react-starter/README.md)
   * Vue 3 + Vite：[examples/vue-starter](../../examples/vue-starter/README.md)
   * Next.js 15 App Router（SSR 安全動態載入）：[examples/nextjs-starter](../../examples/nextjs-starter/README.md)
