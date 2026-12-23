# OgreWM roadmap and delivery milestones

[繁體中文](../ROADMAP.md) · **English** · [Documentation](README.md)

This document records the project's historical milestones, deliverables and planned work. Completed milestones are historical project records, not claims that every past feature has been re-verified on today's devices. See [release history](../../CHANGELOG.en.md) for version-by-version notes.

## Milestone summary

| Milestone | Scope | Status |
| :--- | :--- | :--- |
| 0 | Monorepo, ADRs, initial DOD scene graph and CI | Completed |
| 1 | Web GPU rendering loop, dual WASM bundles (209.2 KB historical gzip), orbit camera | Completed |
| 2 | Cook-Torrance GGX PBR, textures/KTX2, shadows, glTF hierarchy/skinning, OGRE material/mesh/scene | Completed |
| 3 | Native surface lifecycle, Swift/Kotlin SDK, SPM, XCFramework, Android SO cross-build | Completed |
| 4 (v0.1.0) | ACES/Bloom/FXAA compositor, GPU instancing, playground/inspector, release CI, benchmarks | Completed |
| Phase 2 (v0.2.0) | GPU skinning, split-sum HDRI IBL/BRDF LUT, KTX2 hardware compression, ray picking and mobile API | Completed |
| v0.3.0 | Mobile HUD, multi-ABI AAR, React/Vue helpers and npm package rehearsal | Completed |
| v0.4.0 | CSM, clearcoat/double-sided/morph/inverse-transpose PBR, GPU GC and LOD | Completed |
| v0.5.0 | OGRE skeleton/particle/compositor, OffscreenCanvas worker, physics abstraction and debug overlays | Completed |
| v0.6.0 | Dynamic multi-skeleton palette, glTF native image decoding/clearcoat, cast-shadow filtering and cascade blending | Completed |
| v0.7.0 | Unified OGRE lexer, mobile APIs/HUD, OffscreenCanvas render engine, version synchronization | Completed |
| v0.8.0 | Combined stress tests, docs/migration, cross-platform checks | Completed |
| v0.9.0 | glTF color-space/texture bridge, complex GLB/Worker E2E, packaging hardening | Completed |
| v1.0.0 | Stable public API, cross-platform release assets, public open-source distribution | Released |
| v1.0.1 | Asset parsing, shader uniformity/NaN, GPU GC, native lifecycle/gestures, Node 24 CI hardening | Released |
| v1.0.2 | Remote SwiftPM checksum, Android Maven, SDK README, four-platform installation guide | Released |
| v1.0.3 | HDR and mesh limits, glTF graph/skin/material/topology, parallel texture batches, Worker fallback, mobile layout, JSON picking, native threading, locked release inputs | Released |
| v1.0.4 | Iterative import/graph/skeleton traversal, pre-allocation budgets, fresh canvas fallback, transactional worker init, strict texture errors, native generation, skeleton slots | Released |
| v1.0.5 | Adapter canvas binding, sparse animation table/64-joint limits, untouched canvas reuse, 256 MiB resident budget, fail-closed image headers, strict rollback and exact-SHA release | Released |
| v1.0.6 | Combined parser/metadata budget, ownership-based rollback, tombstones, transactional canvas restore, native locked reservations, separate macOS CI, all-platform build/verify release gate | Released |
| v1.1.0 | Phase B: HDRI skybox, multi-stage Kawase bloom, optional MSAA 4x, spotlight shadows, glTF texture transform/unlit/tangents, optional BasisU | Planned |
| v1.2.0 | Phase C: GPU timestamp profiling, reference glTF/golden image CI, physics plugin and starter templates | Planned |

The initial project strategy was local development and cross-platform validation from v0.1.0 to v0.9.0, followed by public API freeze and CI/Pages/Release enablement in v1.0.0.

## Initial milestones

### M1: Web GPU rendering loop

- `PbrRenderer` with a `wgpu::Surface`, depth texture, `GpuMesh`/`GpuTexture` pools and aligned uniforms.
- [Dual WASM build](../../scripts/build-wasm.sh): slim WebGPU package historically 209.2 KB gzip (400 KB budget), WebGL 2 loaded on demand.
- `OgreRoot.create` backend selection and `OrbitCameraController` for dragging, wheel zoom and mobile pinch.

### M2: Modern materials and classic OGRE asset compatibility

- Removed default glTF image-decoder dependency; added KTX2 headers, procedural textures, scene hierarchy and skeletal animation (`Skeleton`/`AnimationClip`).
- `.material` directives `texture_unit`, `scene_blend`, `alpha_rejection`, `depth_write`; XML mesh and DotScene parsers.
- [PBR shader](../../crates/ogre-render/src/shaders/pbr.wgsl): Cook-Torrance GGX, up to four lights, procedural hemispheric IBL, normal maps and 3x3 PCF [directional shadows](../../crates/ogre-render/src/shaders/shadow.wgsl).

### M3/M4 and v0.1.0: Native platforms and public-facing playground

- Native iOS Metal C-ABI, Android JNI and native-window lifecycle (`SurfaceLifecycleState`); Swift and Kotlin wrappers, example apps and native packages.
- HDR offscreen rendering, post-processing, live Web playground, inspector and GPU instancing. Release workflows and [benchmark report](BENCHMARKS.md).

### Phase 2 / v0.2.0: Hardware skinning, split-sum IBL and ray picking

- 64-joint `SkinUniform` (4096 bytes), 56-byte vertex, two-clip animation cross-fade and Metal pixel regression.
- [IBL](../../crates/ogre-render/src/ibl.rs): dependency-free Radiance HDR parser, five prefiltered mip levels, 64x64 GGX BRDF LUT. KTX2 level index and BC7/ETC2/ASTC compressed uploads.
- `Camera::screen_point_to_ray` and `SceneManager::pick_entity_at_screen`, aligned Web/iOS/Android APIs.

## v0.3.0–v1.0.0 delivery

### v0.3.0: Mobile HUD, AAR and adapters

- iOS SwiftUI and Android Kotlin interactive controls: HDRI environment, animation cross-fade, picking, FPS/draw calls.
- Android `arm64-v8a`/`armeabi-v7a` AAR with 16 KB page alignment.
- Lightweight React/Vue mount helpers and local `npm pack` verification.

### v0.4.0: Rendering quality and scene management

- Directional CSM and spot-light attenuation; advanced PBR clearcoat, double-sided materials, morph targets and inverse-transpose normals.
- GPU mesh/texture/material lifetime management, distance LOD. Optional KTX2 BasisU/Zstd transcoding and additional spotlight shadow work are later roadmap items rather than complete features.

### v0.5.0: OGRE compatibility, workers and debugging

- Skeleton, particle and compositor script parsers.
- `OffscreenCanvas` + Worker client, WebXR viewport and feature-gated physics interface.
- Wireframe AABB/light gizmo debug overlays. GPU timestamp profiling remains planned.

### v0.6.0: Independent skeletons and glTF textures

- Dynamic-offset `u_skin` slots `1..N` with independent multi-skeleton deformation regression.
- Embedded glTF image decoding and replacement (`loadGltfWithTextures` / `replace_texture_rgba`), `KHR_materials_clearcoat`.
- Cast-shadow filtering and 15% smooth cascade transitions.

### v0.7.0: Unified lexer, aligned native APIs and real worker engine

- [Brace-aware lexer](../../crates/ogre-assets/src/ogre_lexer.rs) allows multiline and inline material, particle and compositor syntax.
- Native C ABI/JNI/Swift/Kotlin debug draw, compositor/particles, GPU GC and mobile HUD toggle.
- `PbrRenderer::from_offscreen_canvas`, `attachOgreWorkerHost`, expanded Playwright E2E, [version sync script](../../scripts/sync-version.sh).

### v0.8.0: Stress benchmarks, docs and platform checks

- [Stress benchmark](../../crates/ogre-render/examples/bench_v08_stress.rs): 50,000-node LOD, 16 skeletons, 10,000 particles, 1,000 entity ray picking and Metal offscreen pipeline.
- [Migration guide](MIGRATION_FROM_OGRE.md) and synchronized architecture/API/benchmark/release notes.
- Rust, dual WASM, TypeScript, npm pack, WebGPU/WebGL 2 E2E, iOS Simulator Metal, Android Emulator Vulkan checks recorded.

### v0.9.0: Release candidate hardening

- glTF embedded texture indexing, correct sRGB/linear material use, CoreGraphics/BitmapFactory decoding.
- Complex GLB with real embedded PNG and clearcoat; worker lifecycle/E2E coverage.
- Lavapipe CI, multi-ABI Android AAR, crate dependencies, rustdoc warnings and npm tarballs.

### v1.0.0: Stable public APIs and public release

- SemVer 1.0 APIs for Rust crates, SDK and C ABI/Swift/Kotlin; public security policy and issue/PR templates.
- GitHub Release assets for iOS XCFramework, Android AAR and web SDK tarball.
- Docs normalized to repository-relative links; see the security/privacy policy for avoiding identifying information in historical commits and packaged binaries.

## Post-v1.0 delivery

### v1.0.1: Security and rendering hardening

- Parser overflow/OOM/cyclic skeleton defenses; shader uniformity, `safe_normalize` and GPU resource GC fixes; `DisplayLinkProxy`, Android multi-touch and straight-alpha corrections.
- Node 24 Actions and `wasm-pack` v0.15.2, with successful CI/Pages/Release recorded.

### v1.0.2: Phase A package distribution

- [iOS packaging](../../scripts/package-ios-xcframework.sh) root layout and remote [SwiftPM binary target](../../Package.swift), verified checksum resolution.
- Android `maven-publish` with source JAR and MIT POM; [SDK README](../../packages/sdk/README.md).
- crates.io packaging rehearsals, release status badges and installation instructions for all platforms.

### v1.0.3: Security, glTF/worker correctness and reproducibility

- HDR 64 MiB budget and preflight scanlines, shared-vertex binary mesh compaction and aggregate limits; parent-first selected scene, isolated skins, `STEP`, independent default material, strip/fan expansion, texture queue isolation and disposal guard.
- Worker WebGL 2 fallback/lifecycle, honest real backend reporting, structured JSON picking, 320/390/430 px layouts and native single-owner locking.
- Commit Cargo.lock, use `--locked`/`npm ci`, pin Actions/Rust 1.100.1, verify wasm-pack SHA-256, fail closed on SwiftPM mismatch.

### v1.0.4: Iterative glTF and stable texture/animation contracts

- Iterative glTF/scene/skeleton traversal, pre-allocation/accessor/sparse/image budgets.
- Device requested before WebGPU surface creation; window and worker new-canvas fallback for `auto`, strict WebGPU unchanged.
- Transactional worker initialization and strict texture errors; native generation/abort checks; per-skeleton matched slots and `playSkeletonAnimation`.

### v1.0.5: Adapter lifecycle, sparse animations and resident budget

- Bind resize/picking to active canvas, restore default replacement when unmounting; reuse untouched pre-surface canvas.
- Sparse `SkinAnimationTable` avoids 256×256 growth, enforce 64 joints and weighted indices, 256 MiB resident budget, fail-closed image preflight and strict rollback.
- Actual GPU adapter logs, `OGRE_REQUIRE_GPU_TESTS=1`, serial Lavapipe CI and exact-SHA Metal release gate.

### v1.0.6: Ownership rollback, transactional canvas restore and release build gate

- `load_gltf_from_slice_with_budget`, metadata accounting, WASM `GltfImportRecord`, reusable tombstone slots, rollback of failed/zero-root imports and ancestor deletion, preserving non-shared resource accounting.
- Default canvas restore on both backend failures and tracking touched surfaces; React/Vue callback exceptions, mid-initialization disposal and ref updates.
- Native locked pre-decode reservation and fail-closed unknown web formats; separate macOS CI; build/verify required before publish jobs. Multi-registry publication is not an atomic transaction.

## Planned

### v1.1.0: Phase B rendering and asset standards

1. HDRI skybox sharing split-sum IBL, multi-level Kawase bloom, optional MSAA 4x (WebGL 2 fallback to 1x + FXAA).
2. Spotlight shadow projection, glTF `KHR_texture_transform`, `KHR_materials_unlit`, direct `TANGENT`, feature-gated KTX2 BasisU/Zstd transcoding.

### v1.2.0: Phase C GPU profiling, reference imagery and plugins

1. Optional `wgpu::Features::TIMESTAMP_QUERY` with Shadow/PBR/PostProcess timings and resident resource metrics in web/mobile inspector HUDs.
2. Khronos glTF examples and SSIM golden-image regression CI; separate `ogre-physics-rapier` plugin and framework starter templates.
