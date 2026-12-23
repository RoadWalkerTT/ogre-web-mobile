# @ogre-wm/sdk

Cross-platform OGRE-style 3D rendering SDK powered by a single Rust `wgpu` WebAssembly core (dual-bundle WebGPU ~254 KB gzip + automatic WebGL 2 fallback).

- **Live WebGPU Playground**: https://roadwalkertt.github.io/ogre-web-mobile/
- **Repository & Full Documentation**: https://github.com/RoadWalkerTT/ogre-web-mobile

## Installation

```bash
npm install @ogre-wm/sdk
```

Or install directly from a GitHub Release tarball:

```bash
npm install https://github.com/RoadWalkerTT/ogre-web-mobile/releases/download/v1.0.3/ogre-wm-sdk-1.0.3.tgz
```

## Quick Start

```ts
import { OgreRoot, OrbitCameraController, type WasmModuleExports } from "@ogre-wm/sdk";

const canvas = document.querySelector<HTMLCanvasElement>("#ogre-canvas")!;
const root = await OgreRoot.create({
  canvas,
  sceneName: "HelloOgreWM",
  loadWebGpuWasm: () => import("@ogre-wm/sdk/wasm-webgpu") as unknown as Promise<WasmModuleExports>,
  loadWebGlWasm: () => import("@ogre-wm/sdk/wasm-webgl") as unknown as Promise<WasmModuleExports>,
});

const orbit = new OrbitCameraController(root, canvas, { distance: 5 });
const sm = root.getSceneManager();
const cube = sm.getRootSceneNode().createChildSceneNode("HeroCube");
cube.attachNewEntity("CubeEntity", 0, 0);

root.startRenderingLoop((_stats, dt) => {
  cube.setRotationEuler(0.2, performance.now() * 0.001, 0);
  sm.stepAnimation(dt);
});
```

## Subpath Exports

- `@ogre-wm/sdk`: Core `OgreRoot`, `SceneManager`, `SceneNode`, `OrbitCameraController`
- `@ogre-wm/sdk/adapters/react`: `mountOgreForReact` lifecycle mount helper
- `@ogre-wm/sdk/adapters/vue`: `mountOgreForVue` and `createOgreVueDirective`
- `@ogre-wm/sdk/worker` & `@ogre-wm/sdk/worker-host`: `OffscreenCanvas` Web Worker client & host
- `@ogre-wm/sdk/xr`: `WebXrController`
- `@ogre-wm/sdk/wasm-webgpu`: Slim WebGPU-only WASM package (`< 400 KB` gzip)
- `@ogre-wm/sdk/wasm-webgl`: On-demand WebGL 2 fallback WASM package

## License

MIT
