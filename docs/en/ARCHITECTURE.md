# OgreWM architecture (v1.0.x)

[繁體中文](../ARCHITECTURE.md) · **English** · [Documentation](README.md)

## 1. Design goals and boundaries

### Goals

1. **One core for web and mobile.** Rust + `wgpu` provide one rendering and scene engine for WebGPU, WebGL 2, iOS Metal and Android Vulkan/GLES 3.0.
2. **A familiar, accessible OGRE developer model.** Maintain classic OGRE names (`OgreRoot`, `SceneManager`, `SceneNode`, `Entity`, `Camera`, `Light`) in TypeScript, Swift and Kotlin.
3. **Modern DOD and PBR internals.** Ogre-Next-inspired SoA storage for transforms, frustum culling, distance LOD, GPU instancing and particle simulation reduces garbage-collection pauses and repeated boundary crossings.
4. **Smooth asset migration.** glTF 2.0 and KTX2 are first-class formats; a unified brace-aware lexer supports classic OGRE `.material`, `.mesh`, `.scene`, `.skeleton`, `.particle` and `.compositor`.

### Non-goals

- Fixed-function pipelines, Direct3D 9 and OpenGL ES 2.0 are unsupported.
- Keep dependencies slim: no heavyweight physics engine or UI framework is built in. The core provides a decoupled `PhysicsWorld` trait and dependency-free `SimplePhysicsWorld` implementation.
- No binary C++ ABI compatibility with `OGRECave/ogre`.

## 2. Layered architecture

```text
+-------------------------------------------------------------------------+
|                        Application and developer APIs                    |
|  Web: @ogre-wm/sdk (TS OOP / React & Vue / Worker Client+Host / WebXR)   |
|  iOS: Swift OgreMetalView (SPM)  |  Android: Kotlin OgreSurfaceView AAR  |
+----------------------------------+--------------------------------------+
                                   |
        wasm-bindgen (Canvas /     |  C-ABI (iOS) / JNI ANativeWindow
        OffscreenCanvas Worker)    |  (Android arm64-v8a 16KB + armeabi-v7a)
                                   v
+-------------------------------------------------------------------------+
|                            Platform bridges                              |
|            crates/ogre-wasm       |       crates/ogre-mobile             |
+-----------------------------------+-------------------------------------+
                                    |
                                    v
+-------------------------------------------------------------------------+
|                           Rust engine core                               |
|  +--------------------+  +--------------------+  +-------------------+  |
|  | crates/ogre-core   |  | crates/ogre-assets |  | crates/ogre-render|  |
|  | - 64-bit Handle    |  | - glTF 2.0 + Clear |  | - 3-Cascade CSM   |  |
|  | - Transform SoA    |  | - KTX2 Level-Index |  | - Multi-Skin Pool |  |
|  | - Frustum + LOD    |  | - Unified Lexer    |  | - Split-Sum IBL   |  |
|  | - 3D Raycast Pick  |  | - OGRE .material/  |  | - Clearcoat/Morph |  |
|  | - PhysicsWorld     |  |   .mesh/.skeleton/ |  | - Debug LineList  |  |
|  |   Trait & Solver   |  |   .particle/.comp  |  | - ACES/Bloom/FXAA |  |
|  +--------------------+  +--------------------+  +-------------------+  |
+-------------------------------------------------------------------------+
                                    |
                                    v
+-------------------------------------------------------------------------+
|                        Graphics APIs through wgpu                        |
|  WebGPU (Web) | WebGL 2 (Web fallback) | Metal (iOS) | Vulkan/GLES (Android)|
+-------------------------------------------------------------------------+
```

## 3. Core crates and rendering pipeline

### `ogre-core`: generational indices, SoA scene graph, LOD and picking

1. `SceneNode`, `Entity`, `Camera` and `Light` use 64-bit generational handles (32-bit index plus 32-bit generation) rather than passing raw pointers across language boundaries; generations invalidate stale handles.
2. Dirty world matrices are batch-updated in topological order. Gribb-Hartmann six-plane frustum culling and camera-distance `LodLevel` select visible instances.
3. `Camera::screen_point_to_ray` and AABB slab intersection provide ray picking. The `PhysicsWorld` trait accepts alternate physics engines, and `sync_to_scene` writes back node transforms.

### `ogre-assets`: unified asset representation and OGRE lexer

1. `gltf_loader.rs` extracts `KHR_materials_clearcoat`, morph targets, multiple skeletons and raw embedded image bytes. Software PNG/JPEG/WebP decoders are not bundled in WASM; image decoding is delegated to native platform APIs (web `createImageBitmap`, iOS CoreGraphics, Android `BitmapFactory`).
2. [`ogre_lexer.rs`](../../crates/ogre-assets/src/ogre_lexer.rs) provides one streaming lexer for `.material`, `.particle`, and `.compositor`, supporting both multiline and inline `{ ... }` syntax.

### `ogre-render`: multi-pass PBR and post-processing

1. **Pass 1: Three-cascade CSM shadow atlas** (`1536 x 512`, `Depth32Float`). In one `RenderPass`, dynamic `ShadowCascadeUniform` offsets and `set_viewport` render all three cascades; batches with `cast_shadows == false` are skipped. Fragment shading applies 3x3 PCF plus 15% transition blending between cascades.
2. **Pass 2: Cook-Torrance GGX PBR, multi-skeleton skinning and debug overlays.**
   - `u_skin` is a growable, dynamic-offset palette buffer: slot `0` is identity, slots `1..N` independent skeletons. Batches are grouped by `(material_id, mesh_id, skin_index, cast_shadows)`.
   - Uneven scale uses the `cofactor_mat3` inverse-transpose normal transform. Clearcoat, a double-sided material pipeline, split-sum HDRI IBL (five prefiltered levels and 64x64 GGX BRDF LUT), back-to-front transparency and world-space `LineList` debug overlays are supported.
3. **Pass 3: Compositor.** The offscreen HDR texture (`Rgba16Float`, automatically downgraded to `Rgba8Unorm` on WebGL 2) passes through bloom, FXAA and ACES filmic tone mapping to the target surface.
4. **VRAM lifecycle.** `unload_mesh`, `unload_texture` and `gc_unused_resources` reclaim unreferenced GPU memory.

## 4. Cross-platform performance and stability

- Dual WASM bundles: the WebGPU-only `wasm-webgpu` bundle must remain below 400 KB gzip; `wasm-webgl` is loaded only as needed for fallback.
- Worker isolation: `PbrRenderer::from_offscreen_canvas` and `attachOgreWorkerHost` move scene updates and GPU command encoding off the UI thread.
- Mobile lifecycle:
  - iOS `SurfaceLifecycleState` blocks Metal submissions when `willResignActive` fires, preventing background rendering crashes.
  - Android probes backends sequentially (`VulkanOnly -> WebGl2Fallback`) to avoid multiple Vulkan/EGL owners of `ANativeWindow` and `VK_ERROR_NATIVE_WINDOW_IN_USE_KHR`. `arm64-v8a` is linked with 16 KB page alignment for Android 15+.

See [asset budgets and API contracts](API.md) for supported inputs, resource ownership, and fallback behavior. See [benchmarks](BENCHMARKS.md) for historical measurements rather than performance guarantees on every device.
