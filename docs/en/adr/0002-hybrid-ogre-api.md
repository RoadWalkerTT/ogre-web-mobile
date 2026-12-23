# ADR-0002: Separate the classic OGRE scene-graph API from the internal DOD PBR pipeline

[繁體中文](../../adr/0002-hybrid-ogre-api.md) · **English** · [Documentation](../README.md)

## Status

Accepted

## Context and problem

The object-oriented scene graph of classic OGRE 1.x (`SceneManager`, `SceneNode`, `Entity`, `Camera`) is intuitive and accessible, but scattered heap allocation performs poorly for modern multi-core CPUs and batched rendering. Ogre-Next's DOD and HLMS design is performant but introduces a steeper API learning curve and incompatibility with older assets.

## Decision

Use a hybrid architecture that decouples the public interface from internal storage:

1. **Public layer (`@ogre-wm/sdk` and `SceneManager` façade):** preserve classic OGRE names and hierarchical operation semantics to reduce the learning cost for OGRE and web 3D developers.
2. **Internal core (`ogre-core` / `ogre-render`):** use 64-bit generational handles (`index + generation`) instead of raw object pointers. Store transform data in contiguous structure-of-arrays (SoA), batch-update world matrices each frame and pass them to the PBR pipeline.
3. **Assets (`ogre-assets`):** glTF 2.0 is the standard workflow; a built-in text parser maps classic `.material` Blinn-Phong values into PBR parameters.

## Consequences and trade-offs

### Benefits

1. TypeScript developers retain familiar object operations while benefiting from batched DOD updates and protection against dangling raw pointers.
2. A neutral `PbrMaterial` intermediate representation lets us expand `.mesh`/`.scene` parser support without changing renderer code.

### Costs and risks

1. Translating Blinn-Phong `.material` values into PBR is a visual approximation, not a guarantee of pixel-identical results to the legacy fixed pipeline.
