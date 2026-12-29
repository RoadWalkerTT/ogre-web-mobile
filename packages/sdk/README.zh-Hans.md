# @ogre-wm/sdk

[English](README.md) · [繁體中文](README.zh-Hant.md) · **简体中文**　|　[文档目录](https://github.com/RoadWalkerTT/ogre-web-mobile/blob/main/docs/README.zh-Hans.md)

OgreWM 是跨平台的 3D 渲染 SDK，沿用 OGRE 的场景图设计。各平台共用以 Rust 和 `wgpu` 开发的内核。WebGPU 版 WebAssembly 的 gzip 大小上限为 400 KiB，必要时可自动切换至 WebGL 2。

- [试用 WebGPU 交互示例](https://roadwalkertt.github.io/ogre-web-mobile/)
- [源代码与完整文档](https://github.com/RoadWalkerTT/ogre-web-mobile)

## 安装

**正式发布暂缓。** 当前版本尚未提供预构建的软件包，部分旧版下载也已下架。请从 `main` 构建。请先确认已备齐 [Web 构建工具](https://github.com/RoadWalkerTT/ogre-web-mobile/blob/main/README.zh-Hans.md#系统需求)。

在旧工作目录以外的新目录克隆 `main`，不要合并旧分支。请在新仓库的根目录运行构建命令。

```bash
git clone --single-branch --branch main --no-tags https://github.com/RoadWalkerTT/ogre-web-mobile.git ogre-web-mobile-clean
cd ogre-web-mobile-clean
```

```bash
rustup target add wasm32-unknown-unknown
npm ci
npm run pack:web
```

将下方的 `FILE.tgz` 换成 `pack:web` 显示的完整文件名。本地版本包含内容指纹。如果需要传输软件包，请保留命令显示的 SHA-256 以便核对。在仓库根目录运行以下命令，使用 Chromium 验证打包后的 SDK。

```bash
npx playwright install chromium
node scripts/verify-packed-web.mjs target/web-sdk/FILE.tgz
```

切换到与 `ogre-web-mobile-clean` 同级的**应用目录**，安装已验证的软件包。如果目录结构不同，请调整相对路径。

```bash
npm install ../ogre-web-mobile-clean/target/web-sdk/FILE.tgz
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

## 交互场景

用最后完成的帧定位标签和选择对象。坐标从画布左上角起算，单位为 CSS 像素，矩阵按列存储。掩码为零可禁用选取。蒙皮网格以未变形顶点查询三角形。缩放或旋转后，将 `frame.panToAnchor(anchor, x, y)` 的位移同时加到相机和目标。手势由应用管理。

使用不同且有效的实体句柄调用 `sm.updateInstances(handles, patch)`，更新指定实例。欧拉角模式每行有九个浮点数，依次为 XYZ 位置、俯仰／偏航／翻滚弧度、XYZ 缩放。可选填可见性和材质列。`sm.getInstanceUploadStats()` 报告上次提交的打包行数、字节和写入次数。删除子树会同步移除 JS 子节点。解除所有引用后才释放托管网格。

传入 `signal` 可取消启动，使用 `onDeviceLost` 接收设备丢失通知。页面隐藏时可调用 `root.suspend()`。若 `root.resume()` 返回 `"recreate"`，请在新的绘图表面重建场景。仅对专用画布启用 `releaseContextOnDispose`。绘制已知非纯色图像后立即调用 `root.diagnoseFrame()`。

```ts
const entity = cube.attachNewEntity("Marker", 0, 0);
sm.setEntityQuery(entity.handle, { id: "marker", mask: 2 });
root.renderOneFrame();
const frame = root.getFrameProjection(canvas.clientWidth, canvas.clientHeight);
const pixel = frame?.worldToScreen({ x: 0, y: 0, z: 0 });
if (frame && pixel && !pixel.clipped) {
  const ray = frame.screenToRay(pixel.x, pixel.y);
  const hits = sm.pickEntitiesAtScreen(pixel.x, pixel.y, { frame, mask: 2, radius: 4, limit: 8 });
  console.log(ray, hits.map(hit => hit.id));
}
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

## 调度界面更新和导入地图

如果应用程序自行运行主循环，每帧开始时调用 `root.frameBudget.beginFrame()`，绘制后调用 `finishFrame()`。内置循环会自动调用两者。用固定键名安排小型独立任务，例如面板更新或诊断。新任务会替换同名的待办任务。每帧最多执行一项，优先处理绘制，连续繁忙三帧后让最早的任务运行。每项任务都同步执行到完成。输入、模拟、绘制提交和存档应保留在主循环中。

```ts
const group = sm.createBoxInstances(sm.getRootSceneNode(), [
  { id: "path-7", material: 0, position: [0, 0, 0], scale: [1, 0.1, 1] },
  { id: "rail-7", material: 0, position: [0, 2, 0], scale: [1, 0.1, 0.2], mask: 2 },
]);
root.frameBudget.beginFrame();
root.renderOneFrame();
root.frameBudget.enqueue("inspector", () => {
  const hit = sm.pickEntitiesAtScreen(80, 80, { mask: 2, limit: 1 })[0];
  if (hit) console.log(hit.id);
});
root.frameBudget.finishFrame();
```

用 `group.handles` 和 `sm.updateInstances()` 修改对象。组内 ID 必须唯一。可选的旋转向量依次为俯仰、偏航和翻滚，单位为弧度。切换画面时调用 `root.frameBudget.cancel("inspector")` 和 `group.dispose()`，其他节点仍可使用。

WebGPU 可以重放稳定的不透明对象和级联阴影的绘制指令。场景或后端不支持时会直接提交。程序化渲染器能一次上传多组连续的关节矩阵。共用骨架的角色仍可保留各自的姿势。

WebGPU 默认使用 `root.setBundlePolicy("adaptive")`。少量或经常变动的对象直接提交，稳定的中型场景可重用阴影指令，大型场景还可重用主绘制指令。使用 `"direct"`、`"shadows"` 或 `"full"` 比较三种策略。后端不支持时返回 false，所有模式都保留资源和适用条件检查。共享网格可在一次计算中处理多组独立姿势，并以实例方式绘制阴影。

刚性场景的更新频率低于屏幕刷新率时，可用 `root.setSceneReuse(true)` 开启场景复用，默认关闭。输入完全相同时会保留 HDR 画面与泛光，再执行最终合成与显示。`root.lastSceneReused()` 报告上次提交是否复用，复用时场景绘制次数为零。相机、灯光、材质、实例或目标变动会触发重绘。骨骼模型、调试视图、超过 4,096 批次或实例数据超过 8 MiB 的场景都会完整绘制。

下一帧开始前调用 `const trace = root.frameBudget.startProfiling(8192)`。主循环可在各阶段完成时调用 `trace.mark("simulation")`、`trace.mark("hud")` 及 `trace.mark("save")`，引擎会记录准备和提交。离开绘制循环后读取 `trace.snapshot()`，用 `root.frameBudget.stopProfiling()` 停止记录。可保留最近 1 至 65,536 个完成的帧间隔，单位为毫秒。百分位数按保留的样本计算，次数和最大值涵盖整段测试。每个间隔包括起始回调的工作及测量范围以外的时间，例如浏览器调度。GPU 时间戳单独测量。

WebGPU 最多可筛选 32 组连续、边界已确认在单位立方体内的不透明刚性绘制，每组至少 128 个实例，共计 2,048 至 16,384 个。局部更新只重新计算涉及的绘制范围，镜头变化则重新检查全部。阴影和拾取保留原始数据。其他场景沿用普通绘制路径。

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

离线回放时，`FramePacer.forCanvas(canvas, 12, 3)` 最多允许 12 帧在途，每提交三帧请求一次完成通知。未满三帧仍计入上限。结束计时或更换队列前执行 `await pacer?.drain()`。交互模式默认上限仍为两帧，逐帧通知。

每帧最后一次提交后才调用 `submitted()`。`inFlight` 表示已提交但尚未确认完成的帧数。`await pacer.drain()` 会为最后未满一组的帧设置完成通知，并等待调用前已提交的所有帧完成。这样可以限制队列长度，避免同步读回数据或在每帧结束时强制 GPU 等待。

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
