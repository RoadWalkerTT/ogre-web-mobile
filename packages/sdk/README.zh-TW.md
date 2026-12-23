# @ogre-wm/sdk

**繁體中文** · [English](README.md)

以單一 Rust `wgpu` WebAssembly 核心提供跨平台 OGRE 風格 3D 渲染 SDK（輕量 WebGPU 套件與按需載入的 WebGL 2 降級套件）。

- **線上 WebGPU Playground**：https://roadwalkertt.github.io/ogre-web-mobile/
- **儲存庫與完整文件**：https://github.com/RoadWalkerTT/ogre-web-mobile

## 安裝

若已啟用 npm Registry 發佈：

```bash
npm install @ogre-wm/sdk
```

或直接使用 GitHub Release 的 tarball：

```bash
npm install https://github.com/RoadWalkerTT/ogre-web-mobile/releases/download/v1.0.6/ogre-wm-sdk-1.0.6.tgz
```

## 快速開始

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

## 子路徑匯出

- `@ogre-wm/sdk`：核心 `OgreRoot`、`SceneManager`、`SceneNode`、`OrbitCameraController`。
- `@ogre-wm/sdk/adapters/react`：`mountOgreForReact` 生命週期掛載工具。
- `@ogre-wm/sdk/adapters/vue`：`mountOgreForVue` 和 `createOgreVueDirective`。
- `@ogre-wm/sdk/worker` 與 `@ogre-wm/sdk/worker-host`：`OffscreenCanvas` Web Worker client 和 host。
- `@ogre-wm/sdk/xr`：`WebXrController`。
- `@ogre-wm/sdk/wasm-webgpu`：精簡 WebGPU-only WASM 套件（gzip < 400 KB）。
- `@ogre-wm/sdk/wasm-webgl`：按需載入的 WebGL 2 降級套件。

## 授權

MIT
