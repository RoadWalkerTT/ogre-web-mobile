# OgreWM architecture (v1.3.0)

**English** · [繁體中文](ARCHITECTURE.md) · [简体中文](ARCHITECTURE.zh-Hans.md)　|　[Documentation](README.en.md)

## 1. Goals and scope

### Design goals
1. **One core for web and mobile.** Rust and `wgpu` implement scene management and rendering across WebGPU, WebGL 2, Metal on iOS and Vulkan or GLES 3.0 on Android.
2. **Familiar APIs.** The TypeScript, Swift and Kotlin layers preserve OGRE concepts such as `OgreRoot`, `SceneManager`, `SceneNode`, `Entity`, `Camera` and `Light`.
3. **Data-oriented rendering.** Following Ogre-Next, the engine uses contiguous arrays for transforms, culling, distance-based LOD, instancing and particle simulation. This reduces calls across runtime boundaries and avoids garbage collection in the core.
4. **Asset migration.** The engine supports glTF 2.0, KTX2 and legacy OGRE `.material`, `.mesh`, `.scene`, `.skeleton`, `.particle` and `.compositor` formats. The script parsers share a brace-aware lexer.

### Out of scope
1. Fixed-function rendering, Direct3D 9 and OpenGL ES 2.0.
2. A full UI framework or mandatory heavy physics engine in core. The core provides the `PhysicsWorld` trait and a built-in `SimplePhysicsWorld` implementation with no external dependencies, while `crates/ogre-physics-rapier` offers an optional standalone pure-Rust Rapier 3D plugin.
3. Binary compatibility with the `OGRECave/ogre` C++ ABI.

---

## 2. Layers

```text
+-------------------------------------------------------------------------+
|                      Applications and developer APIs                    |
|  Web: @ogre-wm/sdk (TS OOP / React & Vue / Worker Client+Host / WebXR)  |
|  iOS: Swift OgreMetalView (SPM)  |  Android: Kotlin OgreSurfaceView AAR |
+----------------------------------+--------------------------------------+
                                   |
        wasm-bindgen (Canvas /     |  C-ABI (iOS) / JNI ANativeWindow
        OffscreenCanvas Worker)    |  (Android arm64-v8a 16KB + armeabi-v7a)
                                   v
+-------------------------------------------------------------------------+
|                            Platform bridges                             |
|            crates/ogre-wasm       |       crates/ogre-mobile            |
+-----------------------------------+-------------------------------------+
                                    |
                                    v
+-------------------------------------------------------------------------+
|                             Rust engine core                            |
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
|                        Graphics APIs via wgpu                           |
|  WebGPU (Web) | WebGL 2 (fallback) | Metal (iOS) | Vulkan/GLES (Android)|
+-------------------------------------------------------------------------+
```

---

## 3. Modules and rendering passes

### `ogre-core` · Handles, scene data, LOD and picking
1. **Generational handles.** Each `SceneNode`, `Entity`, `Camera` and `Light` uses a 64-bit handle with a 32-bit `index` and a 32-bit `generation`. The core can reject stale references across language boundaries.
2. **Transform updates and culling.** Each frame the engine updates dirty world matrices in topological order. It tests six frustum planes using the Gribb–Hartmann method and selects LOD by camera distance (`LodLevel`).
3. **Picking and physics.** `Camera::screen_point_to_ray` uses slab tests for ray intersections with bounding boxes. External physics engines can implement `PhysicsWorld` and update node transforms via `sync_to_scene`.

### `ogre-assets` · Shared asset representation and OGRE lexer
1. **Native image decoding.** `gltf_loader.rs` extracts `KHR_materials_clearcoat`, `KHR_materials_unlit`, per-slot `KHR_texture_transform` (effective `TEXCOORD_0` only; nonzero UV selections are rejected), explicit vertex `TANGENT`, morph targets, multiple skeletons and embedded image bytes. Native decoders handle PNG, JPEG and WebP through `createImageBitmap` on the web, `UIImage` on iOS and `BitmapFactory` on Android, keeping decoder code out of WASM. Optional feature `ktx2-transcode` (off by default) adds pure-Rust `ruzstd` streaming decompression for KTX2.
2. **Shared lexer.** `ogre_lexer.rs` recognizes braces and feeds the `.material`, `.particle` and `.compositor` parsers. It handles both multiline and single-line `{ ... }` syntax.

### `ogre-render` · PBR and postprocessing
1. **Shadow atlas (`2048 x 512` `Depth32Float`).** A single `RenderPass` draws three directional cascades (tiles 0..2) plus the primary spot-light perspective shadow map (tile 3) using dynamic `ShadowCascadeUniform` offsets and `set_viewport`. It skips `cast_shadows == false` batches. The fragment shader applies 3×3 PCF and blends over 15% of each cascade boundary.
2. **Cook–Torrance GGX lighting, skybox, optional 4× MSAA and debug overlays**
   * `u_skin` uses a palette buffer with dynamic offsets. Slot `0` holds the identity transform. Slots `1..N` hold individual skeletons. Capacity doubles as needed. Batching by `(material_id, mesh_id, skin_index, cast_shadows)` reduces state changes.
   * The pipeline supports inverse-transpose normal matrices for nonuniform scaling (`cofactor_mat3`), 13-bit octahedral packed explicit vertex `TANGENT` inside `@location(9) color_tangent: vec4<f32>` (preserving WebGL 2's 16-attribute limit), `KHR_materials_unlit`, per-slot `KHR_texture_transform` (effective `TEXCOORD_0` only; nonzero UV selections are rejected), clearcoat, dedicated double-sided pipelines, split-sum HDR image-based lighting with an optional skybox pass (`skybox.wgsl`), runtime-toggleable 4× MSAA (falling back to 1× on WebGL 2), back-to-front transparent draws and world-space `LineList` debug overlays.
3. **Postprocessing and GPU timing.** The compositor runs multi-stage Dual Kawase bloom (`bloom.wgsl`), FXAA and ACES filmic tone mapping on the offscreen texture (`Rgba16Float` or `Rgba8Unorm` on WebGL 2) and writes to the output surface. On backends supporting `TIMESTAMP_QUERY` (WebGPU, Metal and Vulkan), `GpuTimer` records per-pass timings.
4. **GPU memory.** `unload_mesh`, `unload_texture` and `gc_unused_resources` reclaim unused resources.

---

## 4. Performance and stability

1. **Separate WASM packages.** The WebGPU build (`wasm-webgpu`) has a 400 KiB gzip limit. Browsers load `wasm-webgl` on demand for fallback.
2. **Workers.** `PbrRenderer::from_offscreen_canvas` and `attachOgreWorkerHost` move scene updates and GPU command encoding off the UI thread.
3. **Mobile lifecycle**
   * On iOS, `SurfaceLifecycleState` stops Metal submissions on `willResignActive` to prevent background crashes.
   * Android probes one backend at a time (`VulkanOnly -> WebGl2Fallback`). This prevents Vulkan and EGL from connecting to the same `ANativeWindow` and causing `VK_ERROR_NATIVE_WINDOW_IN_USE_KHR`. The linker uses `16 KB` page alignment for `arm64-v8a` on Android 15 and later.
