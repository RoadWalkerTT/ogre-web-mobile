# OgreWM roadmap and delivery record

**English** · [繁體中文](ROADMAP.md) · [简体中文](ROADMAP.zh-Hans.md)　|　[Documentation](README.en.md)

This document tracks the Rust `wgpu` core and TypeScript SDK from the initial architecture through v1.0, subsequent releases and planned work.

## Next browser work for animated characters and large maps

The local SDK selects a WebGPU submission policy using draw counts and command stability. Actors sharing geometry can share a skinning dispatch while keeping independent poses. Joint uploads skip trailing padding. Use `root.frameBudget.startProfiling()` to record host stages. Measure GPU timestamps separately.

WebGPU can compact up to 32 consecutive eligible rigid opaque draws of at least 128 instances each, totalling 2,048–16,384 instances with verified unit bounds. Sparse updates reprocess the touched draw ranges. Camera changes recheck the whole stream. Shadows and picking keep the original data. Other workloads remain on the normal path. Check two verified packages with `node scripts/verify-packed-web.mjs --indirect "$PREVIOUS" "$CURRENT"`.

For scenes driven by a slower simulation clock, enable `root.setSceneReuse(true)` on the web or `renderer.set_scene_reuse(true)` in Rust. An exact repeat can retain the resolved HDR scene and bloom. Every frame still composites and presents. Track `lastSceneReused()` separately from draw counts. A moving-camera or animated test must include full redraws. Run `node scripts/verify-packed-web.mjs "$CURRENT"` on the built archive to exercise changes in transforms, camera, materials, clear colour, compositor, dimensions and visibility.

Shared skinned meshes retain the order and values of all nonzero joint influences. Adjacent compute workgroups read the same source block across actors. WebGPU uses 32 vertices per block if the dispatch limit permits it. Metal uses 64 by default. Enable `ogre-render/metal-crowd-32` to try 32 on Metal with the same fallback to 64. For rigid applications, the optional Cargo feature `ogre-render/native-paint` enables the web renderer's existing colour batching on Metal and Vulkan. Only contiguous opaque instances with matching mesh, shadow policy, textures and other material bytes can merge. Compare native draw counts, image readbacks, display intervals and GPU completion time separately. Keep the same render-target precision, anti-aliasing and post effects when measuring a change.

WebGL 2 selects smaller vertex layouts in fully rigid scenes. Depth needs only the position and transform. Opaque and painted draws keep normals, UVs, colours and the transform. Skinning, explicit tangents and displacement weights keep the full layout. Range updates through aliases invalidate the classification.

The optional `native-shadow-batch` feature checks immutable, unskinned mesh streams for exact byte equality before sharing buffers. Staging is capped at 8 MiB and 2,048 entries. The depth pass groups only matching geometry with the same cascade mask and retains all main-pass rows. With `native-paint` enabled, the paint path keeps ownership of draw ranges. Test these options independently. On the local 14-actor sample the extra depth grouping showed mixed results across simulators, so it stays off by default.

When the stream adapter finishes binding morph targets, WebGPU can create a second index buffer for large, prepared shadow casters. Native Metal and Vulkan builds can opt in with `ogre-render/depth-locality`. This pass groups neighbouring triangles only if the estimated number of vertex fetches per 64 triangles falls by at least 5% across the mesh. It retains winding, duplicates, all vertex IDs and the original colour draw order. The estimate does not predict FPS. Each qualifying shared topology uses one additional 32-bit index per corner. Measure allocation size, loading time, GPU shadow time and end-to-end frame intervals before adopting it on a device.

For Vulkan profiles, use the stage sample counts alongside the time values. Some emulators assign the same timestamp to both boundaries of a compute pass. On supported Android adapters, encoder-level timestamps span that work without introducing an extra pass or CPU wait. Unavailable or identical readings cannot establish that the work was free.

### Measuring CPU, index storage and queue latency

* Moving objects that cross the camera boundary can refresh the visible set without testing every stationary object again. Changes to the camera or scene structure still require a fresh query. The optional scalar transform bridge avoids returning an array for every successful component write.
* Web builds use `ogre-render/compact-indices`. Native clients can enable it separately. Eligible meshes use 16-bit indices without reordering triangles. Compute streams, meshes with more than 65,535 vertices and invalid indices keep the original 32-bit representation. At load time, compare `resources().indexBytes` with `equivalentIndexBytes32`, or call `PbrRenderer::index_buffer_stats()`. Both count shared allocations once and include alignment in the physical size.
* For rigid meshes with at most 192 vertices and 192 indices, the renderer can share shadow vertices at UV or normal seams. It compares position, joints, weights and morph data bit for bit. At least 25% fewer distinct indices must be referenced. The colour indices and triangle order stay intact. The extra depth buffer uses the same index width and is shared by instances. Editing a shared vertex stream discards its derived indices and recorded draws. Run `node scripts/verify-packed-web.mjs --casters "$ARCHIVE"` to compare direct and recorded bindings for a cube. Enable `ogre-render/native-caster-seams` only for native experiments. It implies native paint. The Vulkan simulator was slower with this path.
* After creating a native capture target, call `set_capture_latency(n)` to cap outstanding submissions. Zero leaves scheduling to the driver. Limits from 1 to 64 can block the render thread. Resizing or replacing the target resets the limit. Record the final wait as part of total time. Measure display pacing separately.

| Priority | Next experiment | Acceptance check |
| --- | --- | --- |
| P0 | Replay one minute of building, saves and camera motion with fixed simulation steps. Match host and GPU records by frame. | Compare each save, income and queues. Report P95 and P99 by stage and intervals over 25 and 50 ms. |
| P0 | Compare the four submission policies and postprocessing costs across GPUs. | Hold resolution, samples, lighting and shadows constant. Alternate order and report valid timestamp counts and latency for the main pass and postprocessing. |
| P1 | Remove internal padding between joint slots and track actual uploads. | Check poses, markings, reflections, shadows and long frames with 14 independent rigs on both backends. |
| P1 | Measure multi-mesh culling cost at different visibility ratios. | Verify frames and picks during camera motion and sparse edits. Identify when direct draws are faster. |
| P1 | Validate snapshot import and incremental changes on multi-level parks. | Preserve tile coordinates and object IDs across edits and verify curved rails, slopes, water and paths against authorised source maps. |

---

## 1. Milestones

| Milestone | Scope | Status |
| :--- | :--- | :--- |
| **Milestone 0** | Monorepo, architecture decisions, data-oriented scene graph and CI | Complete |
| **Milestone 1** | Browser GPU rendering, two WASM builds (209.2 KB gzip for WebGPU) and orbit camera | Complete |
| **Milestone 2** | Cook–Torrance GGX PBR, textures, KTX2, shadows, glTF hierarchy and skinning, OGRE `.material`, `.mesh.xml` and `.scene` | Complete |
| **Milestone 3** | Mobile surface lifecycle, Swift and Kotlin SDKs, SPM `Package.swift`, iOS XCFramework and Android `.so` cross-compilation | Complete |
| **Milestone 4** | ACES, bloom, FXAA, GPU instancing, playground, inspector, release CI and benchmarks | Complete locally (v0.1.0) |
| **Phase 2 (v0.2.0)** | GPU skinning, split-sum IBL, BRDF lookup table, compressed KTX2, picking and mobile API alignment | Complete locally |
| **v0.3.0** | Mobile HUDs, multi-ABI Android `.aar`, React and Vue adapters and a package dry run | Complete locally |
| **v0.4.0** | Cascaded shadows, clearcoat, double-sided materials, morphs, inverse-transpose normals, GPU cleanup and LOD | Complete locally |
| **v0.5.0** | OGRE `.skeleton`, `.particle` and `.compositor`, `OffscreenCanvas` workers, optional physics and debug overlays | Complete locally |
| **v0.6.0** | Multiple GPU skin palettes, native glTF texture decoding, `KHR_materials_clearcoat`, `cast_shadows` filtering and cascade blending | Complete locally |
| **v0.7.0** | Shared OGRE lexer, mobile v0.5/v0.6 APIs, debug HUD, `OffscreenCanvas` worker and version script | Complete locally |
| **v0.8.0** | Stress benchmarks, updated docs, `MIGRATION_FROM_OGRE.md` and checks on all three platforms | Complete locally |
| **v0.9.0** | glTF color spaces, mobile decoding, combined `.glb` and worker tests, CI and packaging fixes | Complete locally |
| **v1.0.0** | SemVer API freeze, release assets, project templates and public GitHub launch | Released |
| **v1.0.1** | Three review rounds covering parsers, WGSL, `NaN`, GPU cleanup, mobile memory, gestures and Node 24 CI | Released |
| **v1.0.2** | Remote SwiftPM `Package.swift`, XCFramework ZIP and SHA-256, Android `maven-publish`, npm README and installation guides | Released |
| **v1.0.3** | HDR and mesh budgets, glTF import and animation fixes, texture isolation, workers, mobile UI and threading, JSON picking and reproducible builds | Released |
| **v1.0.4** | Iterative traversal, allocation checks, device-first fallback, worker startup, `strictTextures`, mobile lifecycle and stable animation slots | Released |
| **v1.0.5** | React and Vue canvas recovery, sparse `SkinAnimationTable`, 64 joints, detached canvases, 256 MiB budget, strict texture checks, Lavapipe CI and exact-commit release checks | Released |
| **v1.0.6** | Metadata accounting, WASM resource slots and `import_id` rollback, canvas restoration, native decoding reservations, web image checks and coordinated releases | Released |
| **v1.1.0** | Procedural pipeline: `@ogre-wm/sdk/procedural`, `MeshRenderer`, `FramePacer`, WebGPU pre-skinning pose reuse, shifted lenses, `setNodeTransforms`, `seekAnimation` and `CharacterAppearance` | Complete |
| **v1.2.0** | HDRI skybox, multi-stage Dual Kawase bloom, optional 4× MSAA (WebGL 2 safe 1× fallback), spot-light perspective shadows, glTF `KHR_materials_unlit`, `KHR_texture_transform`, explicit `TANGENT` and feature-gated `ktx2-transcode` (Zstd) | Complete locally |
| **v1.3.0** | Cross-platform GPU `TIMESTAMP_QUERY` profiling (Web, iOS and Android), SSIM golden-image GPU regression tests, standalone `ogre-physics-rapier` plugin crate and React, Vue and Next.js starter templates | Complete locally |

> The team developed, finalized and tested `v0.1.0` through `v0.9.0` locally on all three platforms. At `v1.0.0` the public API was frozen, the project went live on GitHub and CI, Pages and Releases were enabled.

---

## 2. Early deliveries

### Milestone 1 · Web GPU rendering (complete)
1. `ogre-render` implemented `PbrRenderer` with `wgpu::Surface`, depth textures, `GpuMesh` and `GpuTexture` pools and aligned dynamic uniform buffers.
2. [build-wasm.sh](../scripts/build-wasm.sh) built two WASM packages. WebGPU used **209.2 KB gzip**, below the 400 KB budget. WebGL 2 loaded on demand.
3. `@ogre-wm/sdk` added automatic loading with `OgreRoot.create` and `OrbitCameraController` for dragging, wheel zoom and two-finger pinch gestures.

### Milestone 2 · PBR assets and OGRE compatibility (complete)
1. `ogre-assets` removed the default software codec dependency from `gltf`. It added KTX2 header parsing, procedural textures, glTF 2.0 hierarchies and skinned animation (`Skeleton` and `AnimationClip`).
2. `.material` gained `texture_unit`, `scene_blend`, `alpha_rejection` and `depth_write`. New parsers handled `.mesh.xml` and DotScene `.scene`.
3. `ogre-render` updated [pbr.wgsl](../crates/ogre-render/src/shaders/pbr.wgsl) with Cook–Torrance GGX shading, up to four lights, procedural hemisphere IBL, tangent-space normal maps and directional shadows with 3×3 PCF ([shadow.wgsl](../crates/ogre-render/src/shaders/shadow.wgsl)).

### Milestone 3 · Native mobile rendering (complete)
1. `ogre-mobile` implemented `SurfaceLifecycleState` (`Detached`, `Attached` and `Paused`) and `raw-window-handle` bindings for `UiKitWindowHandle` on iOS and `AndroidNdkWindowHandle` on Android. Tests ran 15 cycles of backgrounding, resuming, rotating and detaching.
2. Swift ([OgreMetalView.swift](../apps/mobile-shell/ios/OgreMetalView.swift)), the C header ([OgreMobile.h](../apps/mobile-shell/ios/include/OgreMobile.h)), SPM ([Package.swift](../Package.swift)) and Kotlin ([OgreSurfaceView.kt](../apps/mobile-shell/android/ogre-sdk/src/main/java/org/ogrewm/mobile/OgreSurfaceView.kt)) added gesture and lifecycle support.
3. Local builds produced `OgreMobile.xcframework` for arm64 devices and simulators, plus Android `arm64-v8a/libogre_mobile.so`.

### Milestone 4 · Rendering and release infrastructure (complete)
1. The declarative compositor ([compositor.rs](../crates/ogre-render/src/compositor.rs) and [postprocess.wgsl](../crates/ogre-render/src/shaders/postprocess.wgsl)) added offscreen HDR, bloom, FXAA and ACES filmic tone mapping.
2. GPU instancing (`VertexStepMode::Instance`) and frustum culling (`Frustum` and `Aabb`) brought CPU time to 0.987 ms per frame for 50,000 nodes.
3. The web playground and scene inspector shipped in [index.html](../apps/web-demo/index.html) and [main.ts](../apps/web-demo/src/main.ts).
4. [ci.yml](../.github/workflows/ci.yml) enforced size budgets, [release.yml](../.github/workflows/release.yml) automated tagged releases and [BENCHMARKS.md](BENCHMARKS.en.md) recorded benchmarks.

### Phase 2 · GPU skinning, split-sum IBL and picking (v0.2.0, complete)
1. The 64-joint pipeline used a 56-byte `Vertex` and a 4096-byte `SkinUniform`. `AnimationPlayer` supported cross-fading two clips. Offscreen Metal tests checked the resulting pixels.
2. A standalone Radiance `.hdr` parser, five prefiltered levels and a 64×64 GGX BRDF table ([ibl.rs](../crates/ogre-render/src/ibl.rs)) enabled HDR lighting. KTX2 level indices enabled BC7, ETC2 and ASTC uploads.
3. 3D picking (`Camera::screen_point_to_ray` and `SceneManager::pick_entity_at_screen`) brought web, iOS and Android APIs into alignment.

---

## 3. Development from v0.3.0 through v1.0.0

### v0.3.0 · Mobile HUDs, multi-ABI `.aar` and framework adapters (local validation)
1. The SwiftUI and Kotlin demos gained HDR presets, cross-fades, touch picking, FPS and draw counts.
2. Android packaging produced `.aar` with `arm64-v8a` and `armeabi-v7a` while preserving `16 KB` page alignment.
3. React and Vue examples demonstrated the adapters. A local `npm pack` check verified the package structure.

### v0.4.0 · Rendering quality and large scenes (local validation)
1. The scope included cascaded directional shadow maps and spot shadows.
2. Material work covered clearcoat, double-sided surfaces, morph targets and inverse-transpose normals for nonuniform scaling.
3. Resource work covered mesh, texture and material unloading, reference tracking, automatic LOD and an optional KTX2 BasisU and Zstd transcoder.

### v0.5.0 · OGRE formats, workers and debugging (local validation)
1. Added support for `.skeleton`, `.particle` and `.compositor`.
2. The web plan included `OffscreenCanvas` rendering in workers, a WebXR viewport API and an optional physics bridge behind a feature flag.
3. Debugging work covered wireframes, bounding boxes, skeleton visualization and GPU pass timing.

### v0.6.0 · Multiple skeletons, glTF textures and cascade blending (complete)
1. `u_skin` gained dynamic palette offsets (slots `1..N`). An offscreen Metal test verified two independent skeletons.
2. The glTF importer extracted `KHR_materials_clearcoat` and used native decoding to replace textures without bundling codecs in WASM (`loadGltfWithTextures` and `replace_texture_rgba`).
3. `set_entity_cast_shadows` let the renderer skip non-casters. Adjacent cascades blended over a 15% boundary.

### v0.7.0 · Shared lexer, mobile APIs and OffscreenCanvas (complete)
1. [ogre_lexer.rs](../crates/ogre-assets/src/ogre_lexer.rs) introduced a brace-aware streaming lexer for single-line and multiline `.material`, `.particle` and `.compositor` scripts.
2. The C ABI, JNI, Swift and Kotlin bindings gained debug drawing, OGRE compositor and particle support, GPU cleanup and mobile HUD `AABB` controls.
3. This release added `PbrRenderer::from_offscreen_canvas` and `attachOgreWorkerHost`, expanded Playwright tests and introduced [sync-version.sh](../scripts/sync-version.sh) for cross-language version updates.

### v0.8.0 · Stress tests, documentation and platform checks (complete)
1. [bench_v08_stress.rs](../crates/ogre-render/examples/bench_v08_stress.rs) measured LOD for 50,000 nodes, 16 skeletons, 10,000 particles, ray picking against 1,000 entities and the full offscreen Metal pipeline.
2. Added [MIGRATION_FROM_OGRE.md](MIGRATION_FROM_OGRE.en.md) and updated `README.md`, `docs/API.md`, `docs/ARCHITECTURE.md`, `docs/BENCHMARKS.md` and `CHANGELOG.md`.
3. Checks passed for Rust, both WASM packages, TypeScript, `npm pack`, WebGPU, WebGL 2, Metal on the iOS simulator and Vulkan on the Android emulator.

### v0.9.0 · Release candidate and packaging (complete)
1. Fixed glTF texture indices and sRGB versus linear classification. CoreGraphics on iOS and BitmapFactory on Android completed `loadGltfWithTextures` decoding.
2. Added browser upload tests for a `.glb` asset containing PNG data and clearcoat, plus `attachOgreWorkerHost` lifecycle tests.
3. CI and release fixes covered Lavapipe, the dual-ABI Android `.aar`, internal crate versions, warning-free `cargo doc` and a clean `npm pack` archive.

### v1.0.0 · Public API freeze and GitHub launch (complete)
1. Froze `ogre-core`, `ogre-assets`, `ogre-render`, `@ogre-wm/sdk` and the C, Swift and Kotlin APIs under SemVer 1.0.0. Added crates.io `readme`, `keywords` and `categories`, plus `SECURITY.md` and issue and pull request templates.
2. `release.yml` automated GitHub Releases with permanent `OgreMobile.xcframework.zip`, `ogre-sdk-release.aar` and `ogre-wm-sdk-1.0.0.tgz` assets.
3. Replaced absolute local documentation paths with relative links. The public launch followed automated checks and verification on three platforms.

---

## 4. Releases and plans after v1.0

### v1.0.1 · Reliability and safety review (complete)
1. Added parser guards against overflow, excessive allocations and skeleton cycles. Fixed WGSL uniformity and `safe_normalize`, GPU resource reclamation, iOS `DisplayLinkProxy` and Android multi-touch and straight alpha handling.
2. Workflows moved to native Node 24 actions and `wasm-pack v0.15.2`, clearing Node 20 warnings. `CI`, `Pages` and `Release` passed.

### v1.0.2 · Package distribution (complete)
1. [package-ios-xcframework.sh](../scripts/package-ios-xcframework.sh) corrected the layout of `OgreMobile.xcframework.zip` by putting `OgreMobile.xcframework/Info.plist` at the archive root. [Package.swift](../Package.swift) switched to remote `.binaryTarget(url:checksum:)` and passed `swift package resolve`.
2. Android `:ogre-sdk` added `maven-publish` with `sourcesJar`, an MIT POM and automated GitHub Packages publication. `@ogre-wm/sdk` gained its own [packages/sdk/README.md](../packages/sdk/README.md).
3. Dry runs verified `ogre-core`, `ogre-assets` and `ogre-render` for crates.io. `README.md` added CI, Pages and release badges and installation instructions for four targets.

### v1.0.3 · Import correctness, workers and reproducible builds (complete)
1. The team addressed 13 review findings and aligned iOS threading. Changes included a 64 MiB HDR limit, scanline validation before allocation, shared mesh vertex compaction, parent-first glTF scenes, independent skeletons, `STEP` interpolation, separate default materials, `TriangleStrip` and `TriangleFan` expansion, isolated concurrent texture batches and disposal checks.
2. Fixed worker `auto` fallback and lifecycle tracking. `OgreRoot` reported the active backend and startup errors. Picking used JSON and the playground supported 320, 390 and 430 px layouts.
3. Tracked `Cargo.lock`, used `--locked` and `npm ci`, pinned GitHub Actions and Rust `1.100.1`, verified `wasm-pack` with SHA-256 and made `release.yml` block publication on checksum mismatches.

### v1.0.4 · Import validation and multi-skeleton behavior (complete)
1. Iterative traversal replaced recursion for glTF, scene transforms and skeletons. Accessors, sparse data, index expansion and image dimensions are checked before allocation or decoding.
2. WebGPU device requests precede surface creation. Window and worker paths can use a fresh canvas for `auto` fallback to WebGL 2. Strict `webgpu` mode keeps the requested backend.
3. Worker startup became transactional. `strictTextures` gained explicit failure behavior. Android added `engineGeneration` checks, iOS reported cancellation and multi-skeleton animations gained stable slots and `playSkeletonAnimation`.

### v1.0.5 · Canvas recovery, sparse animation, resource limits and CI (complete)
1. React and Vue adapters rebind events and sizing after canvas replacement. Added `onCanvasReplaced`, `session.canvas` and DOM restoration on unmount. An untouched canvas, even if detached, can be reused for WebGL 2.
2. A sparse `SkinAnimationTable` avoids quadratic 256 × 256 growth. Imports enforce the 64-joint palette, weighted indices, a 256 MiB resident budget, image header checks and `strictTextures` subtree rollback.
3. CI reports the actual `wgpu::AdapterInfo`. `OGRE_REQUIRE_GPU_TESTS=1` prevents silent GPU test skips. Lavapipe runs serially and `release.yml` checks Rust, Lavapipe and Metal against the release commit.

### v1.0.6 · Resource rollback, canvas restoration and coordinated releases (complete)
1. Added `load_gltf_from_slice_with_budget` and metadata accounting. WASM tracks `GltfImportRecord`, vacant slots and trailing storage. Strict failures, imports with no root nodes and ancestor deletion now free unshared CPU and GPU data and skeletons and adjust byte counts.
2. `OgreRoot.create` restores the original canvas after both backends fail. `WeakSet` tracks canvases already bound to WebGPU. React and Vue restore refs and clean up after `onReady` or `onCanvasReplaced` throws or `dispose()` interrupts setup.
3. Native decoders reserve memory under a lock. The web loader rejects unknown formats by default. The separate `macos-ios.yml` workflow reduces competition for Mac runners. `release.yml` waits for every platform check before publishing.

### v1.1.0 · Procedural rendering, `MeshRenderer` and WebGPU pacing (complete)
1. Added `@ogre-wm/sdk/procedural`, layered animations, damped springs, `TwoBoneIK`, `ParadeRing`, streaming `MeshRenderer` exports in both WASM builds and WebGPU `FramePacer`.
2. Added WebGPU compute pre-skinning pose reuse, `ShiftedPerspective` lenses, batched `setNodeTransforms`, animation replay (`seekAnimation` and `getSkinMatrices`) and `CharacterAppearance` region overlays.

### v1.2.0 · Rendering quality and asset extensions (complete)
1. Added an HDRI skybox pass ([skybox.wgsl](../crates/ogre-render/src/shaders/skybox.wgsl)) reusing the split-sum prefiltered IBL map, multi-stage Dual Kawase bloom ([bloom.wgsl](../crates/ogre-render/src/shaders/bloom.wgsl)) and runtime-toggleable 4× MSAA with automatic 1× + FXAA fallback on WebGL 2.
2. Expanded the shadow atlas to 4 tiles for perspective spot-light shadows; added glTF `KHR_materials_unlit`, per-slot `KHR_texture_transform`, 13-bit octahedral packed explicit vertex `TANGENT` and optional `ktx2-transcode` (pure-Rust `ruzstd` with a 64 MiB streaming limit).

### v1.3.0 · Profiling, SSIM regression and ecosystem plugins (complete)
1. Enabled `wgpu::Features::TIMESTAMP_QUERY` across WebGPU, Metal and Vulkan, exposing pass timings and resident asset statistics across the Web Playground HUD, `@ogre-wm/sdk`, C-ABI, JNI, Swift and Kotlin.
2. Added 8×8 windowed SSIM golden-image GPU regression testing in `headless.rs`, the standalone pure-Rust [crates/ogre-physics-rapier](../crates/ogre-physics-rapier/src/lib.rs) plugin crate and minimal starter templates in [examples/react-starter](../examples/react-starter/README.md), [examples/vue-starter](../examples/vue-starter/README.md) and [examples/nextjs-starter](../examples/nextjs-starter/README.md).
