# Contributing to OgreWM

**English** · [繁體中文](CONTRIBUTING.md) · [简体中文](CONTRIBUTING.zh-Hans.md)　|　[Documentation](docs/README.en.md)

## Development principles

1. **Keep engine logic in Rust.** Implement scene updates, culling, asset parsing and render sorting in `crates/`. TypeScript and mobile wrappers handle the platform lifecycle, input and developer APIs.
2. **Document `unsafe` blocks.** Explain the invariants of each FFI or native window pointer operation in `ogre-mobile` with a `// SAFETY:` comment on the `unsafe` block.
3. **Describe platform support.** Document how new rendering features work on WebGPU, WebGL 2, Metal and Vulkan, including fallback behavior.
4. **Record architectural decisions.** Add an ADR to `docs/adr/` for changes to data layout, cross-language protocols or breaking public API changes.

---

## Pull requests

1. Create a branch from `main` named `feat/<topic>`, `fix/<topic>` or `docs/<topic>`.
2. Run the checks for both toolchains.
   * Rust · `cargo fmt --check`, `cargo clippy --workspace --all-targets` and `cargo test --workspace`
   * TypeScript · `npm run typecheck` and `npm run test:ts`
3. Open a pull request explaining the motivation, how you tested the change and which platforms it affects.

## Translating documentation

Keep each translation beside its source. The unsuffixed page keeps its original language. The SDK guide and security policy start in English. Other pages start in Traditional Chinese. Use `.en.md`, `.zh-Hant.md` or `.zh-Hans.md` for the other editions. Link to the same topic in the language bar and to the matching edition of the documentation index. When editing examples, keep commands, API names, numeric limits and release versions consistent across all three editions.

## Regression properties

From the repository root, use Rust with `wasm32-unknown-unknown`, `wasm-pack`, a headless wgpu adapter, Node.js 24 and Python 3.

```sh
npm ci
npx playwright install chromium
npm run test:properties
```

| Fix history | Invariant | Test location |
|---|---|---|
| 1.0.1–1.0.3 | Classic mesh, rig, KTX2 and HDR readers check bounds, cycles, truncation and decoded size. | `ogre-assets` + `ogre-render` → `src/properties.rs` |
| 0.9–1.2 | glTF preserves parents, UV sets, topology, skin indices and color space. Failed loads release only their own reservations. | `ogre-{assets,wasm,mobile}` + `gltf.properties.test.ts` |
| 0.7–1.0.6 | Backend fallback, worker retries and interrupted adapter mounts leave one owner and one render loop. | `{lifecycle,worker,xr}.properties.test.ts` |
| 1.0.3–1.1 | A failed batch changes nothing. Picking uses current handles and preserves Unicode across both WASM builds. | `ogre-core` + `scene.properties.test.ts` |
| 1.1 | Every turn counts. Reparenting, appearance edits, equipment and GPU fences preserve actor identity and draw order. | `procedural/{motion,state}.properties.test.ts` |
| 1.1–1.3 | Cache hits match direct pixels. Changed geometry, tints, lights and poses invalidate stale data. | `procedural/renderer.test.ts` + `scripts/verify-packed-web.mjs` |
| 1.3 | Raycasts ignore untracked ground. Parent-relative updates preserve local scale. | `ogre-physics-rapier/src/properties.rs` |
| Vulkan | Vulkan retries a timeout at most once. A lost frame cannot commit an adaptive trial. | `pipeline/{scheduler,vulkan}.rs` + `timing.properties.test.ts` |
| SDK / CI | The two WASM packages and all public exports must be present. Repeating a version sync is idempotent. | `scripts/test_{web_sdk_archive,privacy_gates}.py` |

Use `PROPTEST_RNG_SEED` for Rust, `FC_SEED` and `FC_RUNS` for SDK cases, and `OGRE_GPU_CASES` per Chromium backend. To replay a minimized SDK failure after the build, set `FC_SEED` and `FC_PATH` from the failure and run just that named property. Keep a minimal synthetic reproducer when adding a fix. Browser lifecycle doubles and generated scheduler traces do not measure device timing.

```sh
FC_SEED=42 FC_PATH=0 node --test --test-name-pattern='per-instance linear tints' packages/sdk/dist/procedural/renderer.test.js
```

## Release approval

Keep the repository variable `OGREWM_RELEASE_APPROVAL` unset during a release hold. For an explicitly approved release only, set it to `vX.Y.Z@<full commit SHA>` for the reviewed tag and commit. Clear it after the run. Never move an existing tag or restore a withdrawn download.

The [release workflow](.github/workflows/release.yml) checks the tag again before each publish. It verifies the four GitHub downloads against the approved manifest before publishing to registries, then downloads each published package for comparison. A mismatch stops the affected job. It cannot undo an earlier upload. Investigate privately before retrying.
