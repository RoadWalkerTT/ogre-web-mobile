# 05 · v1.3.0 进阶渲染、GPU 剖析、Rapier 物理插件与框架模板

[English](05-v130-rendering-profiling-physics.en.md) · [繁體中文](05-v130-rendering-profiling-physics.md) · **简体中文**　|　[文档目录](../README.zh-Hans.md)

本手册介绍 OgreWM `v1.1.0` 至 `v1.3.0` 的完整升级能力，涵盖 HDRI Skybox、多级 Dual Kawase Bloom、可选 MSAA 4x、聚光灯阴影、glTF 2.0 扩展、可选 KTX2 Zstd 解压模块、跨平台 GPU `TIMESTAMP_QUERY` 剖析、独立 `ogre-physics-rapier` 物理插件、SSIM 黄金影像回归与多框架启动模板。

---

## 一、 HDRI Skybox、多级 Kawase Bloom 与可选 MSAA 4x

通过 `OgreRoot.setCompositor` 可实时开关背景 Skybox（复用已有 Split-Sum 预滤波环境贴图，在 `z = 1.0` 深度测试下零过度绘制）、多级半分辨率／四分之一分辨率 Dual Kawase Bloom 与可选 MSAA 4x：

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
  msaaSamples: 4,        // WebGPU / Metal / Vulkan 启用 4x；WebGL 2 自动安全降级为 1x
});
```

原生移动端同样提供向后兼容接口：

* **iOS（Swift）**：`engine.configureSkyboxAndMsaa(skyboxEnabled: true, skyboxRoughness: 0.15, msaaSamples: 4)`
* **Android（Kotlin）**：`ogreView.configureSkyboxAndMsaa(skyboxEnabled = true, skyboxRoughness = 0.15f, msaaSamples = 4)`

---

## 二、 聚光灯透视阴影与 glTF 2.0 扩展

1. **4 区块阴影图集（2048 × 512）**：前 3 区用于方向光 CSM（3 级联），第 4 区用于主 `LightType::Spot` 透视阴影贴图与 3×3 PCF 柔边采样，不增加纹理绑定数（严格满足 WebGL 2 限制）。
2. **`KHR_materials_unlit`**：无光照材质在 `pbr.wgsl` 中直接输出 `albedo + emissive`，跳过直接光、IBL 与阴影计算，同时保留 Alpha 遮罩／混合与 UV 变换。
3. **`KHR_texture_transform`**：支持 `baseColorTexture`、`normalTexture`、ORM 与 `emissiveTexture` 四通道独立的 `offset`、`rotation`、`scale` 仿射变换。
4. **顶点 `TANGENT` 直读**：`ogre-assets` 读取 glTF `TANGENT` 并以 13 位八面体压缩写入现有 16 属性顶点流（兼容 WebGL 2 限制），在片元着色器中执行 Gram-Schmidt 正交 MikkTSpace 法线贴图。
5. **可选 KTX2 Zstd 转码模块（`ktx2-transcode` feature）**：默认关闭以确保精简 WebGPU WASM 维持低于 400 KiB gzip；启用后可通过 `TextureData::from_ktx2_bytes_transcoded` 进行受 64 MiB 上限保护的流式 Zstd 解压。

---

## 三、 跨平台 GPU 性能剖析（`TIMESTAMP_QUERY`）

`PbrRenderer::profile(true)` 可在任意支持 `wgpu::Features::TIMESTAMP_QUERY` 的后端（WebGPU、Metal、Vulkan）上非阻塞读取各阶段毫秒耗时（`preSkinMs`、`shadowMs`、`sceneMs`、`postMs`）：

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

* **iOS（Swift）**：`engine.setGpuProfilingEnabled(true)`、`engine.gpuTimings()` 与 `engine.residentAssetBytes()`。
* **Android（Kotlin）**：`ogreView.setGpuProfilingEnabled(true)`、`ogreView.getGpuTimings()` 与 `ogreView.residentAssetBytes()`。

---

## 四、 独立 `ogre-physics-rapier` 物理插件

`ogre-physics-rapier` 实现 `ogre_core::PhysicsWorld`，完全独立于 `ogre-wasm`，不增加默认浏览器包体积：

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

## 五、 SSIM 黄金影像回归与多框架启动模板

1. **SSIM 视觉回归**：`ogre_render::OffscreenFrame::ssim_rgb(&other)` 以 8×8 分块结构相似性指标验证 Metal 与 Lavapipe 离屏渲染，覆盖 Skybox、Kawase Bloom、MSAA 4x、聚光灯阴影、无光照材质、UV 变换与显式切线。
2. **最小启动模板**：
   * React 19 + Vite：[examples/react-starter](../../examples/react-starter/README.md)
   * Vue 3 + Vite：[examples/vue-starter](../../examples/vue-starter/README.md)
   * Next.js 15 App Router（SSR 安全动态导入）：[examples/nextjs-starter](../../examples/nextjs-starter/README.md)
