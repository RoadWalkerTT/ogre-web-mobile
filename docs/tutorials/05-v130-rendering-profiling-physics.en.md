# 05 · v1.3.0 Rendering Upgrades, GPU Profiling, Rapier Physics & Starter Templates

**English** · [繁體中文](05-v130-rendering-profiling-physics.md) · [简体中文](05-v130-rendering-profiling-physics.zh-Hans.md)　|　[Documentation](../README.en.md)

This handbook covers OgreWM's `v1.1.0` through `v1.3.0` capabilities: HDRI Skybox, multi-stage Dual Kawase Bloom, optional MSAA 4x, spot-light perspective shadows, glTF 2.0 extensions, optional KTX2 Zstd supercompression inflation, cross-platform GPU `TIMESTAMP_QUERY` profiling, the standalone `ogre-physics-rapier` plugin, SSIM golden-image regression testing, and framework starter templates.

---

## 1. HDRI Skybox, Multi-Stage Kawase Bloom, and Optional MSAA 4x

Toggle the HDRI Skybox (reusing the Split-Sum prefiltered environment texture at `z = 1.0` depth `LessEqual` for zero overdraw), half/quarter-resolution Dual Kawase Bloom, and optional MSAA 4x through `OgreRoot.setCompositor`:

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
  skyboxRoughness: 0.15, // 0.0 sharp environment, 1.0 soft blurred backdrop
  msaaSamples: 4,        // 4x on WebGPU / Metal / Vulkan; safe automatic fallback to 1x on WebGL 2
});
```

Native mobile bindings expose the same controls without breaking the legacy compositor ABI:

* **iOS (Swift)**: `engine.configureSkyboxAndMsaa(skyboxEnabled: true, skyboxRoughness: 0.15, msaaSamples: 4)`
* **Android (Kotlin)**: `ogreView.configureSkyboxAndMsaa(skyboxEnabled = true, skyboxRoughness = 0.15f, msaaSamples = 4)`

---

## 2. Spot Light Shadows, glTF 2.0 Extensions, and KTX2 Zstd Feature

1. **4-Tile Shadow Atlas (2048 x 512)**: Tiles `0..3` store the 3-cascade directional CSM; tile `3` stores the primary `LightType::Spot` perspective shadow map with 3x3 PCF filtering while keeping the shader within WebGL 2 texture limits.
2. **`KHR_materials_unlit`**: Bypasses direct PBR lighting, IBL, and shadows in `pbr.wgsl`, outputting `albedo + emissive` while preserving alpha mask/blend and UV transforms.
3. **`KHR_texture_transform`**: Supports independent `offset`, `rotation`, and `scale` affine transforms for albedo, normal, ORM, and emissive texture slots.
4. **Vertex `TANGENT` Direct Read**: `ogre-assets` parses glTF `TANGENT` (`[tx, ty, tz, handedness]`) and packs it via 13-bit octahedral encoding into the existing 16-attribute vertex layout (WebGL 2 compliant) for Gram-Schmidt MikkTSpace normal mapping.
5. **Optional `ktx2-transcode` Feature**: Off by default so the slim WebGPU WASM bundle stays under 400 KiB gzip. When enabled, `TextureData::from_ktx2_bytes_transcoded` inflates Zstd-supercompressed KTX2 mip payloads via streaming `ruzstd` with a strict 64 MiB bomb-protection cap.

---

## 3. Cross-Platform GPU Profiling (`TIMESTAMP_QUERY`)

`PbrRenderer::profile(true)` captures non-blocking millisecond durations (`preSkinMs`, `shadowMs`, `sceneMs`, `postMs`) on any backend advertising `wgpu::Features::TIMESTAMP_QUERY` (WebGPU, Metal, Vulkan):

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

* **iOS (Swift)**: `engine.setGpuProfilingEnabled(true)`, `engine.gpuTimings()`, and `engine.residentAssetBytes()`.
* **Android (Kotlin)**: `ogreView.setGpuProfilingEnabled(true)`, `ogreView.getGpuTimings()`, and `ogreView.residentAssetBytes()`.

---

## 4. Standalone `ogre-physics-rapier` Plugin

`ogre-physics-rapier` implements `ogre_core::PhysicsWorld` using `rapier3d` as a separate crate with zero bytes added to default WASM builds:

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

## 5. SSIM Golden-Image CI & Framework Starter Templates

1. **SSIM Visual Regression**: `ogre_render::OffscreenFrame::ssim_rgb(&other)` evaluates 8x8 windowed Structural Similarity across Metal and Lavapipe GPU tests covering Skybox, Kawase Bloom, MSAA 4x, Spot Shadows, `KHR_materials_unlit`, `KHR_texture_transform`, and explicit `TANGENT`.
2. **Minimal Starter Templates**:
   * React 19 + Vite: [examples/react-starter](../../examples/react-starter/README.md)
   * Vue 3 + Vite: [examples/vue-starter](../../examples/vue-starter/README.md)
   * Next.js 15 App Router (SSR-safe dynamic import): [examples/nextjs-starter](../../examples/nextjs-starter/README.md)
