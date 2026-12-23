# Migration from classic OGRE 1.x / Ogre-Next to OgreWM

[繁體中文](../MIGRATION_FROM_OGRE.md) · **English** · [Documentation](README.md)

This guide helps existing C++ `OGRECave/ogre` and `Ogre-Next` developers map APIs, assess asset compatibility and adapt platform lifecycles when migrating to the OgreWM Rust `wgpu` core with TypeScript, Swift and Kotlin interfaces.

## 1. Core class and API mapping

| Classic OGRE / Ogre-Next (C++) | OgreWM Rust (`ogre-core` / `ogre-render`) | Web (`@ogre-wm/sdk`) | Notes |
| :--- | :--- | :--- | :--- |
| `Ogre::Root` | `PbrRenderer` + `SceneManager` | `OgreRoot.create(options)` | Slim WebGPU bundle; WebGL 2 fallback when allowed |
| `Ogre::SceneManager` | `ogre_core::SceneManager` | `root.getSceneManager()` | Familiar OOP façade, contiguous internal SoA storage |
| `Ogre::SceneNode` | `NodeHandle` (64-bit generational index) | `SceneNode` (bigint handle wrapper) | Generations prevent stale raw-pointer use |
| `Ogre::Entity` | `EntityHandle` + `Entity` | `Entity` / `node.attachNewEntity(...)` | Independent `skin_index`, `cast_shadows`, distance LOD |
| `Ogre::Camera` | `ogre_core::Camera` | `root.setCameraPosition/Target` | `screen_point_to_ray`, 3D ray picking |
| `Ogre::Light` | `ogre_core::Light` | Built-in multi-light array (Directional/Point/Spot) | Directional three-cascade CSM with 15% transition blending |
| `Ogre::HlmsPbsDatablock` | `ogre_assets::PbrMaterial` | `loadOgreMaterialScript` / `loadGltfWithTextures` | Metallic-roughness, clearcoat, double-sided, normal maps |
| `Ogre::SkeletonInstance` | `Skeleton` + `AnimationPlayer` | `spawnSkinnedBeam` / `playAnimation` | Dynamic multi-skeleton GPU palettes (slots `1..N`, max 64 joints per skin) |
| `Ogre::ParticleSystem` | `ogre_assets::ParticleSystem` | `sm.loadOgreParticleScript(...)` | DOD SoA simulation grouped into a single instanced draw call |
| `Ogre::CompositorWorkspace` | `ogre_render::CompositorConfig` | `root.setCompositor(...)` / `loadOgreCompositorScript` | HDR offscreen, bloom, FXAA, ACES, split-sum HDRI IBL |

## 2. Classic OGRE asset compatibility (v0.8.0 baseline)

| Format | Parser | Supported behavior |
| :--- | :--- | :--- |
| **glTF 2.0 (`.glb` / embedded `.gltf`)** | [gltf_loader.rs](../../crates/ogre-assets/src/gltf_loader.rs) | First-class node hierarchy, PBR, `KHR_materials_clearcoat`, morph targets, multi-skeleton animation and native embedded image decoding (`loadGltfWithTextures`) |
| **OGRE `.material`** | [ogre_material_parser.rs](../../crates/ogre-assets/src/ogre_material_parser.rs) | [Unified lexer](../../crates/ogre-assets/src/ogre_lexer.rs) supports multiline/inline `{ ... }`; maps `diffuse`, `specular`, `emissive`, `clearcoat`, `cull_hardware none`, `scene_blend`, `alpha_rejection`, `depth_write`, `texture_unit` |
| **OGRE `.mesh.xml` and binary `.mesh`** | [ogre_xml_parser.rs](../../crates/ogre-assets/src/ogre_xml_parser.rs), [ogre_binary_mesh.rs](../../crates/ogre-assets/src/ogre_binary_mesh.rs) | Classic `MeshSerializer_v1.100` blocks and XML submesh positions, normals, UVs |
| **OGRE DotScene (`.scene`)** | [ogre_xml_parser.rs](../../crates/ogre-assets/src/ogre_xml_parser.rs) | Nested `<node>` position/rotation/scale and `<entity>` material-name mapping |
| **OGRE `.skeleton.xml` and binary `.skeleton`** | [ogre_skeleton.rs](../../crates/ogre-assets/src/ogre_skeleton.rs) | Skeleton hierarchy reconstruction, inverse bind matrices, keyframe animation |
| **OGRE `.particle`** | [ogre_particle.rs](../../crates/ogre-assets/src/ogre_particle.rs) | `particle_system`, `quota`, `emitter`, `affector` (`LinearForce`), multiline and inline syntax |
| **OGRE `.compositor`** | [ogre_compositor.rs](../../crates/ogre-assets/src/ogre_compositor.rs) | `shadows`, `tone_mapping`, `fxaa`, `exposure`, `bloom_intensity`, `ibl_intensity`, `environment` |
| **KTX2 (`.ktx2`) and Radiance HDR (`.hdr`)** | [texture.rs](../../crates/ogre-assets/src/texture.rs), [ibl.rs](../../crates/ogre-render/src/ibl.rs) | KTX2 level index, direct BC7/ETC2/ASTC compressed upload; uncompressed and RLE Radiance HDR prefiltering |

## 3. Architecture differences and migration guidance

### Ownership and memory model

Classic OGRE allocates `SceneNode*` and `Entity*` on the heap, allowing dangling pointer mistakes after deleting parent nodes. OgreWM scene objects use 64-bit generational handles (`index` and `generation`); stale handle operations produce errors rather than relying on raw pointers.

### Asynchronous Web initialization and main-thread offload

- WebGPU/WebGL 2 device discovery is asynchronous; initialize using `await OgreRoot.create({ canvas })`.
- For high main-thread UI load, use `OgreOffscreenWorkerClient` with `attachOgreWorkerHost` to transfer an `OffscreenCanvas` to a dedicated render worker.

### Native surface lifecycle

- iOS must not submit Metal command buffers while in the background. `OgreMetalView` observes `willResignActive` and `didBecomeActive`; `SurfaceLifecycleState` blocks background submission.
- Android must not simultaneously own a native window through Vulkan and GLES (otherwise `VK_ERROR_NATIVE_WINDOW_IN_USE_KHR`). When `surfaceDestroyed` fires, detach the surface and release `ANativeWindow*`. The SDK's `OgreSurfaceView` follows this contract.

### Fixed-function and shader migration

1. OgreWM uses one WGSL source translated by `wgpu`/`naga` to native shader languages instead of fixed-function rendering.
2. Existing Blinn-Phong `.material` files can be translated into approximate metallic-roughness PBR with `loadOgreMaterialScript`, avoiding manual rewrites of every material.
3. Check the current [API compatibility and budgets](API.md) before importing third-party glTF 2.0: triangle topology only (including strip/fan expansion), at most 64 joints per skeleton with weighted-index validation, and skeleton `LINEAR`/`STEP` animation. Split large skeletons offline or bake `CUBICSPLINE`, non-joint animation and line topology into supported skeleton keyframes and triangle meshes as appropriate.
