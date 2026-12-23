# OgreWM release history (English)

[繁體中文：完整變更紀錄](CHANGELOG.md) · **English**

English summaries of each historical version. The [complete changelog](CHANGELOG.md) retains the detailed source links and original release records. Descriptions are historical changes, not new guarantees of security, artifact provenance or device compatibility.

## Unreleased

- Validate glTF import ownership on asynchronous texture replacement to prevent updates to reused slots; invoke error callbacks after transaction cleanup.
- Add known-pattern privacy checks, build path remapping, deterministic XCFramework packaging and a shared release manifest/checksum gate.

- Added paired Traditional Chinese and English project documentation, locale indexes, translated developer guides, release history and reciprocal language links.

## v1.0.6 (2026-12-24)

- Combined parser/resident asset budgets with metadata, node and skeleton limits. Introduced import ownership records, stable import IDs, reusable tombstone slots and CPU/GPU rollback accounting for failed, empty-root and ancestor-deleted imports.
- Transactional WebGPU/WebGL 2 canvas fallback: restore original canvas when both attempts fail, track touched canvases, and handle React/Vue callbacks and mid-initialization disposal.
- Native locked decoded-texture reservation; browser unknown-format rejection by default, opt-in decoding and non-transactional native strict error semantics documented.
- Dedicated macOS CI and platform verification/package jobs before publication. Registry publication is still separate; this is a build gate, not a global atomic transaction.

## v1.0.5 (2026-12-23)

- React/Vue mount helpers bind interactions, resize and cleanup to the actual active canvas and restore default DOM replacements.
- Sparse `SkinAnimationTable`, 64-joint palette validation and nonzero-weight joint bounds.
- Engine-resident budgets (256 MiB), fail-closed image header checks, strict texture rollback and untouched canvas fallback.
- Required serial software-GPU CI and exact-SHA Rust/Metal release checks.

## v1.0.4 (2026-12-23)

- Iterative glTF graph, scene and skeleton processing; accessor/geometry/image pre-allocation checks. Added regression for a valid 8,192-level hierarchy.
- WebGPU adapter/device preparation before surface creation; fresh canvas fallback in `auto` window/worker paths; strict WebGPU never downgrades.
- Transactional Worker initialization; distinguish zero images from decode failure. Native engine generation/abort checks and per-skeleton animation slots.

## v1.0.3 (2026-12-23)

- HDR 64 MiB budget and allocation-free scanline preflight; OGRE binary mesh submesh/index/bytes limits and shared-vertex compaction.
- glTF parent-first hierarchy, isolated skins, `STEP`, independent default material, strip/fan triangulation, concurrent texture batch isolation/disposal guards.
- Worker backend fallback, lifecycle and real state reporting; structured JSON picking; responsive 320/390/430 px playground.
- Native threading contracts; locked Cargo/npm dependencies, pinned toolchain/actions, verified wasm-pack and fail-closed SwiftPM checksum.

## v1.0.2 (2026-12-23)

- Root-aligned iOS XCFramework ZIP and remote SwiftPM checksum-pinned binary target.
- Android multi-ABI Maven publication metadata/source JAR and GitHub Packages workflow.
- SDK npm README, package rehearsal, shared installation guides and badges.

## v1.0.1 (2026-12-23)

- Asset integer overflow/allocation guards; cyclic skeleton and XML attribute boundaries; stable glTF image slots, finite morph weights.
- Scene dirty propagation and camera guards; directional-light CSM slot, shader uniformity and safe normalization; GPU GC, compressed texture limits and HDR axis validation.
- Idempotent Web disposal, animation-loop/pinch/worker fixes; native surface/drop and panic guards, iOS weak display link, alpha and Android touch fixes; CI upgraded to Node 24 and wasm-pack 0.15.2.

## v1.0.0 (2026-12-23)

- Stable SemVer 1.0 public APIs for Rust, Web and native bridges.
- Cross-platform GitHub Release assets, open-source metadata, security policy and issue templates; normalized source documentation links. Public release and platform validation recorded.

## v0.9.0 (2026-12-23)

- Correct glTF image indexes, sRGB/linear color space and native image decoding on iOS/Android.
- Complex embedded-image GLB and OffscreenCanvas worker checks.
- CI/Release, Android AAR, crate dependencies, package metadata and npm tarball hardening.

## v0.8.0 (2026-12-23)

- Combined stress benchmarks: 50,000 nodes, 16 skeletons, 10,000 particles, 1,000 ray-picked entities and Metal offscreen pipeline.
- WGSL explicit shadow comparisons and E2E validation-error detection.
- Architecture/API/benchmark/migration/roadmap docs and version synchronization; browser, iOS simulator and Android emulator checks recorded.

## v0.7.0 (2026-12-23)

- Unified classic OGRE brace-aware script lexer; inline and multiline syntax.
- Native debug draw, particles/compositor and GPU GC, interactive AABB HUD.
- Actual OffscreenCanvas worker engine, E2E overlays/animation/picking, Rust/npm/Android version sync.

## v0.6.0 (2026-12-23)

- Independent dynamic-offset skin palettes, batch grouping by skin/shadow, multi-skeleton regression.
- Native embedded-image decoding and glTF clearcoat; shadow-cast filtering and 15% cascade boundary blending.

## v0.5.0 (2026-12-22)

- OGRE skeleton, particle and compositor parsers; DOD particle simulation.
- Debug `LineList`, AABB/light overlays and decoupled `PhysicsWorld`.
- OffscreenCanvas worker client and WebXR viewport control.

## v0.4.0 (2026-12-22)

- Three-cascade CSM atlas, PCF and spotlight cone attenuation.
- Clearcoat, double-sided PBR, inverse-transpose normals, morph targets and GPU regression.
- GPU resource GC/statistics, distance LOD, dual WASM npm packaging.

## v0.3.0 (2026-12-22)

- Mobile interactive HUD with picking, HDRI, animation cross-fade and live stats.
- Reusable Android `:ogre-sdk` multi-ABI AAR with 16 KB arm64 alignment.
- Dependency-free React and Vue integration helpers, npm package exports/rehearsal.

## v0.2.0 (2026-12-22)

- 64-joint GPU skinning, normalized weights, procedural rig and animation player/cross-fade; skinning and shadows.
- Radiance HDR parser, five prefiltered mip levels, 64x64 GGX BRDF LUT and KTX2 compressed block uploads.
- 3D ray picking, mobile API alignment and updated playground controls.

## v0.1.0 (2026-12-22)

- Generational handles, transform SoA, frustum culling and OGRE scene graph.
- wgpu PBR, directional shadows, instancing, transparent ordering, compositor and offscreen GPU pixel regression.
- glTF scene/skinning, KTX2 and classic OGRE material/mesh/DotScene parsers.
- Dual WASM SDK and orbit camera, Metal/Android native bridges/lifecycle, mobile examples, playground, inspector and CI.
