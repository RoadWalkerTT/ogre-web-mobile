# OgreWM API reference (v1.0.x)

[繁體中文](../API.md) · **English** · [Documentation](README.md)

This reference covers the public Web TypeScript SDK (`@ogre-wm/sdk`), framework adapters, Web Worker/WebXR modules and native FFI (iOS Swift and Android Kotlin).

## 1. Web TypeScript SDK (`@ogre-wm/sdk`)

### `OgreRoot`

* `static async create(options: EngineOptions): Promise<OgreRoot>`: Detects WebGPU and prefers the slim `wasm-webgpu` bundle (< 400 KB gzip), loading `wasm-webgl` for fallback when allowed.
* `getSceneManager(): SceneManager`: Returns the main scene manager.
* `setCameraPosition(x, y, z)` / `setCameraTarget(x, y, z)`: Set the camera position and look-at target.
* `setClearColor(r, g, b, a)`: Sets the background clear color.
* `setCompositor(options: CompositorOptions)`: Switches three-cascade CSM shadows, ACES tone mapping, exposure, bloom, FXAA, IBL intensity, and HDRI environment presets (`"studio" | "sunset" | "night"`).
* `loadHdrEnvironment(bytes: Uint8Array)`: Uploads a custom Radiance `.hdr` environment texture and rebuilds five prefiltered mip levels on the GPU.
* `setDebugDraw({ wireframeAabb, lightGizmos })`: Toggles world-space entity AABB wireframes and light gizmos.
* `resize(width, height)`: Updates the surface and camera aspect ratio.
* `renderOneFrame(): FrameStats` / `startRenderingLoop(onFrame?)` / `stopRenderingLoop()`: Renders one frame or starts/stops the `requestAnimationFrame` loop.

### `SceneManager` and `SceneNode`

* `getRootSceneNode(): SceneNode`: Gets the permanent root node (handle `0n`).
* `node.createChildSceneNode(name)`: Creates a child node inheriting the parent's transform.
* `node.setPosition(x, y, z)` / `translate(dx, dy, dz)` / `setRotationEuler(pitch, yaw, roll)` / `setScale(sx, sy, sz)`: Modify local transforms, batch-updated in DOD SoA storage.
* `node.attachNewEntity(name, meshId, materialId): Entity`: Creates and attaches a renderable entity.
* `setEntityMaterial(entityHandle, materialId)` / `setEntityCastShadows(entityHandle, castShadows)`: Changes materials or CSM shadow casting dynamically.
* `loadGltf(bytes, parent?)` / `async loadGltfWithTextures(bytes, parent?, options?)` / `async loadGltfWithTexturesDetailed(bytes, parent?, options?)`: Parse `.glb` or embedded `.gltf` hierarchies, PBR/clearcoat materials and sparse multi-skeleton animations. `loadGltfWithTextures` accepts image formats that support header preflight (PNG/JPEG/WebP/GIF) by default, rejecting unknown formats unless `allowUnknownImageFormats: true` is set. It enforces engine-level decoded texture budgets and delegates decoding to `createImageBitmap`. With `strictTextures: true`, failures default to ownership-based rollback (`rollback_gltf_import`) of the import's nodes/entities and non-shared meshes, materials, textures and skeletons, with accounting for freed resident bytes. Disable rollback explicitly using `rollbackOnTextureError: false` if partial import is desired.
* Synchronous `loadGltf` is geometry-only and discards the pending undecoded embedded-image queue. Use asynchronous `loadGltfWithTextures` for complete textures. The core validates slot ownership using the original `import_id` before an asynchronous texture upload; a deleted import cannot overwrite another import. `onTextureError` runs after the batch and any requested rollback; a callback exception cannot skip cleanup.
* `setResidentAssetBudgetBytes(maxBytes)` / `getResidentAssetBytes()` / `getResidentDecodedTextureBytes()` / `getActiveMeshCount()` / `getActiveTextureCount()` / `destroyNodeSubtree(nodeHandle)`: Configure/query the shared engine asset budget (combined parsing and resident accounting, default `256 MiB`), query live resources, or iteratively remove a subtree and reclaim non-shared resources once all nodes in the import become invalid.
* `loadOgreMaterialScript(script)`: Parses single-line/multiline OGRE `.material` scripts into PBR materials via the unified lexer.
* `loadOgreMeshXml(xml)` / `loadOgreBinaryMesh(bytes)` / `loadOgreDotSceneXml(xml, parent?)`: Load classic OGRE meshes and DotScene hierarchies.
* `loadOgreSkeletonXml(xml)` / `loadOgreCompositorScript(script)` / `loadOgreParticleScript(script, x, y, z, materialId)`: Load classic skeleton, post-processing and DOD particle scripts.
* `spawnSkinnedBeam(x, y, z, materialId, parent?)`: Creates a procedural three-joint skin in an independent GPU palette slot (`1..N`).
* `playAnimation(clipIndex, blendDurationSec?)` / `stepAnimation(dtSec)`: Plays or cross-fades animation clips and uploads joint palettes per skeleton.
* `stepParticles(dtSec)` / `addPhysicsBody(node, y, halfHeight?)` / `stepPhysics(dtSec)`: Advances DOD particles and the decoupled physics world, writing transforms back to nodes.
* `pickEntityAtScreen(normX, normY): RayPickHit | null`: Casts a 3D ray from normalized screen coordinates and returns the nearest entity and distance.
* `uploadTextureRgba(...)` / `uploadImageBitmap(...)` / `loadTextureFromUrl(url, srgb?)` / `loadKtx2Texture(name, bytes)` / `bindMaterialTextures(...)`: Loads textures and binds PBR texture slots.
* `spawnInstancedGrid(side, spacing, materialId, parent?)`: Creates a grid of instanced cubes (one draw call).
* `gcUnusedGpuResources(): number`: Reclaims unreferenced GPU mesh and texture VRAM.

### Camera, framework adapters, Web Workers and WebXR

* `OrbitCameraController`: Mouse dragging, wheel zoom and two-finger pinch orbit camera.
* `@ogre-wm/sdk/adapters/react` (`mountOgreForReact`) and `@ogre-wm/sdk/adapters/vue` (`mountOgreForVue`, `createOgreVueDirective`): Dependency-free lifecycle helpers. Supports `onCanvasReplaced`, `createFallbackCanvas`, and `session.canvas`. Default DOM replacement is transactional: when both backends fail, callbacks such as `onCanvasReplaced`/`onReady` throw, or `dispose()` runs, the original canvas is restored and the reference owner notified. Custom `createFallbackCanvas` lifecycle and rollback belong to its caller.
* `@ogre-wm/sdk/worker` (`OgreOffscreenWorkerClient`, `supportsOffscreenCanvas`) and `@ogre-wm/sdk/worker-host` (`attachOgreWorkerHost`): Transfer an `OffscreenCanvas` to a dedicated worker and render via `WasmOgreEngine.create_with_offscreen_canvas`.
* `@ogre-wm/sdk/xr` (`WebXrController`): Detect and manage `immersive-vr`/`immersive-ar` WebXR session lifecycles.

## 2. Native interfaces (`ogre-mobile`)

### iOS (Swift / SPM `OgreMobile`)

Root [Package.swift](../../Package.swift) and C header [OgreMobile.h](../../apps/mobile-shell/ios/OgreMobile.h) provide the Metal `OgreMetalView` and `OgreMobileEngine`:

* Lifecycle and viewport: `attach(view:width:height:)`, `pause()`, `resume()`, `detachSurface()`, `resize(logicalWidth:logicalHeight:dpr:)`.
* Camera/interactions: `orbitCamera(deltaYaw:deltaPitch:zoomDelta:)`, `pickScreenPoint(normX:normY:)`, `onFrameStats`, `onEntityPicked`.
* Assets/rendering: `loadGltf(data:)`, `pendingImageCount()`, `replaceTextureRgba(...)`, `loadOgreMaterial(script:)`, `loadOgreCompositor(script:)`, `loadOgreParticle(script:x:y:z:materialId:)`, `loadHdrEnvironment(data:)`, `loadKtx2Texture(data:)`, `setEnvironmentPreset(_:)`, `playAnimation(clipIndex:blendDurationSec:)`, `setDebugDraw(wireframeAabb:lightGizmos:)`, `gcGpuResources()`.

### Android (Kotlin / JNI `:ogre-sdk` multi-ABI AAR)

[`OgreSurfaceView.kt`](../../apps/mobile-shell/android/ogre-sdk/src/main/java/org/ogrewm/mobile/OgreSurfaceView.kt) in `org.ogrewm.mobile` binds `ANativeWindow*` through [android_jni.rs](../../crates/ogre-mobile/src/android_jni.rs) and selects backends sequentially (Vulkan first, OpenGL ES 3.0 fallback).

* Lifecycle: `onActivityPause`, `onActivityResume`, `releaseEngine`.
* Touch/picking: `onEntityPicked`, `pickScreenPoint`.
* Environment/animation: `setEnvironmentPreset`, `playAnimation`, `playSkeletonAnimation`.
* Assets: `loadGltf`, `loadGltfWithTextures`, `pendingImageCount`, `replaceTextureRgba`, `loadHdrEnvironment`, `loadKtx2Texture`.
* OGRE scripts: `loadOgreMaterial`, `loadOgreCompositor`, `loadOgreParticle`; debug draw and GPU GC: `setDebugDraw`, `gcGpuResources`.

## 3. Asset budgets and glTF 2.0 compatibility

### Import and engine-resident resource limits

- The WASM and native engine instances default to a combined `256 MiB` resident asset budget across repeated/concurrent imports (adjustable through `setResidentAssetBudgetBytes`). `load_gltf_from_slice_with_budget` enforces the remaining budget during parsing, including nodes, names, entities, materials, mesh metadata and embedded-image metadata. Engine-wide caps: `65,536` live nodes, `256` live skeletons.
- Radiance `.hdr`: default `64 MiB` decoded budget (`DEFAULT_HDR_MAX_DECODED_BYTES`), configurable with `parse_radiance_hdr_with_budget`. Truncated/over-budget inputs are rejected before pixel allocation.
- glTF 2.0 / `.glb`: vertices `2,000,000`; indices `6,000,000`; decoded bytes `128 MiB`; embedded encoded images `128 MiB`; nodes `65,536`; depth `16,384`; instantiated entities `65,536`; morph targets per primitive `64`; skeletons `256`; joints per skeleton `64` (GPU `MAX_SKIN_JOINTS`); animations `1,024`; channels `65,536`; keyframes `1,000,000`. Sparse `SkinAnimationTable` storage scales with skeletons plus targeted channels rather than their product.
- OGRE binary `.mesh`: `256` submeshes, `2,000,000` cumulative vertices, `6,000,000` indices, `128 MiB` decoded bytes; shared vertices compacted to each submesh's referenced indices.
- Browser/native image decoding: each dimension at most `4096 px`, per-image `4096 x 4096` pixels, engine combined `128 MiB` decoded RGBA. Web permits header-preflight formats PNG/JPEG/WebP/GIF by default; unknown formats require `allowUnknownImageFormats: true`. Reject corrupt/truncated headers before invoking the decoder. Native iOS and Android reserve budget under lock before decoding to avoid concurrent overcommit.

### glTF support and explicit rejection

| Supported | Rejected (structured error) |
| --- | --- |
| Parent-first hierarchy from the default or first scene | Cyclic graphs or nodes with multiple parents |
| Independent default PBR materials, `KHR_materials_clearcoat`, embedded sRGB/linear PNG/JPEG/WebP textures | Skeletons with more than 64 joints or out-of-range joint indices with nonzero weights |
| `Triangles`, `TriangleStrip`, `TriangleFan` topology | `Points`, `Lines`, `LineLoop`, `LineStrip` topology |
| Sparse isolated per-skeleton animation slots, `LINEAR`/`STEP` interpolation, `playSkeletonAnimation` | `CUBICSPLINE`, non-joint node transform animation and morph-weight animation |

### Backend fallback, partial import and native threading

- `OgreRoot.create` and `attachOgreWorkerHost` distinguish `[pre_surface]` from `[post_surface]` failures. An untouched canvas (including a detached canvas) may be reused for WebGL 2 after a pre-surface failure. If WebGPU has locked the canvas, use `createFallbackCanvas`, transactional default DOM replacement, or worker `fallback_required`. If WebGL 2 initialization also fails after a default replacement, restore the original `<canvas>` and record it as WebGPU-touched to avoid unsafe context switching on later attempts. Strict `preferredBackend: "webgpu"` never falls back.
- Web `loadGltfWithTextures` uses a stable `import_id` for ownership rollback (`rollback_gltf_import`) by default on `strictTextures: true` failures. It frees nodes/entities and CPU/GPU meshes, materials, textures and skeletons that are not shared by other live entities, preserving stable IDs of other imports and decrementing budget only for actually reclaimed resources. Use `loadGltfWithTexturesDetailed` to inspect success/failure lists.
- Android `OgreSurfaceView` (`nativeLock` + `engineGeneration`) and iOS `OgreMobileEngine` (`NSLock`) support optional `strictTextures` (`-2` on failure, `-1` on engine destruction/abort). They enforce `4096 px` per dimension and reserve combined `128 MiB` decoded budget under lock. Native `strictTextures` is **non-transactional**: it returns an error code after geometry commit without automatically rolling back committed native scene nodes.
