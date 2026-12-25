# Migrate from OGRE 1.x or Ogre-Next to OgreWM

**English** · [繁體中文](MIGRATION_FROM_OGRE.md) · [简体中文](MIGRATION_FROM_OGRE.zh-Hans.md)　|　[Documentation](README.en.md)

Use this guide to map C++ `OGRECave/ogre` or `Ogre-Next` scenes to OgreWM’s Rust `wgpu` core and TypeScript, Swift and Kotlin interfaces. Check the supported asset formats and the lifecycle rules for each platform before porting.

---

## 1. Class and API mapping

| Classic OGRE or Ogre-Next (C++) | Rust (`ogre-core` and `ogre-render`) | Web SDK (`@ogre-wm/sdk`) | Notes |
| :--- | :--- | :--- | :--- |
| `Ogre::Root` | `PbrRenderer` + `SceneManager` | `OgreRoot.create(options)` | Prefers the small WebGPU package and falls back to WebGL 2 |
| `Ogre::SceneManager` | `ogre_core::SceneManager` | `root.getSceneManager()` | Object-oriented API over contiguous arrays |
| `Ogre::SceneNode` | `NodeHandle` (64-bit generational index) | `SceneNode` (wraps a `bigint` handle) | Stale handles are rejected |
| `Ogre::Entity` | `EntityHandle` + `Entity` | `Entity` / `node.attachNewEntity(...)` | Independent `skin_index`, `cast_shadows` and distance-based LOD |
| `Ogre::Camera` | `ogre_core::Camera` | `root.setCameraPosition/Target` | `screen_point_to_ray` and 3D ray picking |
| `Ogre::Light` | `ogre_core::Light` | Directional, point and spot light array | Three directional shadow cascades with a 15% blend region |
| `Ogre::HlmsPbsDatablock` | `ogre_assets::PbrMaterial` | `loadOgreMaterialScript` / `loadGltfWithTextures` | Metallic-roughness, clearcoat, double-sided materials and normal maps |
| `Ogre::SkeletonInstance` | `Skeleton` + `AnimationPlayer` | `spawnSkinnedBeam` / `playAnimation` | GPU palettes with dynamic offsets (slots `1..N`, up to 64 joints per skeleton) |
| `Ogre::ParticleSystem` | `ogre_assets::ParticleSystem` | `sm.loadOgreParticleScript(...)` | Array-based simulation with one instanced GPU draw |
| `Ogre::CompositorWorkspace` | `ogre_render::CompositorConfig` | `root.setCompositor(...)` / `loadOgreCompositorScript` | Offscreen HDR, bloom, FXAA, ACES and split-sum image-based lighting |

---

## 2. Asset compatibility (v0.8.0)

| Format | Parser | Supported features |
| :--- | :--- | :--- |
| **glTF 2.0 (`.glb` or embedded `.gltf`)** | [gltf_loader.rs](../crates/ogre-assets/src/gltf_loader.rs) | Node hierarchies, PBR, `KHR_materials_clearcoat`, morph targets, multi-skeleton skinning and native decoding of embedded textures (`loadGltfWithTextures`) |
| **OGRE `.material`** | [ogre_material_parser.rs](../crates/ogre-assets/src/ogre_material_parser.rs) | [ogre_lexer.rs](../crates/ogre-assets/src/ogre_lexer.rs) handles single-line and multiline `{ ... }` syntax. It maps `diffuse`, `specular`, `emissive`, `clearcoat`, `cull_hardware none`, `scene_blend`, `alpha_rejection`, `depth_write` and `texture_unit`. |
| **OGRE `.mesh.xml` and binary `.mesh`** | [ogre_xml_parser.rs](../crates/ogre-assets/src/ogre_xml_parser.rs) / [ogre_binary_mesh.rs](../crates/ogre-assets/src/ogre_binary_mesh.rs) | Classic `MeshSerializer_v1.100` chunks, XML submesh geometry, normals and UVs |
| **OGRE DotScene (`.scene`)** | [ogre_xml_parser.rs](../crates/ogre-assets/src/ogre_xml_parser.rs) | Nested `<node>` positions, rotations and scales, plus `<entity>` material mapping |
| **OGRE `.skeleton.xml` and binary `.skeleton`** | [ogre_skeleton.rs](../crates/ogre-assets/src/ogre_skeleton.rs) | Bone hierarchy reconstruction, inverse bind matrices and keyframes |
| **OGRE `.particle`** | [ogre_particle.rs](../crates/ogre-assets/src/ogre_particle.rs) | Single-line and multiline `particle_system`, `quota`, `emitter` and `affector` (`LinearForce`) scripts |
| **OGRE `.compositor`** | [ogre_compositor.rs](../crates/ogre-assets/src/ogre_compositor.rs) | `shadows`, `tone_mapping`, `fxaa`, `exposure`, `bloom_intensity`, `ibl_intensity` and `environment` declarations |
| **KTX2 (`.ktx2`) and Radiance HDR (`.hdr`)** | [texture.rs](../crates/ogre-assets/src/texture.rs) / [ibl.rs](../crates/ogre-render/src/ibl.rs) | KTX2 level indices and direct BC7, ETC2 and ASTC uploads. Uncompressed and RLE Radiance `.hdr` maps support dynamic prefiltering. |

---

## 3. Migration notes

### 1. Ownership and handles
1. Classic OGRE allocates `SceneNode*` and `Entity*` on the heap. Deleting a parent can leave dangling pointers.
2. OgreWM returns a 64-bit generational handle (`index` and `generation`) for each object. Using a stale handle after deletion returns an error.

### 2. Asynchronous startup and web workers
1. Device requests are asynchronous. Initialize WebGPU or WebGL 2 with `await OgreRoot.create({ canvas })`.
2. For a busy UI thread, use `OgreOffscreenWorkerClient` and `attachOgreWorkerHost` to transfer `OffscreenCanvas` to a dedicated rendering worker.

### 3. Mobile surface lifecycle
1. Stop Metal command buffer submission while an iOS app is in the background. `OgreMetalView` listens for `willResignActive` and `didBecomeActive` and uses `SurfaceLifecycleState` to block background submissions.
2. Vulkan and GLES cannot use one `wgpu::Instance` concurrently because this causes `VK_ERROR_NATIVE_WINDOW_IN_USE_KHR`. Detach the surface at `surfaceDestroyed` and release `ANativeWindow*`. The `OgreSurfaceView` component in `:ogre-sdk` handles this for you.

### 4. Shaders and materials
1. Replace fixed-function rendering with WGSL. `wgpu` and `naga` translate the shared shader source for each backend.
2. Convert Blinn–Phong `.material` scripts with `loadOgreMaterialScript` to obtain metallic-roughness PBR parameters.
3. Check the import rules in section 4 of [API.md](API.en.md). The importer accepts triangles including expanded strips and fans, up to 64 joints per skeleton, valid indices for weighted joints, and `LINEAR` or `STEP` skeletal animation. Split larger skeletons offline. Bake `CUBICSPLINE` and animated non-joint transforms into linear bone keyframes, and convert lines to triangle meshes.
