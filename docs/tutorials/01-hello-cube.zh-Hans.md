# 教程 01：创建第一个 OgreWM 3D 场景（Hello Cube）

[English](01-hello-cube.en.md) · [繁體中文](01-hello-cube.md) · **简体中文**　|　[文档目录](../README.zh-Hans.md)

## 1. 创建 Canvas 与初始化引擎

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

## 2. 建构 OGRE 风格场景节点与启动渲染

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

[教程 02 →](02-gltf-pbr-textures.zh-Hans.md)
