# Tutorial 01: Your first OgreWM 3D scene (Hello Cube)

[繁體中文](../../tutorials/01-hello-cube.md) · **English** · [Documentation](../README.md)

## 1. Create a canvas and initialize the engine

```ts
import { OgreRoot, OrbitCameraController, type WasmModuleExports } from "@ogre-wm/sdk";

const canvas = document.querySelector<HTMLCanvasElement>("#ogre-canvas")!;
canvas.width = window.innerWidth * Math.min(window.devicePixelRatio, 2);
canvas.height = window.innerHeight * Math.min(window.devicePixelRatio, 2);

const root = await OgreRoot.create({
  canvas,
  sceneName: "HelloCube",
  loadWebGpuWasm: () => import("@ogre-wm/sdk/wasm-webgpu") as unknown as Promise<WasmModuleExports>,
  loadWebGlWasm: () => import("@ogre-wm/sdk/wasm-webgl") as unknown as Promise<WasmModuleExports>,
});

new OrbitCameraController(root, canvas, { distance: 5.0 });
```

## 2. Build an OGRE-style scene node and start rendering

```ts
const sm = root.getSceneManager();
const cubeNode = sm.getRootSceneNode().createChildSceneNode("HeroCube");
cubeNode.attachNewEntity("CubeEntity", 0, 0);

let t = 0;
root.startRenderingLoop((_stats, dt) => {
  t += dt;
  cubeNode.setRotationEuler(0.2, t * 0.8, 0);
});
```
