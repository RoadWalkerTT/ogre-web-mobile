# OgreWM API reference

**English** · [繁體中文](API.md) · [简体中文](API.zh-Hans.md)　|　[Documentation](README.en.md)

This guide covers `@ogre-wm/sdk`, framework adapters, Web Workers, WebXR and native bindings for Swift and Kotlin.

---

## 1. Web TypeScript SDK (`@ogre-wm/sdk`)

### 1. `OgreRoot`
* `static async create(options: EngineOptions): Promise<OgreRoot>` prefers WebGPU and the small `wasm-webgpu` package (under 400 KiB gzip). Automatic selection loads `wasm-webgl` if necessary.
* `getSceneManager(): SceneManager` returns the main scene manager.
* `setCameraPosition(x, y, z)` and `setCameraTarget(x, y, z)` set the camera position and target.
* `setClearColor(r, g, b, a)` sets the background clear color.
* `setCompositor(options: CompositorOptions)` controls three directional shadow cascades plus spot-light perspective shadows, ACES tone mapping, exposure, multi-stage Dual Kawase bloom, FXAA, IBL intensity, HDRI skybox (`skyboxEnabled` / `skyboxRoughness`), optional 4× MSAA (`msaaSamples: 1 | 4`, falling back to 1× on WebGL 2) and HDR environment presets (`"studio" | "sunset" | "night"`).
* `setShadowReceiverCulling(enabled: boolean): boolean` skips the nearest directional shadow draw pass when every rigid opaque receiver is beyond its last sample. Enabled by default. Pass false to capture all three cascades. Returns false when the renderer is unavailable or unsupported.
* `setGpuProfilingEnabled(enabled: boolean): boolean`, `getGpuTimings(): GpuPassTimings | null` and `getResourceStats(): EngineResourceStats` toggle WebGPU `TIMESTAMP_QUERY` pass timing (pre-skinning, shadow, scene and postprocessing) and report resident asset counts, bytes and active MSAA sample count.
* `getGpuProfile(): GpuProfile | null` returns one asynchronous sample with the existing four timers plus `mainMs`, `visibilityMs`, `bloomMs`, `preSkinRecorded` and cumulative `skippedFrames`. It returns `null` on older bridges or before a sample arrives. The procedural renderer also reports these extra fields in `profiler.latest?.gpu` when available. The scene span includes visibility. Bloom spans the prefilter through the additive upsample. The final composite has its own `postMs`. Skipped visibility and bloom passes are `null`, while a recorded span can measure zero. Timings may overlap and their sum cannot predict FPS.
* `loadHdrEnvironment(bytes: Uint8Array)` uploads a Radiance `.hdr` map and rebuilds five prefiltered mip levels on the GPU.
* `setDebugDraw({ wireframeAabb, lightGizmos })` toggles world-space bounding boxes and light direction indicators.
* `resize(width, height)` resizes the surface and updates the camera aspect ratio.
* `renderOneFrame(): FrameStats` draws a single frame. `startRenderingLoop(onFrame?)` and `stopRenderingLoop()` control the `requestAnimationFrame` loop.

### 2. `SceneManager` and `SceneNode`
* `getRootSceneNode(): SceneNode` returns the permanent root (handle `0n`).
* `node.createChildSceneNode(name)` creates a child that inherits the parent transform.
* `node.setPosition(x, y, z)`, `translate(dx, dy, dz)`, `setRotationEuler(pitch, yaw, roll)` and `setScale(sx, sy, sz)` change local transforms. The core batches updates in contiguous arrays.
* `node.attachNewEntity(name, meshId, materialId): Entity` creates a visible entity and attaches it to the node.
* `setEntityMaterial(entityHandle, materialId)` changes a material. `setEntityCastShadows(entityHandle, castShadows)` controls shadow casting.
* `loadGltf(bytes, parent?)`, `async loadGltfWithTextures(bytes, parent?, options?)` and `async loadGltfWithTexturesDetailed(bytes, parent?, options?)` import `.glb` or embedded `.gltf` scenes with PBR, clearcoat and sparse multi-skeleton animations. `loadGltfWithTextures` checks PNG, JPEG, WebP and GIF headers before decoding with `createImageBitmap` under an engine-wide budget. Other formats require `allowUnknownImageFormats: true`. With `strictTextures: true`, a texture error normally rolls back this import through `rollback_gltf_import`, including unshared resources and memory accounting. Set `rollbackOnTextureError: false` to keep partial results.
* `setResidentAssetBudgetBytes(maxBytes)` sets the shared resident asset budget (default `256 MiB`). `getResidentAssetBytes()` and `getResidentDecodedTextureBytes()` report memory use. `getActiveMeshCount()` and `getActiveTextureCount()` count live resources. `destroyNodeSubtree(nodeHandle)` iteratively removes a subtree. Once all nodes from an import are gone, the engine can reclaim its unshared assets.
* `loadOgreMaterialScript(script)` converts single-line or multiline OGRE `.material` scripts to PBR materials.
* `loadOgreMeshXml(xml)`, `loadOgreBinaryMesh(bytes)` and `loadOgreDotSceneXml(xml, parent?)` import OGRE meshes and DotScene hierarchies.
* `loadOgreSkeletonXml(xml)`, `loadOgreCompositorScript(script)` and `loadOgreParticleScript(script, x, y, z, materialId)` load skeletons, postprocessing and particle scripts.
* `spawnSkinnedBeam(x, y, z, materialId, parent?)` creates a three-joint test mesh with its own GPU skeleton slot (`1..N`).
* `playAnimation(clipIndex, blendDurationSec?)` plays or cross-fades clips. `stepAnimation(dtSec)` advances the animation and updates each GPU palette.
* `stepParticles(dtSec)` advances particles. `addPhysicsBody(node, y, halfHeight?)` and `stepPhysics(dtSec)` connect physics bodies to scene nodes and update their transforms.
* `pickEntityAtScreen(normX, normY): RayPickHit | null` casts a ray from normalized screen coordinates and returns the nearest hit and its distance.
* `uploadTextureRgba(...)`, `uploadImageBitmap(...)`, `loadTextureFromUrl(url, srgb?)` and `loadKtx2Texture(name, bytes)` load textures. `bindMaterialTextures(...)` binds them to PBR slots.
* `spawnInstancedGrid(side, spacing, materialId, parent?)` creates a cube grid for a single instanced draw.
* `gcUnusedGpuResources(): number` releases unreferenced GPU meshes and textures.

For material-only edits, pass the affected handles and material IDs to `updateInstances`. Omit unchanged transforms. The visible rows may still move after sorting. Use the following methods to measure the resulting traffic.

* `setInstanceRelocation(true)` lets WebGPU and WebGL 2 copy long shifted runs from the previous frame on the device. It preserves draw order, returns false when unsupported and defaults to off. Pass false to release the scratch buffer.
* `getInstanceUploadStats()` reports changed visible rows, bytes sent by the host and write count for the last rendered frame. The fields are `changedInstances`, `uploadedBytes` and `writes`.
* `getInstanceCopyStats()` returns `relocatedInstances`, `copiedBytes` and `copies`. The copy count and byte total include both legs of staging. Older bridges report zeros. Compare the final GPU wait as well as host traffic when enabling relocation.

The WebGL 2 renderer can use three instance attributes for affine transforms in opaque, single-sided rigid scenes with orthographic shadow cascades. A perspective spot shadow or a non-affine transform selects the full layout. Large GPU-only morph streams can share a second index buffer for depth draws on WebGPU and WebGL 2. Colour draws retain the original indices. A CPU vertex edit invalidates shared depth seams on every alias.

### 3. Cameras, framework adapters, Web Workers and WebXR
* `OrbitCameraController` supports dragging, wheel zoom and two-finger pinch gestures.
* `@ogre-wm/sdk/adapters/react` (`mountOgreForReact`) and `@ogre-wm/sdk/adapters/vue` (`mountOgreForVue` and `createOgreVueDirective`) manage the component lifecycle without extra runtime dependencies. `onCanvasReplaced`, `createFallbackCanvas` and `session.canvas` keep the active canvas in sync. By default, if both backends fail, `onCanvasReplaced` or `onReady` throws, or the app calls `dispose()`, the adapter restores the original `<canvas>` and notifies the ref owner. Supplying `createFallbackCanvas` makes the caller responsible for cleanup and rollback.
* `@ogre-wm/sdk/worker` (`OgreOffscreenWorkerClient` and `supportsOffscreenCanvas`) and `@ogre-wm/sdk/worker-host` (`attachOgreWorkerHost`) transfer an `OffscreenCanvas` to a dedicated worker that uses `WasmOgreEngine.create_with_offscreen_canvas`.
* `@ogre-wm/sdk/xr` (`WebXrController`) detects support for `immersive-vr` and `immersive-ar` and manages WebXR sessions.

---

## 2. Native mobile interfaces (`ogre-mobile`)

### 1. iOS (Swift and SPM `OgreMobile`)
The root [Package.swift](../Package.swift) and the C header [OgreMobile.h](../apps/mobile-shell/ios/OgreMobile.h) expose the Metal integration used by `OgreMetalView` and `OgreMobileEngine`.
* Lifecycle and viewport · `attach(view:width:height:)`, `pause()`, `resume()`, `detachSurface()` and `resize(logicalWidth:logicalHeight:dpr:)`
* Camera and interaction · `orbitCamera(deltaYaw:deltaPitch:zoomDelta:)`, `pickScreenPoint(normX:normY:)`, `onFrameStats` and `onEntityPicked`
* Assets and rendering · `loadGltf(data:)`, `pendingImageCount()`, `replaceTextureRgba(...)`, `loadOgreMaterial(script:)`, `loadOgreCompositor(script:)`, `loadOgreParticle(script:x:y:z:materialId:)`, `loadHdrEnvironment(data:)`, `loadKtx2Texture(data:)`, `setEnvironmentPreset(_:)`, `setCompositorV2(...)` (skybox, 4× MSAA and Dual Kawase bloom), `setGpuProfiling(_:)`, `gpuTimings()` (`GpuTimings`), `residentAssetBytes()`, `playAnimation(clipIndex:blendDurationSec:)`, `setDebugDraw(wireframeAabb:lightGizmos:)` and `gcGpuResources()`

### 2. Android (Kotlin, JNI and the `:ogre-sdk` multi-ABI `.aar`)
`org.ogrewm.mobile.OgreSurfaceView` ([OgreSurfaceView.kt](../apps/mobile-shell/android/ogre-sdk/src/main/java/org/ogrewm/mobile/OgreSurfaceView.kt)) binds `ANativeWindow*` through [android_jni.rs](../crates/ogre-mobile/src/android_jni.rs). Android tries Vulkan first, then OpenGL ES 3.0.
* Use `onActivityPause`, `onActivityResume` and `releaseEngine` for lifecycle events, `onEntityPicked` and `pickScreenPoint` for picking, and `setEnvironmentPreset`, `setCompositorV2`, `setGpuProfiling`, `getGpuTimings`, `getResidentAssetBytes`, `playAnimation` and `playSkeletonAnimation` for environments, compositor, profiling and animation. Import and replace assets with `loadGltf`, `loadGltfWithTextures`, `pendingImageCount`, `replaceTextureRgba`, `loadHdrEnvironment` and `loadKtx2Texture`. Load OGRE scripts with `loadOgreMaterial`, `loadOgreCompositor` and `loadOgreParticle`. Use `setDebugDraw` for debugging and `gcGpuResources` to release GPU resources.

---

## 3. Procedural rendering, Rapier physics plugin and optional KTX2 transcoding (v1.1.0 – v1.3.0)

* **Procedural rendering.** See the [TypeScript SDK guide](../packages/sdk/README.md) for `MeshRenderer`, `FramePacer`, `CharacterAppearance`, `EquipmentSlots` and `ParadeRing`.
* **Standalone physics plugin (`ogre-physics-rapier`).** [crates/ogre-physics-rapier](../crates/ogre-physics-rapier/src/lib.rs) implements `ogre_core::PhysicsWorld` on pure-Rust `rapier3d 0.36`, exposing `RapierPhysicsWorld`, `ColliderShape` (`Cuboid`, `Ball`, `CapsuleY`), `add_static_ground`, `add_shaped_body`, `raycast` and `sync_to_scene` without inflating core WASM bundles.
* **Optional KTX2 Zstd inflation (`ogre-assets` feature `ktx2-transcode`).** Enable `--features ktx2-transcode` to call `TextureData::from_ktx2_bytes_transcoded(bytes, Ktx2TranscodeTarget)` with bounded streaming Zstd decompression (`MAX_KTX2_UNCOMPRESSED_BYTES = 64 MiB`).
* **Framework starters.** See [examples/react-starter](../examples/react-starter/README.md), [examples/vue-starter](../examples/vue-starter/README.md), [examples/nextjs-starter](../examples/nextjs-starter/README.md) and Tutorial 05 ([05-v130-rendering-profiling-physics.en.md](tutorials/05-v130-rendering-profiling-physics.en.md)).

---

## 4. Asset budgets and glTF 2.0 support

1. **Resource limits checked before allocation**
   * Repeated and concurrent imports share a default `256 MiB` resident budget per WASM or mobile engine. Adjust it with `setResidentAssetBudgetBytes`. During parsing, `load_gltf_from_slice_with_budget` checks the remaining budget, including nodes, names, entities, materials, mesh metadata and embedded image headers. The engine limits live nodes to `65,536` and live skeletons to `256`.
   * Radiance `.hdr` decoding defaults to `64 MiB` (`DEFAULT_HDR_MAX_DECODED_BYTES`). Use `parse_radiance_hdr_with_budget` to set another limit. Truncated and oversized files fail before pixel allocation.
   * glTF 2.0 and `.glb` limits are `2,000,000` vertices, `6,000,000` indices, `128 MiB` decoded data, `128 MiB` encoded embedded images, `65,536` nodes, depth `16,384`, `65,536` instantiated entities, `64` morph targets per primitive, `256` skeletons and `64` joints per skeleton (GPU `MAX_SKIN_JOINTS`). Animation limits are `1,024` clips, `65,536` channels and `1,000,000` keyframes. Sparse `SkinAnimationTable` storage grows with the number of skeletons plus the number of targeted channels.
   * Binary OGRE `.mesh` files allow `256` submeshes, `2,000,000` vertices, `6,000,000` indices and `128 MiB` decoded data. Each submesh retains only the shared vertices referenced by its indices.
   * Images are limited to `4096 px` per side and `4096 x 4096` pixels each. An engine can hold `128 MiB` of decoded RGBA data. Browsers check PNG, JPEG, WebP and GIF headers and reject malformed or truncated headers before decoding. Unknown formats require `allowUnknownImageFormats: true`. Both mobile platforms reserve budget under a lock before decoding to prevent concurrent allocations exceeding the limit.
2. **Supported and rejected glTF features**
   * **Supported.** Parent-first traversal of `default_scene` or the first scene, independent default PBR materials, `KHR_materials_clearcoat`, `KHR_materials_unlit`, per-slot `KHR_texture_transform` (effective `TEXCOORD_0` only; nonzero UV selections are rejected) (offset, scale and rotation), explicit vertex `TANGENT` (packed via 13-bit octahedral encoding within WebGL 2's 16-attribute limit), embedded PNG, JPEG and WebP textures in sRGB or linear space, `Triangles`, `TriangleStrip` and `TriangleFan`. Sparse multi-skeleton animations keep stable slots, support `LINEAR` and `STEP` interpolation and allow per-skeleton playback with `playSkeletonAnimation`.
   * **Rejected with structured errors.** Cycles, multiple parents, skeletons with more than 64 joints, invalid joint indices with nonzero weights, `Points`, `Lines`, `LineLoop`, `LineStrip`, `CUBICSPLINE` interpolation, animated transforms on non-joint nodes and animated morph weights.
3. **Fallback, partial imports and mobile threading**
   * `OgreRoot.create` and `attachOgreWorkerHost` distinguish `[pre_surface]` from `[post_surface]` failures. Before surface creation WebGL 2 can reuse the canvas, even if detached. Once WebGPU owns it, `createFallbackCanvas`, transactional DOM replacement or `fallback_required` provides a fresh canvas. If WebGL 2 also fails after default replacement, `OgreRoot.create` restores the original `<canvas>` and remembers its WebGPU context for retries. With `preferredBackend: "webgpu"`, no fallback occurs.
   * With `strictTextures: true` enabled, `loadGltfWithTextures` uses a stable `import_id` for ownership rollback (`rollback_gltf_import`). It releases this import’s nodes, entities and unshared CPU and GPU resources, including meshes, materials, textures and skeletons. Other IDs stay stable. Budget counters decrease only when resources are released. Use `loadGltfWithTexturesDetailed` to inspect individual texture results.
   * Android `OgreSurfaceView` (`nativeLock` and `engineGeneration`) and iOS `OgreMobileEngine` (`NSLock`) accept `strictTextures`. A texture failure returns `-2` and cancellation during shutdown returns `-1`. The limits are `4096 px` per side and `128 MiB` in total, with reservations made under lock. On mobile, `strictTextures` reports errors after geometry has been committed. It leaves those scene nodes in place.
