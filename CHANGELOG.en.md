# Changelog

**English** · [繁體中文](CHANGELOG.md) · [简体中文](CHANGELOG.zh-Hans.md)　|　[Documentation](docs/README.en.md)

## Unreleased (review fixes)

- Procedural scene traversal, transforms and cloning are iterative, with explicit depth/node limits and cycle checks.
- Geometry cache invalidates changed attribute identity/version, topology and bounds; compatible dynamic streams update in place. Retired streams remain charged until explicit renderer reset.
- Rapier raycasts ignore standalone ground colliders. Scene sync converts world poses into parent-relative TRS, preserving local scale; unsupported singular, reflected or sheared poses are left unchanged.
- glTF texture coordinate selection respects extension overrides; unsupported effective UV sets fail explicitly instead of silently sampling UV0.
- Run existing CI on release candidate branches without requiring a pull request or weakening the full-history release privacy gate.

## v1.3.0 (2026-12-26)

### Cross-platform GPU pass profiling, SSIM golden regression, Rapier physics plugin and framework starters
* **Cross-platform `TIMESTAMP_QUERY` profiling and resource telemetry**
  * [pipeline.rs](crates/ogre-render/src/pipeline.rs) enables `GpuTimer` across all backends supporting `TIMESTAMP_QUERY` (WebGPU, Metal and Vulkan) to report millisecond pass timings for pre-skinning, shadows, main PBR scene and postprocessing.
  * [lib.rs](crates/ogre-wasm/src/lib.rs), [engine.ts](packages/sdk/src/engine.ts) and [types.ts](packages/sdk/src/types.ts) add `setGpuProfilingEnabled`, `getGpuTimings` (`GpuPassTimings`) and `getResourceStats` (`EngineResourceStats`). [index.html](apps/web-demo/index.html) and [main.ts](apps/web-demo/src/main.ts) expose Skybox, MSAA 4× and GPU pass profiler controls and live telemetry in the Web Playground HUD.
  * [lib.rs](crates/ogre-mobile/src/lib.rs), [android_jni.rs](crates/ogre-mobile/src/android_jni.rs), [OgreMobile.h](apps/mobile-shell/ios/OgreMobile.h), [OgreMetalView.swift](apps/mobile-shell/ios/OgreMetalView.swift) and [OgreSurfaceView.kt](apps/mobile-shell/android/ogre-sdk/src/main/java/org/ogrewm/mobile/OgreSurfaceView.kt) add `ogre_mobile_set_compositor_v2`, `ogre_mobile_set_gpu_profiling`, `ogre_mobile_get_gpu_timings` and `ogre_mobile_resident_asset_bytes` with Swift and Kotlin `GpuTimings` types.
* **SSIM golden-image GPU regression testing**
  * [headless.rs](crates/ogre-render/src/headless.rs) adds 8×8 windowed SSIM (`OffscreenFrame::ssim_rgb`) and `gpu_v12_skybox_kawase_bloom_msaa4_and_spot_shadow_visual_regression`, verifying spot-light perspective shadows, HDRI skybox illumination, Dual Kawase bloom, deterministic 4× MSAA repeatability (`SSIM > 0.999`), `KHR_materials_unlit`, `KHR_texture_transform` and explicit vertex `TANGENT`.
* **Standalone pure-Rust Rapier physics crate and framework starters**
  * Added workspace plugin crate [crates/ogre-physics-rapier](crates/ogre-physics-rapier/src/lib.rs) implementing `ogre_core::PhysicsWorld` on pure-Rust `rapier3d 0.36` (`Cuboid`, `Ball`, `CapsuleY`, static ground, impulses, 3D raycasts and `SceneManager` transform sync) with zero bytes added to core or WebGPU WASM builds.
  * Added minimal starter templates in [examples/react-starter](examples/react-starter/README.md), [examples/vue-starter](examples/vue-starter/README.md) and [examples/nextjs-starter](examples/nextjs-starter/README.md), plus trilingual Tutorial 05 ([05-v130-rendering-profiling-physics.en.md](docs/tutorials/05-v130-rendering-profiling-physics.en.md)).

## v1.2.0 (2026-12-26)

### HDRI skybox, Dual Kawase bloom, optional 4× MSAA, spot shadows, glTF extensions and KTX2 Zstd transcoding
* **Rendering upgrades**
  * Added [skybox.wgsl](crates/ogre-render/src/shaders/skybox.wgsl) reusing the split-sum prefiltered environment cubemap with configurable roughness blur, and [bloom.wgsl](crates/ogre-render/src/shaders/bloom.wgsl) implementing a multi-stage Dual Kawase downsample and upsample bloom pyramid.
  * [compositor.rs](crates/ogre-render/src/compositor.rs), [pipeline.rs](crates/ogre-render/src/pipeline.rs) and [headless.rs](crates/ogre-render/src/headless.rs) support runtime toggling between 1× and 4× MSAA (`msaa_samples: 1 | 4`), falling back safely to 1× + FXAA on WebGL 2 or adapters without 4× resolve support.
  * Expanded the shadow atlas to 4 tiles (`2048 × 512`: tiles 0..2 directional 3-cascade CSM, tile 3 primary spot-light perspective shadow map with 3×3 PCF).
* **glTF 2.0 extensions and explicit vertex tangents (WebGL 2 16-attribute safe)**
  * [gltf_loader.rs](crates/ogre-assets/src/gltf_loader.rs), [material.rs](crates/ogre-assets/src/material.rs) and [pbr.wgsl](crates/ogre-render/src/shaders/pbr.wgsl) add `KHR_materials_unlit`, per-slot `KHR_texture_transform` (offset, scale and rotation across all 4 PBR texture slots) and explicit vertex `TANGENT` parsing packed as 13-bit octahedral coordinates + 1-bit handedness inside `@location(9) color_tangent: vec4<f32>` (`StreamVertex` is 120 bytes, `MaterialUniform` is 288 bytes, zero extra vertex attributes).
* **Feature-gated KTX2 Zstd supercompression inflation**
  * [texture.rs](crates/ogre-assets/src/texture.rs) adds the optional `ktx2-transcode` Cargo feature (off by default, pure-Rust `ruzstd` with a 64 MiB streaming decompression cap `MAX_KTX2_UNCOMPRESSED_BYTES`), adding zero bytes to the slim WebGPU WASM bundle.

## v1.1.0 (2026-12-25)

### Procedural rendering pipeline, `MeshRenderer`, `FramePacer`, GPU pre-skinning and region recoloring
* Added the zero-dependency `@ogre-wm/sdk/procedural` scene graph, layered animation controller, damped springs, `TwoBoneIK` and `ParadeRing`.
* Added streaming `MeshRenderer` exports in both WASM bundles, WebGPU `FramePacer`, WebGPU compute pre-skinning pose reuse, shifted-perspective lenses (`ShiftedPerspective`), batched `setNodeTransforms`, animation replay (`seekAnimation` / `getSkinMatrices`) and `CharacterAppearance` region overlays.

## v1.0.6 (2026-12-24)

### glTF rollback, canvas restoration, native memory reservations and release checks
* **Import budgets and resource ownership (P1)**
  * [gltf_loader.rs](crates/ogre-assets/src/gltf_loader.rs) added `load_gltf_from_slice_with_budget` to enforce the remaining resident budget while parsing. Accounting covers materials, mesh metadata, nodes, names, entities, joint names and embedded image metadata. WASM and mobile enforce engine-wide limits of `65,536` live nodes and `256` skeletons.
  * [lib.rs](crates/ogre-wasm/src/lib.rs), [scene_manager.rs](crates/ogre-core/src/scene_manager.rs) and [scene-manager.ts](packages/sdk/src/scene-manager.ts) associate each stable `import_id` with `GltfImportRecord`. Vacant slots can be reused and unused trailing slots reclaimed. Added `take_last_gltf_import_id`, `rollback_gltf_import`, `resident_decoded_texture_bytes`, `active_mesh_count`, `active_material_count` and `active_texture_count`. Failed imports, imports with no roots, nested or reparented nodes and ancestor removal now reclaim unshared CPU and GPU resources and skeletons. Counters reflect bytes actually freed, preserving other imports’ IDs.
* **Canvas rollback and framework cleanup (P2)**
  * [engine.ts](packages/sdk/src/engine.ts) restores the original `<canvas>` when WebGPU fails and WebGL 2 fails on the replacement. A `WeakSet` tracks canvases with existing contexts so retries avoid incompatible modes.
  * [react.ts](packages/sdk/src/adapters/react.ts) cleans up after errors in `onCanvasReplaced` or `onReady` and interruptions by `dispose()`. It restores the default canvas and notifies ref owners. The caller manages a custom `createFallbackCanvas`.
* **Image decoding and release workflows**
  * [OgreMetalView.swift](apps/mobile-shell/ios/OgreMetalView.swift) and [OgreSurfaceView.kt](apps/mobile-shell/android/ogre-sdk/src/main/java/org/ogrewm/mobile/OgreSurfaceView.kt) reserve `residentDecodedTextureBytes` under a lock before decoding. A failure or generation change returns the reservation. Native `strictTextures` reports errors without rolling back geometry.
  * [scene-manager.ts](packages/sdk/src/scene-manager.ts) rejects unknown formats before decoding unless `allowUnknownImageFormats: true` is enabled. PNG, JPEG, WebP and GIF are recognized.
  * [ci.yml](.github/workflows/ci.yml) now runs on Linux. The independent [macos-ios.yml](.github/workflows/macos-ios.yml) runs for relevant native, Rust and iOS pull requests, `release/**`, release candidate tags and manual requests, canceling redundant runs on the same branch. [release.yml](.github/workflows/release.yml) waits for all five verification and packaging jobs before publishing.

## v1.0.5 (2026-12-23)

### React and Vue fallback, sparse animation, joint validation and release requirements
* **Canvas rebinding (P1)**
  * [react.ts](packages/sdk/src/adapters/react.ts) and [vue.ts](packages/sdk/src/adapters/vue.ts) bind sizing, `OrbitCameraController`, picking, `ResizeObserver` and cleanup to the active canvas (`session.canvas`) after a late `"auto"` fallback. Added `onCanvasReplaced`. After a default DOM replacement, `dispose()` restores the original node for unmount and StrictMode remount.
  * [orbit-camera.ts](packages/sdk/src/orbit-camera.ts) handles errors from `setPointerCapture` and `releasePointerCapture` on synthetic or detached `PointerEvent` events.
* **Sparse animation storage and the 64-joint GPU limit (P1 and P2)**
  * [skeleton.rs](crates/ogre-assets/src/skeleton.rs) and [gltf_loader.rs](crates/ogre-assets/src/gltf_loader.rs) added sparse `SkinAnimationTable` storage. Memory scales with skeletons plus targeted channels, avoiding a 256 × 256 allocation for unrelated clips while preserving global indices.
  * Shared `MAX_GPU_SKIN_JOINTS = 64` matches `MAX_SKIN_JOINTS` in [uniforms.rs](crates/ogre-render/src/uniforms.rs) through a compile-time assertion. Importers check joint counts and every nonzero-weight `JOINTS_0` index before uploading.
* **GPU CI diagnostics and exact-commit release checks**
  * [headless.rs](crates/ogre-render/src/headless.rs) and [pipeline.rs](crates/ogre-render/src/pipeline.rs) report `wgpu::AdapterInfo`. `OGRE_REQUIRE_GPU_TESTS=1` makes skipped GPU tests fail. [ci.yml](.github/workflows/ci.yml) ran two serial passes on Ubuntu Lavapipe (`--test-threads=1 --nocapture`).
  * [release.yml](.github/workflows/release.yml) added `verify-rust` and Metal checks in `package-ios`. Package publication and `create-github-release` require successful checks on the exact `GITHUB_SHA`.
* **Canvas reuse, resident budgets, texture validation and rollback (P2)**
  * [pipeline.rs](crates/ogre-render/src/pipeline.rs) distinguishes `[pre_surface]` and `[post_surface]` failures. [engine.ts](packages/sdk/src/engine.ts) and [ogre-worker-host.ts](packages/sdk/src/worker/ogre-worker-host.ts) reuse an untouched canvas even when detached from the DOM.
  * [scene_node.rs](crates/ogre-core/src/scene_node.rs), [scene_manager.rs](crates/ogre-core/src/scene_manager.rs), [lib.rs](crates/ogre-wasm/src/lib.rs) and [lib.rs](crates/ogre-mobile/src/lib.rs) share a `256 MiB` resident limit across imports and use iterative `destroy_node_subtree` rollback.
  * [scene-manager.ts](packages/sdk/src/scene-manager.ts) checks headers, enforces `4096 px` per side, shares a decoding budget across concurrent imports and adds `loadGltfWithTexturesDetailed` and default `strictTextures: true` rollback. iOS [OgreMetalView.swift](apps/mobile-shell/ios/OgreMetalView.swift) and Android [OgreSurfaceView.kt](apps/mobile-shell/android/ogre-sdk/src/main/java/org/ogrewm/mobile/OgreSurfaceView.kt) enforce 4096 pixels per side and 128 MiB overall and support `strictTextures`.

## v1.0.4 (2026-12-23)

### Iterative traversal, allocation limits, canvas fallback and worker startup
* **Deep hierarchies and preflight checks (P1)**
  * [gltf_loader.rs](crates/ogre-assets/src/gltf_loader.rs), [scene_node.rs](crates/ogre-core/src/scene_node.rs) and [skeleton.rs](crates/ogre-assets/src/skeleton.rs) use explicit stacks to detect cycles, expand nodes, compute world transforms, export scene trees and resolve joints. `wasm-webgpu` and `wasm-webgl` imported and rendered a valid 8,192-level hierarchy.
  * [gltf_loader.rs](crates/ogre-assets/src/gltf_loader.rs) checks sparse accessors, index expansion, Base64 data URIs, morphs, skins, keyframes and images before allocation and adds `Vec::try_reserve_exact`. Checks in [scene-manager.ts](packages/sdk/src/scene-manager.ts) (PNG, JPEG, WebP and GIF), [OgreMetalView.swift](apps/mobile-shell/ios/OgreMetalView.swift) (`CGImageSourceCopyPropertiesAtIndex`) and [OgreSurfaceView.kt](apps/mobile-shell/android/ogre-sdk/src/main/java/org/ogrewm/mobile/OgreSurfaceView.kt) (`inJustDecodeBounds`) limit pixels and total memory before decoding.
* **WebGPU device ordering and fallback (P1)**
  * [pipeline.rs](crates/ogre-render/src/pipeline.rs) requests an adapter and device on `BROWSER_WEBGPU` before `create_surface`. Device failure now leaves the canvas available.
  * [engine.ts](packages/sdk/src/engine.ts), [main.ts](apps/web-demo/src/main.ts), [ogre-worker-host.ts](packages/sdk/src/worker/ogre-worker-host.ts) and [ogre-worker.ts](packages/sdk/src/worker/ogre-worker.ts) implement `createFallbackCanvas`, `root.canvas` and `fallback_required`. Late failures in `auto` mode use a fresh WebGL 2 canvas. Strict `webgpu` mode keeps its backend.
* **Transactional worker startup and texture errors (P2)**
  * [ogre-worker-host.ts](packages/sdk/src/worker/ogre-worker-host.ts) enters `ready` after buffered commands and scheduling succeed. On failure it frees the candidate engine once, clears queued work and reports one `error`. Startup can then be retried.
  * [scene-manager.ts](packages/sdk/src/scene-manager.ts) distinguishes an empty texture list from missing decoders, malformed metadata, excessive image dimensions and cancellation via `dispose()`.
* **Native generations and stable animation slots (P2)**
  * Android [OgreSurfaceView.kt](apps/mobile-shell/android/ogre-sdk/src/main/java/org/ogrewm/mobile/OgreSurfaceView.kt) checks `engineGeneration` to prevent stale uploads after recreation. iOS [OgreMetalView.swift](apps/mobile-shell/ios/OgreMetalView.swift) returns `-1` after teardown. [Package.swift](Package.swift) adds the `ImageIO` linker setting.
  * [gltf_loader.rs](crates/ogre-assets/src/gltf_loader.rs) preserves one slot per `gltf.animations()` entry across multiple skeletons. `playSkeletonAnimation(skinSlot, clipIndex, blendDurationSec)` and `getSkeletonCount()` span Rust, WASM, C, JNI, Swift, Kotlin and TypeScript. Updated [API.md](docs/API.en.md) and [MIGRATION_FROM_OGRE.md](docs/MIGRATION_FROM_OGRE.en.md).

## v1.0.3 (2026-12-23)

### Asset validation, glTF correctness, workers and reproducible releases
* **Import memory limits**
  * [ibl.rs](crates/ogre-render/src/ibl.rs) added `DEFAULT_HDR_MAX_DECODED_BYTES` (64 MiB) and `parse_radiance_hdr_with_budget`. Scanlines are checked before pixel allocation using minimum payload sizes and an allocation-free validation pass. Allocation uses `Vec::try_reserve_exact`. [main.ts](apps/web-demo/src/main.ts) caps uploads at 64 MiB.
  * [ogre_binary_mesh.rs](crates/ogre-assets/src/ogre_binary_mesh.rs) limits files to 256 submeshes, caps total vertices, indices and bytes, validates indices and compacts shared vertices per submesh.
* **glTF hierarchies, animation, topology and concurrent textures**
  * [gltf_loader.rs](crates/ogre-assets/src/gltf_loader.rs) validates acyclic single-parent scenes and emits parents first on WASM and mobile. Child nodes listed before their parents retain their hierarchy.
  * [skeleton.rs](crates/ogre-assets/src/skeleton.rs) and [gltf_loader.rs](crates/ogre-assets/src/gltf_loader.rs) isolate `skin_animations` by skeleton, support `STEP` interpolation and reject `CUBICSPLINE` and non-joint animation. Each default `DefaultGltfMaterial` gets a separate slot. `TriangleStrip` and `TriangleFan` expand to triangles. Unsupported topologies return errors.
  * [scene-manager.ts](packages/sdk/src/scene-manager.ts) drains each WASM image queue before the first `await` to isolate concurrent `Promise.all` loads. Added `isDisposed()` guards and error reporting through `onTextureError` and `strictTextures`.
* **Workers, backend reporting and mobile playground**
  * [wasm-bridge.ts](packages/sdk/src/wasm-bridge.ts), [engine.ts](packages/sdk/src/engine.ts) and [ogre-worker-host.ts](packages/sdk/src/worker/ogre-worker-host.ts) share `probeBrowserWebGpuAdapter` and `resolveWebBackendPlan`. Worker `auto` mode can select `loadWebGlWasm`. Added `idle`, `initializing`, `ready` and `disposed` states, buffered startup messages and cleanup for `dispose` races. `OgreRoot` reports the actual backend and fails explicitly when `webgpu` is unavailable.
  * [lib.rs](crates/ogre-wasm/src/lib.rs) and [scene-manager.ts](packages/sdk/src/scene-manager.ts) serialize picks as JSON, preserving `|`, quotes and Unicode in entity names.
  * [index.html](apps/web-demo/index.html) and [main.ts](apps/web-demo/src/main.ts) support 320, 390 and 430 px screens with a compact safe-area HUD, a collapsed inspector and a GPU retry overlay.
* **Native threading and reproducible releases**
  * Android [OgreSurfaceView.kt](apps/mobile-shell/android/ogre-sdk/src/main/java/org/ogrewm/mobile/OgreSurfaceView.kt) (`nativeLock`) and iOS [OgreMetalView.swift](apps/mobile-shell/ios/OgreMetalView.swift) (`NSLock` and idempotent `destroy()`) synchronize C calls and embedded image extraction. [OgreMobile.h](apps/mobile-shell/ios/OgreMobile.h) and [crates/ogre-mobile/src/lib.rs](crates/ogre-mobile/src/lib.rs) specify single-thread ownership.
  * Tracked `Cargo.lock`, adopted `--locked` and `npm ci`, pinned GitHub Actions and Rust `1.100.1`, verified `wasm-pack` with SHA-256 and reduced job permissions. [release.yml](.github/workflows/release.yml) requires the `OgreMobile.xcframework.zip` hash and rejects checksum mismatches in `Package.swift`.

## v1.0.2 (2026-12-23)

### Cross-platform package distribution
* **SwiftPM binary distribution**
  * [package-ios-xcframework.sh](scripts/package-ios-xcframework.sh) puts `OgreMobile.xcframework/` at the archive root, removes `__MACOSX` and writes a SHA-256 file using `swift package compute-checksum`. This fixes the nested `apps/mobile-shell/ios/build/` layout that Xcode could not resolve.
  * [Package.swift](Package.swift) switched from a local `path` to a GitHub Release `.binaryTarget(url:checksum:)`. Xcode and SwiftPM consumers can install without Rust.
* **Android Maven packaging and GitHub Packages**
  * [ogre-sdk/build.gradle.kts](apps/mobile-shell/android/ogre-sdk/build.gradle.kts) added `maven-publish`, `singleVariant("release") { withSourcesJar() }`, MIT POM metadata and the Maven destination `org.ogrewm:ogre-sdk:1.0.2`. [sync-version.sh](scripts/sync-version.sh) synchronizes versions.
  * [release.yml](.github/workflows/release.yml) uses `packages: write` to publish `:ogre-sdk` to GitHub Packages on tags. It checks `crates.io` packaging and keeps the checksum in `Package.swift` consistent with the SHA-256 of `OgreMobile.xcframework.zip`.
* **Web SDK packaging and documentation**
  * Included [packages/sdk/README.md](packages/sdk/README.md) in the `@ogre-wm/sdk` archive. [README.md](README.en.md) gained CI, Pages, release and MIT badges and four installation paths. [ROADMAP.md](docs/ROADMAP.en.md) covers plans after `v1.0`.

## v1.0.1 (2026-12-23)

### Parser checks, rendering fixes and mobile resource cleanup
* **Asset parsing**
  * [ogre_binary_mesh.rs](crates/ogre-assets/src/ogre_binary_mesh.rs) and [texture.rs](crates/ogre-assets/src/texture.rs) use `checked_add` and `checked_mul` with vertex and index limits to guard against overflow or excessive allocation from malformed `.mesh` and `.ktx2` files on 32-bit `wasm32`.
  * [skeleton.rs](crates/ogre-assets/src/skeleton.rs) and [ogre_skeleton.rs](crates/ogre-assets/src/ogre_skeleton.rs) track unvisited, visiting and resolved bones to detect cycles before recursion overflows. Fixed attribute boundaries in [ogre_xml_parser.rs](crates/ogre-assets/src/ogre_xml_parser.rs) and `ogre_skeleton.rs` so `x="` cannot match `qx="`.
  * [gltf_loader.rs](crates/ogre-assets/src/gltf_loader.rs) keeps indices aligned with `gltf.images()` even when an external URI precedes embedded textures. [mesh.rs](crates/ogre-assets/src/mesh.rs) ignores non-finite `NaN` morph weights.
* **Scene graph and GPU fixes**
  * In [scene_node.rs](crates/ogre-core/src/scene_node.rs), `destroy_node` calls `mark_subtree_dirty` recursively after reparenting children so descendant world matrices are recomputed. [camera.rs](crates/ogre-core/src/camera.rs) and [scene_manager.rs](crates/ogre-core/src/scene_manager.rs) guard against coincident targets, collinear `up` vectors and non-finite aspect ratios.
  * [uniforms.rs](crates/ogre-render/src/uniforms.rs), [pipeline.rs](crates/ogre-render/src/pipeline.rs) and [headless.rs](crates/ogre-render/src/headless.rs) place the primary directional light (`LightType::Directional`) in slot `0` to match cascaded shadows regardless of insertion order.
  * [pbr.wgsl](crates/ogre-render/src/shaders/pbr.wgsl) computes `perturb_normal` derivatives before alpha-mask `discard` to satisfy WGSL uniformity. `safe_normalize` guards backlit `v + l == 0` against `NaN`. Disabled shadows skip PCF. Clearcoat IBL now conserves energy. [postprocess.wgsl](crates/ogre-render/src/shaders/postprocess.wgsl) uses `textureSampleLevel(..., 0.0)` and clamps negative HDR inputs.
  * [pipeline.rs](crates/ogre-render/src/pipeline.rs) uploads active meshes and textures on demand in `render_instanced` so `gc_unused_resources` can reclaim them. `GpuTexture::from_texture_data` checks hardware limits and uses a 1×1 fallback for invalid KTX2 data. [ibl.rs](crates/ogre-render/src/ibl.rs) validates HDR axes and handles `+Y +X` vertical flips.
* **Web SDK, iOS, Android and CI**
  * `@ogre-wm/sdk` ([engine.ts](packages/sdk/src/engine.ts), [orbit-camera.ts](packages/sdk/src/orbit-camera.ts), [scene-manager.ts](packages/sdk/src/scene-manager.ts), [ogre-worker.ts](packages/sdk/src/worker/ogre-worker.ts), [ogre-worker-host.ts](packages/sdk/src/worker/ogre-worker-host.ts), [react.ts](packages/sdk/src/adapters/react.ts) and [webxr-session.ts](packages/sdk/src/xr/webxr-session.ts)) added idempotent `OgreRoot.dispose()` for WASM cleanup. Fixed a race when stopping the loop inside `onFrame` and prevented jumps after pinch gestures. Added `OgreOffscreenWorkerClient.orbit()` and `onMessage()`. `loadGltfWithTextures` supports worker `OffscreenCanvas` and isolates individual image errors.
  * `ogre-mobile` ([lib.rs](crates/ogre-mobile/src/lib.rs)) uses dynamic multi-skeleton palettes so `.glb` imports preserve built-in skeletons. `Drop` releases the `wgpu` surface before `ANativeWindow*`. FFI calls reject `NaN` inputs and use `catch_unwind` to guard `ogre_mobile_render_frame`.
  * On iOS, [OgreMetalView.swift](apps/mobile-shell/ios/OgreMetalView.swift) uses a weak `DisplayLinkProxy` to break a `CADisplayLink` retain cycle, avoids redundant SwiftUI FFI calls and restores straight alpha in `CGContext`. On Android, [OgreSurfaceView.kt](apps/mobile-shell/android/ogre-sdk/src/main/java/org/ogrewm/mobile/OgreSurfaceView.kt) and [MainActivity.kt](apps/mobile-shell/android/app/src/main/java/org/ogrewm/mobile/MainActivity.kt) smooth the transition from pinch to drag, disable premultiplied alpha in `BitmapFactory` and synchronize animation labels.
  * GitHub Actions ([ci.yml](.github/workflows/ci.yml), [pages.yml](.github/workflows/pages.yml) and [release.yml](.github/workflows/release.yml)) moved to Node 24 and direct `wasm-pack v0.15.2` downloads, clearing Node 20 deprecation warnings.

## v1.0.0 (2026-12-23)

### SemVer 1.0.0 API freeze and public release
* Froze the `1.0.0` interfaces for Rust (`ogre-core`, `ogre-assets` and `ogre-render`), web (`@ogre-wm/sdk`) and native apps (`OgreMobile` Swift and `:ogre-sdk` Android `.aar`). Updated workspace versions to `1.0.0` (Android `versionCode = 10000`).
* [release.yml](.github/workflows/release.yml) added `create-github-release` to attach `OgreMobile.xcframework.zip`, `ogre-sdk-release.aar` and `ogre-wm-sdk-1.0.0.tgz` to tagged releases.
* Added [SECURITY.md](SECURITY.md), issue and pull request templates, and crates.io metadata (`readme`, `keywords` and `categories`). Documentation uses relative repository links.
* Verified WebGPU, WebGL 2, iOS Metal and Android Vulkan before the first public GitHub push.

## v0.9.0 (2026-12-23)

### glTF color spaces and mobile decoding
* [gltf_loader.rs](crates/ogre-assets/src/gltf_loader.rs) maps `texture().source().index()` to `images[]`. Albedo and emissive slots use sRGB. Normal, metallic-roughness and occlusion slots use linear data. Web [scene-manager.ts](packages/sdk/src/scene-manager.ts) now passes the correct `srgb` flag to `loadGltfWithTextures`.
* Added pending image bytes and metadata to `crates/ogre-mobile` through C and JNI. Swift ([OgreMetalView.swift](apps/mobile-shell/ios/OgreMetalView.swift) and `CGContext`) and Kotlin ([OgreSurfaceView.kt](apps/mobile-shell/android/ogre-sdk/src/main/java/org/ogrewm/mobile/OgreSurfaceView.kt) and `BitmapFactory`) now implement `loadGltfWithTextures`.

### Combined `.glb` and OffscreenCanvas worker tests
* Added unit and browser upload tests ([verify-web-e2e.py](scripts/verify-web-e2e.py)) for `.glb` with embedded PNG albedo in sRGB, a linear normal map and `KHR_materials_clearcoat`.
* [engine.test.ts](packages/sdk/src/engine.test.ts) tests the `attachOgreWorkerHost` lifecycle. Browser checks cover `OffscreenCanvas`.

### CI, releases and packaging
* [ci.yml](.github/workflows/ci.yml) and [release.yml](.github/workflows/release.yml) added Ubuntu `mesa-vulkan-drivers` (Lavapipe), `cargo doc --workspace --no-deps`, macOS Metal tests, dual-ABI `armv7-linux-androideabi`, Gradle `:ogre-sdk:assembleRelease` `.aar` packaging and ordered `crates.io` publication.
* [sync-version.sh](scripts/sync-version.sh) synchronizes crate dependency versions. Added `@ogre-wm/sdk` package metadata and `LICENSE`. Excluded `dist/**/*.test.*` tests from the tarball.

## v0.8.0 (2026-12-23)

### Stress tests
* [bench_v08_stress.rs](crates/ogre-render/examples/bench_v08_stress.rs) measured five workloads in release mode.
  * 50,000 nodes with three LODs, culling and instancing took **1.357 ms/frame** with 24 draws.
  * Animation evaluation for 16 skeletons with 16 joints each (256 bones) took **0.010 ms/frame**.
  * Integration and matrix packing for 10,000 active particles took **0.061 ms/frame**.
  * Ray picking across 1,000 entities took **16.31 µs/query**.
  * The offscreen Metal test passed at `640 x 360` with three cascades, four skeletons, clearcoat, double-sided rendering and morphs.

### WebGPU shader validation
* [pbr.wgsl](crates/ogre-render/src/shaders/pbr.wgsl) switched cascaded shadow comparisons from implicit derivatives (`textureSampleCompare`) to explicit level zero (`textureSampleCompareLevel`), passing Chrome Dawn’s WGSL uniformity analysis.
* [verify-web-e2e.py](scripts/verify-web-e2e.py) monitors browser `WGSL` and `GPUValidationError` warnings to catch validation errors in CI.

### Migration guide, documentation and platform checks
* [MIGRATION_FROM_OGRE.md](docs/MIGRATION_FROM_OGRE.en.md) compares OGRE 1.x and Ogre-Next classes, asset formats and lifecycle rules with OgreWM.
* Updated [README.md](README.en.md), [API.md](docs/API.en.md), [ARCHITECTURE.md](docs/ARCHITECTURE.en.md), [BENCHMARKS.md](docs/BENCHMARKS.en.md) and [ROADMAP.md](docs/ROADMAP.en.md).
* `./scripts/sync-version.sh 0.8.0` synchronized workspace versions to `0.8.0` (Android `versionCode = 800`). Verification covered Rust, both WASM builds, TypeScript, `npm pack`, browser tests for WebGPU and WebGL 2, and screenshot checks on the iOS Metal simulator and Android Vulkan emulator.

## v0.7.0 (2026-12-23)

### Shared OGRE lexer
* [ogre_lexer.rs](crates/ogre-assets/src/ogre_lexer.rs) handles `//` comments, quoted identifiers and brace-aware streaming through `tokenize_ogre_script` and `OgreTokenCursor`.
* `.material`, `.particle` and `.compositor` parse multiline and compact single-line `{ ... }` syntax. Added unit tests for single-line input and integration checks with compiled WASM.

### Mobile APIs and debug HUD
* `crates/ogre-mobile` (C and JNI), Swift ([OgreMetalView.swift](apps/mobile-shell/ios/OgreMetalView.swift)) and Kotlin ([OgreSurfaceView.kt](apps/mobile-shell/android/ogre-sdk/src/main/java/org/ogrewm/mobile/OgreSurfaceView.kt)) added `set_debug_draw`, `load_ogre_compositor`, `load_ogre_particle`, `gc_gpu_resources` and per-frame particle updates.
* The SwiftUI ([OgreDemoApp.swift](apps/mobile-shell/ios/OgreDemoApp/OgreDemoApp.swift)) and Android ([MainActivity.kt](apps/mobile-shell/android/app/src/main/java/org/ogrewm/mobile/MainActivity.kt)) HUDs gained a `AABB` wireframe toggle.

### OffscreenCanvas workers and version synchronization
* `ogre-render` and `ogre-wasm` added `PbrRenderer::from_offscreen_canvas` and `WasmOgreEngine::create_with_offscreen_canvas`. `@ogre-wm/sdk` gained [ogre-worker-host.ts](packages/sdk/src/worker/ogre-worker-host.ts) (`attachOgreWorkerHost`).
* [verify-web-e2e.py](scripts/verify-web-e2e.py) covers AABB overlays, OGRE particles, animation cross-fades and canvas picking. [sync-version.sh](scripts/sync-version.sh) standardized Rust, npm and Android versions at `0.7.0`.

## v0.6.0 (2026-12-23)

### Independent GPU skinning with dynamic offsets
* In [pipeline.rs](crates/ogre-render/src/pipeline.rs) the `u_skin` binding now holds multiple skeleton palettes, doubling capacity from `INITIAL_SKIN_CAPACITY = 8`. Slot `0` stores the identity matrix for unskinned objects. Slots `1..N` use `update_skin_palette(slot, matrices)` for independent character deformation.
* Extended `ogre-core` (`Entity::skin_index` and `SceneManager::set_entity_skin`) and `ogre-render` (`InstancedBatch` batches by `(material_id, mesh_id, skin_index, cast_shadows)`). Added an offscreen Metal pixel test for two independently posed skeletons (`gpu_v06_multi_skeleton_independent_deformation`).

### Native texture decoding and PBR clearcoat
* [gltf_loader.rs](crates/ogre-assets/src/gltf_loader.rs) enabled `extensions` on `gltf` to read `KHR_materials_clearcoat` (`clearcoatFactor` and `clearcoatRoughnessFactor`) and preserve node `skin_index`.
* `ogre-wasm`, `@ogre-wm/sdk` (`SceneManager::loadGltfWithTextures`) and `ogre-mobile` (C, JNI, Swift and Kotlin) replace embedded glTF image placeholders with natively decoded data (`replace_texture_rgba`), keeping WASM small.

### Shadow quality and controls
* `SceneManager::set_entity_cast_shadows` and `InstancedBatch::cast_shadows` skip non-casting geometry such as receiving planes in the first shadow pass.
* [pbr.wgsl](crates/ogre-render/src/shaders/pbr.wgsl) updated `sample_csm_shadow_pcf` to blend 15% of the cascade boundary, smoothing transitions.

## v0.5.0 (2026-12-22)

### Classic OGRE formats
* [ogre_skeleton.rs](crates/ogre-assets/src/ogre_skeleton.rs) parses OGRE `.skeleton.xml` and binary `.skeleton` and reconstructs inverse bind matrices.
* [ogre_particle.rs](crates/ogre-assets/src/ogre_particle.rs) parses `.particle` scripts and simulates particles in contiguous arrays. `RenderQueue::push_extra_instances` renders them in one instanced draw.
* [ogre_compositor.rs](crates/ogre-assets/src/ogre_compositor.rs) interprets `.compositor` scripts and applies them to `CompositorConfig`.

### Debug drawing, physics, workers and WebXR
* [debug.wgsl](crates/ogre-render/src/shaders/debug.wgsl) and [debug_draw.rs](crates/ogre-render/src/debug_draw.rs) added a depth-tested world-space `LineList` pipeline for bounding boxes and light direction indicators.
* [physics.rs](crates/ogre-core/src/physics.rs) added the `PhysicsWorld` trait with a `physics` feature flag and a built-in `SimplePhysicsWorld` rigid-body solver with no external dependencies.
* `@ogre-wm/sdk` (`0.5.0`) added the `OffscreenCanvas` worker client ([ogre-worker.ts](packages/sdk/src/worker/ogre-worker.ts)) and WebXR viewport controls ([webxr-session.ts](packages/sdk/src/xr/webxr-session.ts)).

## v0.4.0 (2026-12-22)

### Cascaded shadows and PBR rendering
* Directional shadows use three cascades in a `1536 x 512` `Depth32Float` atlas. One `RenderPass` uses dynamic `ShadowCascadeUniform` offsets and `set_viewport`. [pbr.wgsl](crates/ogre-render/src/shaders/pbr.wgsl) selects a cascade by view depth, applies 3×3 PCF and smooths spot light cone attenuation.
* Added inverse-transpose normals for nonuniform scaling (`cofactor_mat3`), clearcoat specular layers, dedicated double-sided rendering with back-face normal reversal (`@builtin(front_facing)`), and glTF and procedural morph targets (`MeshData::evaluate_morphed`). Offscreen Metal pixel tests passed.

### Resource cleanup and automatic LOD
* [pipeline.rs](crates/ogre-render/src/pipeline.rs) added `unload_mesh`, `unload_texture`, `gc_unused_resources` and `GpuResourceStats` for GPU memory monitoring.
* `ogre-core` added `LodLevel` and `SceneManager::set_entity_lods` to select meshes by distance during visibility extraction.
* [build-wasm.sh](scripts/build-wasm.sh) removes the nested `.gitignore` generated by `wasm-pack` so `npm pack` includes both WASM packages.

## v0.3.0 (2026-12-22)

### Mobile HUDs and a multi-ABI `.aar`
* On iOS, [OgreMetalView.swift](apps/mobile-shell/ios/OgreMetalView.swift) and [OgreDemoApp.swift](apps/mobile-shell/ios/OgreDemoApp/OgreDemoApp.swift) added live FPS and draw counts, tap picking (`UITapGestureRecognizer`), HDR environment controls and animation cross-fades.
* Android gained a reusable `:ogre-sdk` library (`com.android.library`). [build-android.sh](scripts/build-android.sh) builds `arm64-v8a` with 16 KB page alignment and `armeabi-v7a`. Run `./gradlew :ogre-sdk:assembleRelease` for a multi-ABI `.aar`. [MainActivity.kt](apps/mobile-shell/android/app/src/main/java/org/ogrewm/mobile/MainActivity.kt) added the interactive HUD.

### Framework adapters and package dry run
* `@ogre-wm/sdk` added React (`mountOgreForReact`) and Vue 3 (`mountOgreForVue` and `createOgreVueDirective`) adapters without extra runtime dependencies. Updated `files` and `exports` and verified with `npm pack --dry-run`.

## v0.2.0 (2026-12-22)

### GPU skinning and animation
* Extended `Vertex` to 56 bytes with `JOINTS_0` `Uint16x4` and `WEIGHTS_0` `Float32x4`. [gltf_loader.rs](crates/ogre-assets/src/gltf_loader.rs) extracts and normalizes glTF weights.
* Added `AnimationPlayer` with looping, playback speed and cross-fades, plus a procedural three-joint fixture (`MeshData::skinned_beam` and `Skeleton::procedural_wave_rig`).
* [pbr.wgsl](crates/ogre-render/src/shaders/pbr.wgsl) and [shadow.wgsl](crates/ogre-render/src/shaders/shadow.wgsl) share a WebGL 2 compatible 64-joint `SkinUniform` (4096 bytes). Animated characters and shadows deform together. Offscreen Metal pixel tests passed.

### Split-sum IBL and hardware-compressed KTX2 textures
* [ibl.rs](crates/ogre-render/src/ibl.rs) added a standalone Radiance `.hdr` parser, five roughness-prefiltered mip levels and a 64×64 GGX BRDF lookup table, replacing the procedural hemisphere approximation.
* [texture.rs](crates/ogre-assets/src/texture.rs) and `GpuTexture::from_texture_data` parse KTX2 level indices and upload BC7, ETC2 and ASTC blocks directly, with fallback based on device capabilities.

### 3D picking and mobile APIs
* `ogre-core` added `Ray`, `Camera::screen_point_to_ray` and `SceneManager::pick_entity_at_screen` for ray intersections with bounding boxes.
* `ogre-mobile` aligned C, JNI, Swift and Kotlin with `ogre_mobile_set_environment`, `ogre_mobile_load_hdr_environment`, `ogre_mobile_load_ktx2_texture`, `ogre_mobile_play_animation`, `ogre_mobile_pick_screen_point` and full glTF node instantiation.
* Updated `@ogre-wm/sdk` and the playground with cross-fades, `.hdr` uploads and click picking. WebGPU WASM used 227.9 KB gzip, below the 400 KB limit.

## v0.1.0 (2026-12-22)

### Core and rendering
* `ogre-core` introduced 64-bit generational handles, `TransformStorage` arrays, six-plane culling (`Frustum` and `Aabb`) and OGRE-style `SceneManager`, `Camera`, `Light` and `Entity`.
* `ogre-render` introduced a shared `wgpu` pipeline with 3×3 PCF directional shadows, GPU instancing, Cook–Torrance GGX shading, albedo, normal, ORM and emissive maps, three HDR presets, back-to-front transparency and bloom, FXAA and ACES postprocessing.
* Added headless GPU pixel regression tests (`render_offscreen_rgba`).

### Asset pipeline
* `ogre-assets` added glTF 2.0 scenes and skinning without software codecs, KTX2 header parsing and OGRE `.material`, `.mesh.xml`, binary `.mesh` and DotScene `.scene` importers.

### Web and mobile
* Built `wasm-webgpu` (201.7 KB gzip) and `wasm-webgl` (743.7 KB gzip) and introduced `@ogre-wm/sdk` with `OrbitCameraController` and `createImageBitmap` uploads.
* Added `ogre-mobile` (iOS Metal C ABI, Android JNI `ANativeWindow` and `SurfaceLifecycleState`), the Swift package (`Package.swift`) and sample apps for iOS and Android.
* Introduced the web playground, scene inspector, GitHub Actions for CI, releases and Pages, and a benchmark report.
