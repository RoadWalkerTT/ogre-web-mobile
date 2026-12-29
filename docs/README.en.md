# OgreWM documentation

**English** · [繁體中文](README.md) · [简体中文](README.zh-Hans.md)　|　[OgreWM](../README.en.md)

[Open the playground](https://roadwalkertt.github.io/ogre-web-mobile/) to explore the renderer, or [install OgreWM](../README.en.md) to build your own scene.

## Tutorials

| Guide | What you will build |
| --- | --- |
| [01 · Hello Cube](tutorials/01-hello-cube.en.md) | A canvas, an orbit camera and a rotating cube |
| [02 · glTF and PBR](tutorials/02-gltf-pbr-textures.en.md) | A textured model with image-based lighting and postprocessing |
| [03 · OGRE assets](tutorials/03-migrating-ogre-assets.en.md) | A scene from material scripts, meshes and DotScene files |
| [04 · React, Vue and mobile](tutorials/04-react-vue-mobile-hud.en.md) | A framework component and a multi-ABI Android library |
| [05 · v1.3.0 Rendering, GPU Profiling & Physics](tutorials/05-v130-rendering-profiling-physics.en.md) | Skybox, Kawase Bloom, MSAA 4x, GPU timestamps, Rapier physics and starter templates |

## Integration

- [TypeScript SDK](../packages/sdk/README.md) covers offline startup, procedural geometry, character animation, the 3D parade ring and GPU timing.
- [API reference](API.en.md) lists scene operations, native bindings, import limits and fallback behavior.
- [iOS and Android examples](../apps/mobile-shell/README.en.md) explain how to connect a native view.
- [OGRE migration](MIGRATION_FROM_OGRE.en.md) maps classes and asset formats to OgreWM.

## Engine and project

- [Architecture](ARCHITECTURE.en.md) · [Benchmarks](BENCHMARKS.en.md) · [Roadmap](ROADMAP.en.md) · [Changelog](../CHANGELOG.en.md)
- [Why Rust and wgpu](adr/0001-rust-wgpu-core.en.md) · [How the scene graph maps to the renderer](adr/0002-hybrid-ogre-api.en.md)
- [GPU layout for animated instances](adr/0003-animated-instances.en.md) · [Instance updates and shared mesh lifetimes](adr/0004-instance-updates.en.md)
- [Contributing](../CONTRIBUTING.en.md) · [Security policy](../SECURITY.md) · [MIT license](../LICENSE)
