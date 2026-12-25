# @ogre-wm/sdk

[English](README.md) · [繁體中文](README.zh-Hant.md) · **简体中文**　|　[文档目录](https://github.com/RoadWalkerTT/ogre-web-mobile/blob/main/docs/README.zh-Hans.md)

OgreWM 是跨平台的 3D 渲染 SDK，沿用 OGRE 的场景图设计。各平台共用以 Rust 和 `wgpu` 开发的内核。WebGPU 版 WebAssembly 的 gzip 大小上限为 400 KiB，必要时可自动切换至 WebGL 2。

- [试用 WebGPU 交互示例](https://roadwalkertt.github.io/ogre-web-mobile/)
- [源代码与完整文档](https://github.com/RoadWalkerTT/ogre-web-mobile)

## 安装

> 本指南对应 `main` 分支。若要使用程序化 API 与沙圈，请[从源代码构建 SDK](https://github.com/RoadWalkerTT/ogre-web-mobile/blob/main/README.zh-Hans.md)。v1.0.6 发行包尚未包含这些功能。

```bash
npm install @ogre-wm/sdk
```

也可以直接安装 GitHub Release 提供的压缩包。

```bash
npm install https://github.com/RoadWalkerTT/ogre-web-mobile/releases/download/v1.0.6/ogre-wm-sdk-1.0.6.tgz
```

## 快速入门

```ts
import { OgreRoot, OrbitCameraController } from "@ogre-wm/sdk";

const canvas = document.querySelector<HTMLCanvasElement>("#ogre-canvas")!;
const root = await OgreRoot.create({
  canvas,
  sceneName: "HelloOgreWM",
  strictRendering: true,
  loadWebGpuWasm: () => import("@ogre-wm/sdk/wasm-webgpu"),
  loadWebGlWasm: () => import("@ogre-wm/sdk/wasm-webgl"),
});

const orbit = new OrbitCameraController(root, root.canvas!, { distance: 5 });
const sm = root.getSceneManager();
const cube = sm.getRootSceneNode().createChildSceneNode("HeroCube");
cube.attachNewEntity("CubeEntity", 0, 0);

root.startRenderingLoop((_stats, dt) => {
  cube.setRotationEuler(0.2, performance.now() * 0.001, 0);
  sm.stepAnimation(dt);
});
```

## 离线启动

若要把应用程序打包成单个文件，请保留 JavaScript 加载器，并以字节数组传入对应的 WASM 二进制文件。`attachOgreWorkerHost` 也支持 `wasmBytes` 选项。未提供内嵌数据的后端会沿用默认加载方式。

```ts
async function offlineRoot(canvas: HTMLCanvasElement, gpu: ArrayBuffer, gl: ArrayBuffer) {
  return OgreRoot.create({
    canvas,
    strictRendering: true,
    wasmBytes: { webgpu: gpu, webgl2: gl },
    loadWebGpuWasm: () => import("@ogre-wm/sdk/wasm-webgpu"),
    loadWebGlWasm: () => import("@ogre-wm/sdk/wasm-webgl"),
  });
}
```

自动选择后端时，WebGPU 启动失败可能导致画布被替换。请在初始化后将输入事件绑定至 `root.canvas`。如须指定后端，可将 `preferredBackend` 设为 `"webgpu"` 或 `"webgl2"`。自动模式下，若有画布却没有加载器，SDK 会发出警告并启动仿真引擎，以便与旧版兼容。设置 `strictRendering: true` 即可拒绝无画面启动。若要测试无画面模式，请省略画布并关闭严格渲染。

## 相机与灯光

新版 WASM 桥接层在渲染、视锥裁剪与拾取时共用同一套透视投影。垂直视角以弧度表示，裁剪距离采用场景单位。光轴偏移量默认为零。X 或 Y 设为 +1 时，光轴分别移至右边界或上边界。调整窗口大小时会保留两个偏移量。

```ts
root.setCameraPerspective({ fovYRadians: Math.PI / 3, near: 0.02, far: 150, shiftX: 0.2 })
  .setAmbientLight(0.15, 0.15, 0.2)
  .setLights([
    { type: "directional", direction: [0, -1, -1], color: [1, 0.9, 0.8], intensity: 2 },
    { type: "point", position: [3, 2, 1], range: 8, color: [0.5, 0.6, 1], intensity: 1 }
  ]);
```

颜色请使用线性 RGB。每次调用 `setLights` 都会替换所有直接光源，最多四个。传入 `[]` 可清空光源。镜头或光源参数无效时，系统会在套用设置前抛出异常。

## 回放与动画

导入带有蒙皮的 glTF 后，使用 `sm.seekAnimation(seconds)` 采样所有现有骨架，或以 `sm.seekAnimation(seconds, skinSlot)` 指定从 1 开始编号的槽位。每次调用会取消所选槽位的交叉淡化，在指定时间计算动作并立即上传关节矩阵，返回已更新的关节数。时间以秒为单位，须为有限的非负数。下次调用 `stepAnimation(dt)` 会从采样姿势继续播放。

用 `sm.getSkinMatrices(skinSlot)` 在 CPU 端查看目前按列存储的矩阵副本。已删除或不存在的槽位会返回空数组。这两个方法都需要新版 WASM 桥接层。

## 更新动态场景

使用 `sm.setNodeTransforms(handles, rows)` 批量更新局部变换。每个句柄包含节点世代信息。每行依次放入平移 XYZ、四元数 XYZW、缩放 XYZ 共十个浮点数。系统会先验证整批数据。若同一个节点出现多次，以最后一行为准。四元数无效、句柄过期或分量不是有限数值时，整批更新都会被拒绝。

```ts
const runner = sm.getRootSceneNode().createChildSceneNode("Runner");
sm.setNodeTransforms(
  new BigUint64Array([runner.handle]),
  new Float32Array([2, 0, -4, 0, 0, 0, 1, 1, 1, 1])
);
```

## WebGPU 帧调度

若已配置的浏览器画布提供 GPU 队列，`OgreRoot.startRenderingLoop()` 可同时保留两帧尚未完成的工作。收到完成通知后会释放槽位，下次动画请求仍使用浏览器提供的时间戳。WebGL 2 和无法访问队列的浏览器会沿用一般动画循环。手动调用 `renderOneFrame()` 仍为同步操作。

自行为 `MeshRenderer` 编写渲染循环时，请在设置绘图表面后创建一次调度器。更换设备时需重新创建。

```ts
import { FramePacer } from "@ogre-wm/sdk/procedural";

const pacer = renderer.backend() === "webgpu" ? FramePacer.forCanvas(canvas) : undefined;
function frame(timestamp: number) {
  updateRace(timestamp);
  renderer.draw(view, lights, visible);
  pacer?.submitted();
  if (pacer) pacer.requestFrame(frame);
  else requestAnimationFrame(frame);
}
requestAnimationFrame(frame);
```

每帧最后一次提交后才调用 `submitted()`。`inFlight` 表示尚待 GPU 完成的提交数。`await pacer.drain()` 等待调用当下尚未完成的通知。这样可以限制队列长度，避免同步读回数据或在每帧结束时强制 GPU 等待。

若场景适合让 GPU 重叠处理更多帧，可在 `FramePacer.forCanvas(canvas, 3)` 指定上限。对延迟敏感的画面，可通过 `pacer.requestFrame(frame, 2)` 在同一队列暂时降低上限。数值须为正整数，且不可超过设置上限。切换画面时，尚未完成的提交仍会计入。默认上限为两帧。

## 程序化场景

可从 `@ogre-wm/sdk/procedural` 独立导入 TypeScript 工具，创建带索引的基本几何体、自定义顶点串流、相机姿势、蒙皮与材质。此模块没有运行时依赖包，与 glTF 场景管理器分开导入，两者皆可使用同一套 OgreWM GPU 渲染管线。

```ts
import {
  Scene, Mesh, BoxGeometry, MeshStandardMaterial, PerspectiveCamera,
  Matrix4, Frustum
} from "@ogre-wm/sdk/procedural";

const scene = new Scene();
const cube = new Mesh(new BoxGeometry(), new MeshStandardMaterial({ color: 0x36caca }));
scene.add(cube);
const eye = new PerspectiveCamera(55, 16 / 9, 0.1, 100);
eye.position.z = 5;
scene.updateMatrixWorld();
eye.updateMatrixWorld();
const clip = new Frustum();
clip.setFromProjectionMatrix(new Matrix4().multiplyMatrices(eye.projectionMatrix, eye.matrixWorldInverse));
console.log(clip.intersectsObject(cube));
```

节点会同步保存局部旋转的四元数和欧拉角。更新根节点时，系统会重新计算已变更节点及其子孙的世界变换，包括隐藏骨骼。修改镜头或视口后请调用 `updateProjectionMatrix()`。几何与材质数据保存在 CPU 端。可用下方的场景渲染器上传并提交可见对象，或向串流 API 提供自定义绘制清单。模块支持拷贝刚体子树，也可通过 `projectSurface` 找出最近的三角形交点。此模块未提供任意着色器回调、渲染目标或通用场景导入器。

### 渲染、分析与重置场景

```ts
import init, { MeshRenderer } from "@ogre-wm/sdk/wasm-webgl";
import { ProceduralRenderer } from "@ogre-wm/sdk/procedural";

await init();
const device = await MeshRenderer.create(canvas, false);
const renderer = new ProceduralRenderer(device);
const gpuTimestamps = renderer.profiler.enable();
renderer.render(scene, eye);
console.log(gpuTimestamps, renderer.profiler.latest, renderer.resources());
```

渲染器接管传入的设备，收集可见网格与精灵，批量绘制静态实例，处理最多四个点光源或方向光，并提交目前的关节矩阵及变形权重。可用自定义 `materials` 工厂创建专属于设备的材质解析器。`render` 的第三个参数可指定 `foreground` 场景与相机、`foregroundScale` 和 `extraTransform(mesh, world)` 回调。此回调可为一般网格增加一次绘制，例如平面倒影。返回变换时请使用独立的矩阵。

- 编辑参数后设置 `material.needsUpdate = true`。修改像素、图像或 UV 设置后设置 `texture.needsUpdate = true`。同一材质的各纹理通道共用 UV 变换。上传前以 `DynamicDrawUsage` 标记位置缓冲区，修改后设置 `position.needsUpdate`。请保持拓扑不变。变形目标采用相对差值。
- `ormMap` 使用线性数据，红、绿、蓝通道依序代表屏蔽、粗糙度与金属度。没有 ORM 贴图时，改从独立的 `roughnessMap` 读取绿色通道。`aoStrength`、`clearcoat` 和 `clearcoatRoughness` 控制反射与屏蔽。默认和自定义解析器可共用 `packPbrMaterial` 和 `preparePbrPixels`。
- 性能分析默认关闭。调用 `profiler.enable()` 开始测量 CPU 时间，返回值表示是否支持 GPU 时间戳。`latest` 会列出收集与提交时间（毫秒）、绘制次数、实例数、传输字节及添加的缓冲区数量。等待结果或设备不支持时，`latest.gpu` 为 null。可查看序号判断是否有新样本。WebGPU 可分别测量预先蒙皮、阴影、主场景与后处理的耗时。各阶段的时间可能重叠。读回槽位忙碌时会略过采样。调用 `profiler.enable(false)` 停止分析。
- `resources()` 列出网格、材质、纹理数量及常驻资产使用的字节，不包括渲染目标和其他设备开销。编辑可能会添加常驻记录。在场景切换时调用 `reset()` 可释放所有资产并使缓存的句柄失效。下次绘制会重新上传可见资产。结束时请调用 `dispose()`。
- `observeSurface(canvas, backend, lost, recreate)` 会返回取消订阅的函数。设备失效时请停止提交。收到重建回调后，先取消订阅并释放旧渲染器，再创建新设备和帧调度器，重新设置尺寸与环境，最后重绘 CPU 端的场景。WebGL 会等待绘图环境恢复。WebGPU 需要访问已设置的设备。

### 叠加动画与求解肢体姿势

```ts
import { LayeredAnimationController, DampedSpring, TwoBoneIK } from "@ogre-wm/sdk/procedural";

const animation = new LayeredAnimationController({ head, neck })
  .add({ name: "look", mode: "additive", mask: { head: 1, neck: .4 },
    tracks: {
      head: (t, pose) => { pose.rotation.y = .2 * Math.sin(t) },
      neck: (t, pose) => { pose.rotation.y = .1 * Math.sin(t) }
    } })
  .fadeTo("look", 4, .5, 0);
animation.seek(2);
const sway = new DampedSpring(2, .8).cycle(3, 180, t => Math.sin(2 * Math.PI * t / 3));
tail.rotation.z = .15 * sway(2);
const leg = new TwoBoneIK();
const reachable = leg.solve(hip, hoof, pole, upperLength, lowerLength);
```

依照计算顺序加入动画层。覆写轨道从目前姿势开始，加法轨道从单位变换开始。每次跳转都会根据已记录的静止姿势采样。使用 `advance(dt)` 播放，用 `seek(seconds)` 回放。`cycle` 可创建支持跳转的周期性弹簧。交互时使用 `step(dt, target)`。反向运动学（IK）的输入点必须位于同一座标空间。每次求解后请及时读取 `joint` 和 `end`，下一次求解会重用这些矢量。超出可达范围的目标会依照肢段长度限制在边界。

## 流式绘制程序化网格

若应用程序已自行判断可见性并管理绘制清单，请使用两个 WASM 子路径都导出的 `MeshRenderer`。产生的 TypeScript 声明列出各个类型数组。此渲染器独立管理自己的画布与资源，与 `OgreRoot` 分开运作。使用 WebGL 包时，将 `true` 传给 `create` 可强制使用 WebGL 2。使用 WebGPU 时传入 `false`。

```ts
import init, { MeshRenderer } from "@ogre-wm/sdk/wasm-webgpu";

await init();
const renderer = await MeshRenderer.create(canvas, false);
try {
  const mesh = renderer.mesh(new Float32Array([
    -1, -1, 0,  0, 0, 1,  0, 0,
     1, -1, 0,  0, 0, 1,  1, 0,
     0,  1, 0,  0, 0, 1, .5, 1
  ]), new Uint32Array([0, 1, 2]), false, true, false);
  const material = renderer.material([1, .3, .2, 1, .7, 0, 0, 0, 0, -1, -1, -1, 1, 1, -1]);
  renderer.update(mesh, 2, [0, .8, 0], [0, 0, 1]);
  renderer.draw(
    [0, 0, 4, 0, 0, -1, 0, 1, 0, Math.PI / 3, .1, 100, 0, 0],
    [0, 0, -1, 1, 1, 1, 2, 0],
    [mesh, material, 0, 1, 1,0,0,0, 0,1,0,0, 0,0,1,0, 0,0,0,1]
  );
} finally {
  renderer.free();
}
```

- `mesh(vertices, indices, skinned, dynamic, colored)` 依序交错排列 XYZ、法线 XYZ、UV、选用的线性 RGB，以及选用的四个关节索引和四个权重。索引为 32 比特无号整数。动态网格会保留 CPU 副本。对固定拓扑的区段调用 `update` 时，请提供起始顶点偏移量，以及相互对应的位置和法线数组。
- 材质行包括线性 RGBA、粗糙度、金属度、自发光 RGB、底色／法线／自发光的纹理 ID（−1 表示无）、法线缩放、双面标志及透明模式（−1 不透明、−2 混合，其他值为遮罩阈值）。仍可使用 15 个浮点数的旧格式。19 个浮点数的扩充格式附加 ORM 纹理 ID、屏蔽强度、清漆强度和清漆粗糙度。以 `texture(width, height, bytes, srgb)` 上传 RGBA8。
- 若要为共用网格的不同区域上色，请将 `{ regions: new Float32Array(16) }` 作为 `packPbrMaterial` 的第三个参数。这个格式共 35 个浮点数，附加四组线性 RGB（0–4）及阈值（0–1）。顶点 RGB 依序表示中性亮度、区域 ID（0 为不变，1–4 代表对应群组）及渐层座标（0–1）。在接缝处拆分顶点，让每个三角形内的 ID 保持一致。正阈值会在低于该座标的位置为底色上色，保留贴图细节并以 ±0.025 柔化边缘。阈值设为零可停用上色。亮度会同时影响底色与自发光。一般 RGB 顶点色可省略 `regions`。`CharacterAppearance` 提供半透明花纹，叠加层 ID 为 5–8。55 个浮点数的格式额外加入四组 RGB 与阈值，最后是四个不透明度。
- 共用材质绑定的自定义着色器需使用 288 字节的 uniform。四个区域矢量从字节 64 开始，四个叠加矢量从字节 128 开始，不透明度矢量从字节 192 开始，四个贴图槽位 UV 变换矢量（`offset.xy`、`scale.xy`）从字节 208 开始，封装旋转矢量（`vec4<f32>`）位于字节 272。每个矢量都是 `vec4<f32>`。
- 动态网格第一次调用 `morph` 或 `instance` 前，请先注册所有 `shape(mesh, positionDeltas, normalDeltas)` 数组。没有法线差值时请传入空数组。`instance(mesh)` 会创建独立实例，共用静止姿势、变形目标与 GPU 索引。`morph(id, weights)` 会按注册顺序计算绝对权重。GPU 可处理 12 个激活的目标通道，每个顶点最多受三个目标影响。位置保留 f32 精度。能以 1/256 为单位存入一个有号字节的法线差值可无损打包。其余部分由 CPU 更新缓冲区前段。全部符合条件时，即使回放跳转也能共用 GPU 顶点与索引缓冲区。用 `skin(slot, matrices)` 设置第 1–256 个槽位，每个槽位最多容纳 64 个按列存储的关节矩阵。
- `draw` 接受一列 14 个浮点数的相机数据、最多四行光源和 65,536 列可见对象。相机字段为视点 XYZ、前方 XYZ、上方 XYZ、垂直视角（弧度）、近裁剪面、远裁剪面及镜头偏移 XY。光源行为方向或位置 XYZ、RGB、强度及范围，方向光的范围为零。对象行为网格 ID、材质 ID、骨架槽位（0 表示无）、阴影标志及按列存储的世界矩阵。
- 成功绘制后，`last_upload_bytes()`、`last_vertex_allocations()` 和 `last_index_allocations()` 会回报自上次绘制起的网格及骨架矩阵传输量，不包括纹理、每帧的 uniform 或实例变换。网格、纹理、材质及变形目标的常驻数据上限为 256 MiB。用 `resource_stats()` 查找数量和字节。`reset_resources()` 会使所有 ID 失效并保留设备，`free()` 则释放资源池。

Rust 客户端仍可创建原有的 56 字节资产 `Vertex`。使用内置着色器的自定义 GPU 管线需支持 120 字节的串流顶点，`color_tangent: vec4<f32>`（线性 RGB + 13-bit 八面体封装显式切线 + 1-bit 手性）位于位置 9，三组 Uint32x4 位移位于 10、11 和 15。112 字节的实例包含变换及位于 12–14 的三组 Float32x4 混合权重。Rust 对 `ProjectionType` 做穷举比对时，须处理 `ShiftedPerspective`。

在 WebGPU 上，渲染器每帧可为最多 32 个大型单一姿势批量预先计算一次阴影位置。所有批量合计上限为 2,097,152 个顶点（32 MiB）。符合条件的角色与地面倒影可重用世界空间姿势。其他变换的副本可重用局部姿势。只有使用相同顶点缓冲区的绘制操作才会共用 UV 和颜色数据。

合并缓冲区按需扩充，最大为 128 MiB，并受设备保存缓冲区的绑定上限限制。用 `pose_buffer_bytes()` 查看保留的空间。Rust 可调用 `PbrRenderer::set_pose_reuse(false)` 停用额外姿势数据，同时保留阴影位置。小型、多实例及超出预算的批量改用顶点蒙皮。WebGL 2 一律使用顶点蒙皮。

若相机与灯光固定，可使用 `renderer.shadow_extent(towards, away)` 在两个后端保守地逐一裁剪投影对象。以**每个投影对象的模型原点**为基准，沿相机前向轴用正数指定两侧的世界单位距离。范围须涵盖所有变形顶点、各接收面上的阴影、倒影及阴影滤波范围。渲染器会考虑相邻级联的重叠区域。多实例批量会保留在每个分区。若范围未知或相机、光源、几何或接收面配置改变，请用 `renderer.shadow_extent(0, 0)` 清除提示。距离过小可能截断阴影。重置资源也会清除提示。

全分辨率合成器假设场景纹理与输出为 1:1。中心与对角采样采用限制在边界内的整数座标，泛光的小数偏移仍采用线性采样。直接集成 PBR 着色器时，需测试透明度的材质请使用 `fs_main`。`fs_unmasked` 忽略透明度阈值，让 GPU 可提早剔除未通过深度测试的片元。

## 3D 沙圈

使用 `@ogre-wm/sdk/procedural` 的 `ParadeRing` 创建赛前马匹队列或旋转模型展示。模型站在 XZ 平面，面向局部 −Z，保留原有的姿势层级。沙圈负责管理各模型的父节点。先把透视相机放在场景的 +Z 一侧。

```ts
import { ParadeRing, PerspectiveCamera, Scene, Vector3, type Spatial } from "@ogre-wm/sdk/procedural";

function preview(models: readonly Spatial[]) {
  const scene = new Scene();
  const camera = new PerspectiveCamera(32, 16/9, .1, 45);
  camera.position.set(0, 1.36, 8.5);
  camera.lookAt(0, 1.07, 0);
  const ring = new ParadeRing(models.length, { spacing: 2.3, depth: 2.65 });
  models.forEach((model, i) => ring.slots[i]!.add(model));
  scene.add(ring.root);
  const bounds = new Vector3(.85, 2.19, 2.8);
  return {
    scene, camera, ring,
    previous() { ring.step(-1); },
    next() { ring.step(1); },
    update(dtSeconds: number) {
      ring.advance(dtSeconds);
      scene.updateMatrixWorld();
      camera.updateMatrixWorld();
    },
    tap(x: number, y: number) {
      const slot = ring.pick(x, y, camera, bounds);
      if (slot !== null) ring.focus(slot);
    },
  };
}
```

提交可见网格前先调用 `update`。把范式的画布座标传入 `tap`，左上角为 (0, 0)。拾取会在 CPU 端计算射线与有方向包围盒的交点。尺寸为模型单位下的完整宽、高、长。使用 `ring.project(slot, point, camera, out)` 将标签固定在模型的局部座标点上。

左右按钮分别绑定 `step(-1)` 与 `step(1)`。每按一次，目的位置就移动一格，转过整圈仍会保持方向和速度。使用 `focus(index)` 以最短路径选取特定模型。两个方法都可将第二个参数设为 `true`，立即切换以减少动态效果。索引会循环，新选取可中断转动。`inspect(radians)` 可额外调整中央模型的水平转角，直到下次选取。竖屏显示时，调用 `setLayout(spacing, 1)` 让中央模型左右各保留一个邻近模型，再重新计算相机投影。把模型放回其他场景前请先用 `removeFromParent()` 解除挂载。沙圈本身不会配置网格或 GPU 资源。

## 子路径导出

- `@ogre-wm/sdk/procedural` 提供程序化场景基本组件、`ProceduralRenderer`、动画、反向运动学、性能分析、`ParadeRing` 与选用的 `FramePacer`。

- `@ogre-wm/sdk` 提供内核类别 `OgreRoot`、`SceneManager`、`SceneNode`、`OrbitCameraController`。
- `@ogre-wm/sdk/adapters/react` 提供生命周期挂载工具 `mountOgreForReact`。
- `@ogre-wm/sdk/adapters/vue` 提供 `mountOgreForVue` 和 `createOgreVueDirective`。
- `@ogre-wm/sdk/worker` 与 `@ogre-wm/sdk/worker-host` 提供 `OffscreenCanvas` Web Worker 客户端及主机端。
- `@ogre-wm/sdk/xr`: `WebXrController`
- `@ogre-wm/sdk/wasm-webgpu` 仅包含 WebGPU 的轻量 WASM 包（`< 400 KB` gzip）。
- `@ogre-wm/sdk/wasm-webgl` 按需加载 WebGL 2 备用 WASM 包。

## 授权条款

MIT
