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
   * Both WASM builds create WebGPU fragment variants on demand for exactly three directional lights. The renderer groups regular surfaces into opaque, double-sided and transparent lists. A list may skip the second reflection lobe only when all its materials have zero clearcoat. Light count, type and opaque coating changes invalidate incompatible bundles. Animated instances specialize the texture branches only for an exact material mask of 72. Lighting, textures, tints, markings and shadows stay live. Run `node scripts/verify-packed-web.mjs --lighting archive.tgz` to check transitions in direct draws, retained frames and recorded bundles.
   * Enable the optional Cargo feature `ogre-render/android-specialized-lights` for Android Vulkan. The renderer lazily builds shaders with ordinary constants for regular surfaces and animated instances with mask 72 under three directional lights. Other light setups and animated masks use the general pipeline. WebGL 2, Metal and default Vulkan builds use the general pipeline.
   * For an unskinned scene without morphs, WebGL 2 uses smaller vertex layouts when all mesh streams qualify. The optional Cargo feature `ogre-render/native-rigid` enables this at one sample per pixel on Metal and Vulkan and includes `native-paint`. MSAA keeps the original pipelines. A separate opaque shader is cached when every material uses just a normal map (mask 13), opaque clearcoat is zero and the active lights are a directional light and a point light. The check runs even if no material bytes changed. Camera, normal map, tint, lights and shadows remain live.
   * WebGL 2 expands the direct lighting loop for that directional and point light pair and for three directional lights. Only the array indices are fixed. Positions, colours, intensities, attenuation, shadow filtering and the order of accumulation are unchanged. Other configurations keep the dynamic loop. The packed lighting test also checks the generated GLSL indices.
   * On the iOS Metal simulator only, the first frame with grouped animated meshes runs the animated pass once on discarded attachments before the visible scene. A wait for that submission stabilizes the first frame's texture gradients. Include this one-time cost in startup measurements. Physical devices never request this wait.
   * WASM compares all 112 bytes of each instance as 14 unaligned 64-bit words, starting with translation. Retained scenes and incremental uploads share the previous instance stream. Buffer replacement clears this copy. Reuse still checks draw order, materials, camera, lighting and successful submission separately.
   * `u_skin` uses a palette buffer with dynamic offsets. Slot `0` holds the identity transform. Slots `1..N` hold individual skeletons. Capacity doubles as needed. Batching by `(material_id, mesh_id, skin_index, cast_shadows)` reduces state changes.
   * WebGPU uses 64 lanes per workgroup when 2–32 actors share a vertex buffer and vertex count. Each lane reads one source vertex once and applies every active actor’s own joint palette, morph weights and model transform. The first job records the active count at byte 132 of its 256-byte row. Shrinking the list leaves stale rows inactive. Mixed sources and shadow-only jobs use the existing per-pose path.
   * For eligible single-sample rigid geometry, the renderer checks all receiver bounds against the first cascade split, including objects that do not cast shadows. It can omit the nearest tile only if the entire scene is beyond the split with a numerical safety margin. Fading between cascades finishes at the split and the comparison taps stay inside their own tile. Unknown bounds, deformation, a spotlight shadow or a receiver near the split keep the full atlas. Disable this check with `set_shadow_receiver_culling(false)` to capture all tiles.
   * The pipeline supports inverse-transpose normal matrices for nonuniform scaling (`cofactor_mat3`), 13-bit octahedral packed explicit vertex `TANGENT` inside `@location(9) color_tangent: vec4<f32>` (preserving WebGL 2's 16-attribute limit), `KHR_materials_unlit`, per-slot `KHR_texture_transform` (effective `TEXCOORD_0` only; nonzero UV selections are rejected), clearcoat, dedicated double-sided pipelines, split-sum HDR image-based lighting with an optional skybox pass (`skybox.wgsl`), runtime-toggleable 4× MSAA (falling back to 1× on WebGL 2), back-to-front transparent draws and world-space `LineList` debug overlays.
3. **Postprocessing and GPU timing.** The compositor runs multi-stage Dual Kawase bloom (`bloom.wgsl`), FXAA and ACES filmic tone mapping on the offscreen texture (`Rgba16Float` or `Rgba8Unorm` on WebGL 2) and writes to the output surface. On backends supporting `TIMESTAMP_QUERY` (WebGPU, Metal and Vulkan), `GpuTimer` records per-pass timings.
4. **GPU memory.** `unload_mesh`, `unload_texture` and `gc_unused_resources` reclaim unused resources.
5. **Android Vulkan frame submission.** `PbrRenderer` groups changed joint palettes, instance transforms and shadow parameters in a reusable staging buffer. The default build submits shadows, scene and bloom before acquiring the display image and submitting the compositor. One timeout retries image acquisition without submitting the scene twice. Lost or outdated surfaces are reconfigured and return a zero-draw frame. WebGPU, WebGL 2, Metal and Android GLES keep a single submission. Shared pose computation requires compatible compute and storage limits. Other devices retain vertex skinning.

   The shadow pass binds the shared position buffer once per run of prepared casters. The base vertex selects the actor, and the pass reuses the index binding for shared geometry. Compute shaders read pairs of 32-bit words from the original 120-byte vertex record. All morph, UV, weight and color values keep their original precision.

   For Android builds, set `OGRE_ANDROID_VULKAN_QUEUE=1` when running `bash scripts/build-android.sh` to try the optional queue changes. The build needs Python 3.11.4 or later with `tomllib` and the tar data filter, `patch`, and the locked Cargo archives in the local cache. [The staging helper](../scripts/android-vulkan/stage.py) checks the SDK and consumer locks, then patches private copies of wgpu-core 24.0.5 and wgpu-hal 24.0.4. Ordinary Cargo builds use the upstream dependencies. Revalidate the patches before updating either dependency.

   The optional path encodes shadows, scene and bloom before acquiring a display image. It appends the compositor to the same command buffer and submits once. If acquisition fails, the renderer still submits the pending uploads and offscreen commands once, keeping the GPU and CPU copies consistent. The queue samples its completion fence just before submission, while holding the fence lock. Cleanup can only retire work the driver has already confirmed. A failed query falls back to the normal post-submit poll. Explicit waits still use a live fence. Each timeline semaphore caches its highest observed value, so the swapchain waits only if completion of the previous use is uncertain. A timeout prevents early semaphore reuse.

   Set `OGRE_ANDROID_VULKAN_QUEUE=overlap` to submit the scene before waiting for a display image. This mode uses the same timeline checks and defers at most one cleanup poll, only for the labeled offscreen scene. The compositor performs the poll, or the renderer polls explicitly if image acquisition fails. Both submissions keep their fences and resource tracking.

   `OGRE_ANDROID_VULKAN_QUEUE=adaptive` selects the queue path at runtime. By default, display frames use the two submissions described above. With `PbrRenderer::set_offscreen_capture(true)`, one submission includes the scene, compositor and full-size texture copy. This path skips swapchain acquisition and presentation. The renderer reuses the render target, texture view and snapshot until resize or capture ends. `captured_frame()` exposes the latest snapshot in the surface format after rendering. Copy it before the next frame to keep it. Setting capture to `false` resumes normal display. The methods are Android-only and capture requires Vulkan.

   Set `OGRE_ANDROID_VULKAN_COVERAGE=1` independently to filter triangles in the color pass for opaque animated instances. The compute shader uses the viewport and the device’s subpixel precision, capped at eight bits. It expands the triangle by one grid step plus 0.0075 pixels for projection error. The `portable` setting uses a four-bit grid. The filter preserves index order and the full shadow mesh. It requires standard sample locations, a single sample, even dimensions up to 2048 pixels per side, shared indices for up to 32 instances, support for compute, indirect drawing and full 32-bit draw indices, and sufficient buffer capacity. Other draws use ordinary instancing. `PbrRenderer::coverage_stats()` waits for the GPU and returns input triangles, submitted triangles and scratch bytes. Use it only after a diagnostic run. [ADR 0003](adr/0003-animated-instances.en.md)

   The build option `OGRE_ANDROID_VULKAN_COVERAGE=fused` projects each triangle during classification and resets its actor’s counter during the prefix scan. It uses three dispatches instead of four and avoids storing temporary screen coordinates. A shared vertex can be projected several times. Compare both modes on the target device. The `1` and `portable` settings retain cached projection. Sample locations, clipping rules, margins and stable output ordering are unchanged.

   To build for Android Vulkan with a single submission, coverage filtering, asynchronous image acquisition and batched animation, run the following command. These options leave WebGPU, WebGL 2 and Metal unchanged.

   ```bash
   OGRE_ANDROID_VULKAN_QUEUE=1 OGRE_ANDROID_VULKAN_COVERAGE=1 \
   OGRE_ANDROID_VULKAN_PACING=1 OGRE_ANDROID_VULKAN_ANIMATION=1 \
   bash scripts/build-android.sh
   ```

   With `OGRE_ANDROID_VULKAN_PACING=1`, a worker requests the current frame’s swapchain image during command recording in single-submit mode. Only one request can be pending. The renderer waits for the result before compositing and falls back to synchronous acquisition if the worker cannot start. Calling `set_offscreen_capture(true)` bypasses the swapchain. Read the snapshot through `captured_frame()` after rendering and before the next frame overwrites it.

   With `OGRE_ANDROID_VULKAN_ANIMATION=1`, one 2D GPU dispatch computes 2 to 32 compatible poses sharing a vertex buffer and vertex count. Each instance keeps its own joint matrices, morph weights and model transform. Incompatible data or device limits trigger per-pose processing. The coverage filter generates indirect draw commands for each material during the prefix scan.

   The render graph works backwards from the display or snapshot to select passes and reuses the last matching plan. The scene pass preserves resolved color and marks temporary depth and multisample attachments with `StoreOp::Discard`.

   On Android, HDR bloom uses separate views of two mip levels of one RGBA16Float texture where both levels fit. The prefilter and downsample clear their targets. The upsample loads the half-resolution result for additive blending. The three filter settings share one aligned uniform buffer.

   **Automatic Vulkan scheduling.** Build with both `adaptive` and `auto` to compare split submissions with a single submission that requests the image early.

   ```bash
   OGRE_ANDROID_VULKAN_QUEUE=adaptive OGRE_ANDROID_VULKAN_PACING=auto \
   OGRE_ANDROID_VULKAN_ANIMATION=1 OGRE_ANDROID_VULKAN_COVERAGE=1 \
   bash scripts/build-android.sh
   ```

   With the above build options, `PbrRenderer::set_android_submission("auto")` selects automatic display scheduling (the default). Use `"single"` for one submission with concurrent acquisition or `"split"` to submit the scene before acquiring the display image. An unsupported build, backend or name returns `false` without changing the policy. Capture always submits once.

   Automatic mode starts with one submission and skips the first eight intervals after a reset. It trials split submission when at least 10 of 20 frames wait 2.5 ms or longer on acquisition after recording and fewer than five frames show delayed completion. It registers at most one outstanding completion callback per sampling period, at least four display frames apart. A callback still missing after two subsequent frames counts as delayed until delivered. Delivery depends on wgpu maintenance, so this signal indicates possible backlog and does not measure GPU execution time. Sampling adds no extra GPU wait or poll.

   After allowing two intervals for the transition, the scheduler scores 20 intervals by twice their median plus their 90th percentile. The trial must reduce this score by more than 8%. It also rejects a split trial with five or more delayed observations. The winner holds for 120 intervals before measurement resumes. A winning split policy always rechecks single submission after the next measurement window. A failed acquisition, a gap of at least 500 ms, a resize, a policy change or toggling capture resets the measurement and preserves any fixed selection.

   `PbrRenderer::android_scheduler_pressure()` returns cumulative counts of exposed acquisition waits of at least 2.5 ms, frames with delayed completion and trials started. Only automatic mode samples completions and runs trials.

   `PbrRenderer::android_schedule_stats()` returns `([combined, split, switches], driver_us)`. The counters survive resets, count successful display acquisitions and include trial switches. The latest driver time includes retries and can overlap command recording. It differs from the render thread’s remaining wait.

   The coverage filter tests a lone candidate pixel center once and alternates two rows during the prefix scan, using one barrier per step. Where vertex storage is available, compatible prepared casters sharing an index buffer and count use instanced depth draws with individual world-position offsets. Other casters retain the existing shadow path.

   If `profile(true)` succeeds, poll `gpu_profile()` without waiting. Count each `times.frame` once. `times.scene_ms` includes `visibility_ms` and `main_ms`. `bloom_ms` spans all three bloom passes and `times.post_ms` measures compositing alone. Optional passes can be absent. Check `pre_skin_recorded` before interpreting a zero, since timestamps can coincide. `skipped_frames` counts busy slots, failed maps and invalid samples. Polling only the latest result can miss additional frames.

---

## 4. Performance and stability

1. **Separate WASM packages.** The WebGPU build (`wasm-webgpu`) has a 400 KiB gzip limit. Browsers load `wasm-webgl` on demand for fallback.
2. **Workers.** `PbrRenderer::from_offscreen_canvas` and `attachOgreWorkerHost` move scene updates and GPU command encoding off the UI thread.
3. **Mobile lifecycle**
   * On iOS, `SurfaceLifecycleState` stops Metal submissions on `willResignActive` to prevent background crashes.
   * Android probes one backend at a time (`VulkanOnly -> WebGl2Fallback`). This prevents Vulkan and EGL from connecting to the same `ANativeWindow` and causing `VK_ERROR_NATIVE_WINDOW_IN_USE_KHR`. The linker uses `16 KB` page alignment for `arm64-v8a` on Android 15 and later.
