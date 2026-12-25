# 教學 01：建立第一個 OgreWM 3D 場景（Hello Cube）

[English](01-hello-cube.en.md) · **繁體中文** · [简体中文](01-hello-cube.zh-Hans.md)　|　[文件目錄](../README.md)

## 1. 建立 Canvas 與初始化引擎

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

## 2. 建構 OGRE 風格場景節點與啟動渲染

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

---

[教學 02 →](02-gltf-pbr-textures.md)
