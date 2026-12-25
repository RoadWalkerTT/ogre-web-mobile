# ADR 0002 · Separate the OGRE scene graph from the data-oriented PBR pipeline

**English** · [繁體中文](0002-hybrid-ogre-api.md) · [简体中文](0002-hybrid-ogre-api.zh-Hans.md)　|　[Documentation](../README.en.md)

## Status
Accepted

## Context
The OGRE 1.x scene graph (`SceneManager`, `SceneNode`, `Entity` and `Camera`) is easy to learn. Scattered heap allocations make it harder to process large batches on multicore systems. Ogre-Next improves throughput with data-oriented design and HLMS, but has a steeper learning curve and different asset requirements.

## Decision
Keep the public API independent of the internal storage layout.
1. **Public API.** `@ogre-wm/sdk` and the `SceneManager` facade keep the names and hierarchy operations familiar to OGRE and web developers.
2. **Engine.** `ogre-core` and `ogre-render` use 64-bit generational handles (`index + generation`). Contiguous arrays store transform components. Each frame, the engine updates world matrices in batches and passes the results to the PBR renderer.
3. **Assets.** `ogre-assets` uses glTF 2.0 as its standard format. The `.material` script parser converts legacy Blinn–Phong parameters to PBR materials.

## Consequences
### Benefits
1. TypeScript developers work with familiar objects. The core can batch updates and reject stale handles.
2. The shared `PbrMaterial` representation lets the `.mesh` and `.scene` importers evolve independently of the renderer.

### Costs and risks
1. Mapping legacy `.material` parameters to PBR gives an approximation. The resulting pixels can differ from the original fixed-function rendering.
