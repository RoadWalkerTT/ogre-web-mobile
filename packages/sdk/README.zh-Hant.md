# @ogre-wm/sdk

[English](README.md) · **繁體中文** · [简体中文](README.zh-Hans.md)　|　[文件目錄](https://github.com/RoadWalkerTT/ogre-web-mobile/blob/main/docs/README.md)

OgreWM 是跨平台的 3D 渲染 SDK，沿用 OGRE 的場景圖設計。各平台共用以 Rust 和 `wgpu` 開發的核心。WebGPU 版 WebAssembly 的 gzip 大小上限為 400 KiB，必要時可自動切換至 WebGL 2。

- [試用 WebGPU 互動範例](https://roadwalkertt.github.io/ogre-web-mobile/)
- [原始碼與完整文件](https://github.com/RoadWalkerTT/ogre-web-mobile)

## 安裝

**正式發佈暫緩。** 目前版本尚未提供預先建置的套件，部分舊版下載亦已下架。請從 `main` 建置。請先確認已備妥 [Web 建置工具](https://github.com/RoadWalkerTT/ogre-web-mobile/blob/main/README.md#系統需求)。

在舊工作目錄以外的新目錄複製 `main`，不要合併舊分支。請在新儲存庫的根目錄執行建置指令。

```bash
git clone --single-branch --branch main --no-tags https://github.com/RoadWalkerTT/ogre-web-mobile.git ogre-web-mobile-clean
cd ogre-web-mobile-clean
```

```bash
rustup target add wasm32-unknown-unknown
npm ci
npm run pack:web
```

將下方的 `FILE.tgz` 換成 `pack:web` 顯示的完整檔名。本機版本包含內容指紋。若要傳送套件，請保留指令顯示的 SHA-256 供核對。在儲存庫根目錄執行下列指令，以 Chromium 驗證封裝後的 SDK。

```bash
npx playwright install chromium
node scripts/verify-packed-web.mjs target/web-sdk/FILE.tgz
```

切換到與 `ogre-web-mobile-clean` 同層的**應用程式目錄**，安裝已驗證的套件。若目錄結構不同，請調整相對路徑。

```bash
npm install ../ogre-web-mobile-clean/target/web-sdk/FILE.tgz
```

## 快速入門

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

## 互動場景

以最後完成的畫格定位標籤和選取物件。座標從畫布左上角起算，單位是 CSS 像素，矩陣按欄儲存。遮罩為零可停用選取。蒙皮網格以未變形頂點查詢三角形。縮放或旋轉後，將 `frame.panToAnchor(anchor, x, y)` 的位移同時加到相機和目標。手勢由應用程式管理。

以不同且有效的實體控制代碼呼叫 `sm.updateInstances(handles, patch)`，更新指定實例。歐拉角模式每列有九個浮點數，依序為 XYZ 位置、俯仰／偏航／翻滾弧度、XYZ 縮放。可選填可見性和材質欄。`sm.getInstanceUploadStats()` 回報上次提交的打包列數、位元組和寫入次數。刪除子樹會同步移除 JS 子節點。解除所有引用後才釋放受管網格。

傳入 `signal` 可取消啟動，使用 `onDeviceLost` 接收裝置遺失通知。頁面隱藏時可呼叫 `root.suspend()`。若 `root.resume()` 回傳 `"recreate"`，請在新的繪圖表面重建場景。僅對專用畫布啟用 `releaseContextOnDispose`。在繪製已知非純色影像後立即呼叫 `root.diagnoseFrame()`。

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

## 離線啟動

若要把應用程式打包成單一檔案，請保留 JavaScript 載入器，並以位元組陣列傳入對應的 WASM 二進位檔。`attachOgreWorkerHost` 也支援 `wasmBytes` 選項。未提供內嵌資料的後端會沿用預設載入方式。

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

自動選擇後端時，WebGPU 啟動失敗可能導致畫布被替換。請在初始化後將輸入事件綁定至 `root.canvas`。如須指定後端，可將 `preferredBackend` 設為 `"webgpu"` 或 `"webgl2"`。自動模式下，若有畫布卻沒有載入器，SDK 會發出警告並啟動模擬引擎，以便與舊版相容。設定 `strictRendering: true` 即可拒絕無畫面啟動。若要測試無畫面模式，請省略畫布並關閉嚴格渲染。

## 相機與燈光

新版 WASM 橋接層在渲染、視錐裁剪與拾取時共用同一套透視投影。垂直視角以弧度表示，裁剪距離採用場景單位。光軸偏移量預設為零。X 或 Y 設為 +1 時，光軸分別移至右邊界或上邊界。調整視窗大小時會保留兩個偏移量。

```ts
root.setCameraPerspective({ fovYRadians: Math.PI / 3, near: 0.02, far: 150, shiftX: 0.2 })
  .setAmbientLight(0.15, 0.15, 0.2)
  .setLights([
    { type: "directional", direction: [0, -1, -1], color: [1, 0.9, 0.8], intensity: 2 },
    { type: "point", position: [3, 2, 1], range: 8, color: [0.5, 0.6, 1], intensity: 1 }
  ]);
```

顏色請使用線性 RGB。每次呼叫 `setLights` 都會替換所有直接光源，最多四個。傳入 `[]` 可清空光源。鏡頭或光源參數無效時，系統會在套用設定前拋出例外。

## 重播與動畫

匯入帶有蒙皮的 glTF 後，使用 `sm.seekAnimation(seconds)` 取樣所有現有骨架，或以 `sm.seekAnimation(seconds, skinSlot)` 指定從 1 開始編號的槽位。每次呼叫會取消所選槽位的交叉淡化，在指定時間計算動作並立即上傳關節矩陣，回傳已更新的關節數。時間以秒為單位，須為有限的非負數。下次呼叫 `stepAnimation(dt)` 會從取樣姿勢繼續播放。

用 `sm.getSkinMatrices(skinSlot)` 在 CPU 端檢視目前按欄儲存的矩陣副本。已刪除或不存在的槽位會回傳空陣列。這兩個方法都需要新版 WASM 橋接層。

## 更新動態場景

使用 `sm.setNodeTransforms(handles, rows)` 批次更新局部變換。每個控制代碼包含節點世代資訊。每列依序放入平移 XYZ、四元數 XYZW、縮放 XYZ 共十個浮點數。系統會先驗證整批資料。若同一個節點出現多次，以最後一列為準。四元數無效、控制代碼過期或分量不是有限數值時，整批更新都會被拒絕。

```ts
const runner = sm.getRootSceneNode().createChildSceneNode("Runner");
sm.setNodeTransforms(
  new BigUint64Array([runner.handle]),
  new Float32Array([2, 0, -4, 0, 0, 0, 1, 1, 1, 1])
);
```

## 排程介面更新和匯入地圖

若應用程式自行執行主迴圈，每幀開始時呼叫 `root.frameBudget.beginFrame()`，繪製後呼叫 `finishFrame()`。內建迴圈會自動呼叫兩者。以固定鍵值排入小型獨立工作，例如面板更新或診斷。新工作會取代相同鍵值的待辦工作。每幀最多執行一項，優先處理繪圖，連續繁忙三幀後讓最早的工作執行。每項工作都同步執行到完成。輸入、模擬、繪圖提交和存檔應留在主迴圈。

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

透過 `group.handles` 和 `sm.updateInstances()` 修改物件。群組內的 ID 必須唯一。可選的旋轉向量依序為俯仰、偏航和翻滾，單位為弧度。切換畫面時呼叫 `root.frameBudget.cancel("inspector")` 和 `group.dispose()`，其他節點仍可使用。

WebGPU 可重播穩定的不透明物件和級聯陰影的繪圖指令。場景或後端不支援時會直接提交。程序化繪製器能一次上傳多組連續的關節矩陣。共用骨架的角色仍能保留各自的姿勢。

WebGPU 預設使用 `root.setBundlePolicy("adaptive")`。少量或經常變動的物件直接提交，穩定的中型場景可重用陰影指令，大型場景也可重用主繪圖指令。以 `"direct"`、`"shadows"` 或 `"full"` 比較三種策略。後端不支援會回傳 false，所有模式都保留資源和適用條件檢查。共用網格可在一次運算中處理多組獨立姿勢，並以實例方式繪製陰影。

剛性場景的更新頻率低於螢幕刷新率時，可用 `root.setSceneReuse(true)` 開啟場景重用，預設關閉。輸入完全相同時會保留 HDR 畫面與泛光，再執行最終合成與顯示。`root.lastSceneReused()` 回報上次提交是否重用，重用時場景繪製次數為零。鏡頭、燈光、材質、實例或目標變動會觸發重繪。骨架模型、除錯視圖、超過 4,096 批次或實例資料超過 8 MiB 的場景都會完整繪製。

下一幀開始前呼叫 `const trace = root.frameBudget.startProfiling(8192)`。主迴圈可在各階段完成時呼叫 `trace.mark("simulation")`、`trace.mark("hud")` 及 `trace.mark("save")`，引擎會記錄準備和提交。離開繪圖迴圈後讀取 `trace.snapshot()`，用 `root.frameBudget.stopProfiling()` 停止記錄。可保留最近 1 至 65,536 個完成的幀距，單位為毫秒。百分位數按保留的樣本計算，次數和最大值涵蓋整段測試。每個幀距包括起始回呼的工作及量度範圍以外的時間，例如瀏覽器排程。GPU 時間戳另行量度。

WebGPU 最多可篩選 32 組連續、邊界已確認在單位立方體內的不透明剛性繪圖，每組至少 128 個實例，合計 2,048 至 16,384 個。局部更新只重算涉及的繪圖範圍，鏡頭改變則重新檢查全部。陰影和點選保留原始資料。其他場景沿用一般繪圖路徑。

## WebGPU 畫格排程

若已配置的瀏覽器畫布提供 GPU 佇列，`OgreRoot.startRenderingLoop()` 可同時保留兩個尚未完成的畫格。收到完成通知後會釋放槽位，下次動畫請求仍使用瀏覽器提供的時間戳記。WebGL 2 和無法存取佇列的瀏覽器會沿用一般動畫迴圈。手動呼叫 `renderOneFrame()` 仍為同步操作。

自行為 `MeshRenderer` 編寫渲染迴圈時，請在設定繪圖表面後建立一次排程器。更換裝置時需重新建立。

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

離線重播時，`FramePacer.forCanvas(canvas, 12, 3)` 最多容許 12 幀在途，每提交三幀要求一次完成通知。未滿三幀仍計入上限。結束計時或更換佇列前執行 `await pacer?.drain()`。互動模式預設上限仍為兩幀，逐幀通知。

每個畫格最後一次提交後才呼叫 `submitted()`。`inFlight` 表示已提交但尚未確認完成的畫格數。`await pacer.drain()` 會為最後未滿一組的畫格設定完成通知，並等待呼叫前已提交的所有畫格完成。這樣可以限制佇列長度，避免同步讀回資料或在每個畫格結束時強制 GPU 等待。

若場景適合讓 GPU 重疊處理更多畫格，可在 `FramePacer.forCanvas(canvas, 3)` 指定上限。對延遲敏感的畫面，可透過 `pacer.requestFrame(frame, 2)` 在同一佇列暫時降低上限。數值須為正整數，且不可超過設定上限。切換畫面時，尚未完成的提交仍會計入。預設上限為兩個畫格。

## 程序化場景

可從 `@ogre-wm/sdk/procedural` 獨立匯入 TypeScript 工具，建立帶索引的基本幾何體、自訂頂點串流、相機姿勢、蒙皮與材質。此模組沒有執行期相依套件，與 glTF 場景管理器分開匯入，兩者皆可使用同一套 OgreWM GPU 渲染管線。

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

節點會同步保存局部旋轉的四元數和歐拉角。更新根節點時，系統會重新計算已變更節點及其子孫的世界變換，包括隱藏骨骼。修改鏡頭或視口後請呼叫 `updateProjectionMatrix()`。幾何與材質資料保存在 CPU 端。可用下方的場景渲染器上傳並提交可見物件，或向串流 API 提供自訂繪製清單。模組支援複製剛體子樹，也可透過 `projectSurface` 找出最近的三角形交點。此模組未提供任意著色器回呼、渲染目標或通用場景匯入器。

### 渲染、分析與重設場景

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

渲染器接管傳入的裝置，收集可見網格與精靈，批次繪製靜態實例，處理最多四個點光源或方向光，並提交目前的關節矩陣及變形權重。可用自訂 `materials` 工廠建立專屬於裝置的材質解析器。`render` 的第三個參數可指定 `foreground` 場景與相機、`foregroundScale` 和 `extraTransform(mesh, world)` 回呼。此回呼可為一般網格增加一次繪製，例如平面倒影。回傳變換時請使用獨立的矩陣。

- 編輯參數後設定 `material.needsUpdate = true`。修改像素、影像或 UV 設定後設定 `texture.needsUpdate = true`。同一材質的各紋理通道共用 UV 變換。上傳前以 `DynamicDrawUsage` 標記位置緩衝區，修改後設定 `position.needsUpdate`。請保持拓撲不變。變形目標採用相對差值。
- `ormMap` 使用線性資料，紅、綠、藍通道依序代表遮蔽、粗糙度與金屬度。沒有 ORM 貼圖時，改從獨立的 `roughnessMap` 讀取綠色通道。`aoStrength`、`clearcoat` 和 `clearcoatRoughness` 控制反射與遮蔽。預設和自訂解析器可共用 `packPbrMaterial` 和 `preparePbrPixels`。
- 效能分析預設關閉。呼叫 `profiler.enable()` 開始量度 CPU 時間，回傳值表示是否支援 GPU 時間戳記。`latest` 會列出收集與提交時間（毫秒）、繪製次數、實例數、傳輸位元組及新增的緩衝區數量。等待結果或裝置不支援時，`latest.gpu` 為 null。可查看序號判斷是否有新樣本。WebGPU 可分別量度預先蒙皮、陰影、主場景與後處理的耗時。各階段的時間可能重疊。讀回槽位忙碌時會略過取樣。呼叫 `profiler.enable(false)` 停止分析。
- `resources()` 列出網格、材質、紋理數量及常駐資產使用的位元組，不包括渲染目標和其他裝置開銷。編輯可能會新增常駐記錄。在場景切換時呼叫 `reset()` 可釋放所有資產並使快取的控制代碼失效。下次繪製會重新上傳可見資產。結束時請呼叫 `dispose()`。
- `observeSurface(canvas, backend, lost, recreate)` 會回傳取消訂閱的函式。裝置失效時請停止提交。收到重建回呼後，先取消訂閱並釋放舊渲染器，再建立新裝置和畫格排程器，重新設定尺寸與環境，最後重繪 CPU 端的場景。WebGL 會等待繪圖環境恢復。WebGPU 需要存取已設定的裝置。

### 疊加動畫與求解肢體姿勢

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

依照計算順序加入動畫層。覆寫軌道從目前姿勢開始，加法軌道從單位變換開始。每次跳轉都會根據已記錄的靜止姿勢取樣。使用 `advance(dt)` 播放，用 `seek(seconds)` 重播。`cycle` 可建立支援跳轉的週期性彈簧。互動時使用 `step(dt, target)`。反向運動學（IK）的輸入點必須位於同一座標空間。每次求解後請及時讀取 `joint` 和 `end`，下一次求解會重用這些向量。超出可達範圍的目標會依照肢段長度限制在邊界。

## 串流繪製程序化網格

若應用程式已自行判斷可見性並管理繪製清單，請使用兩個 WASM 子路徑都匯出的 `MeshRenderer`。產生的 TypeScript 宣告列出各個型別陣列。此渲染器獨立管理自己的畫布與資源，與 `OgreRoot` 分開運作。使用 WebGL 套件時，將 `true` 傳給 `create` 可強制使用 WebGL 2。使用 WebGPU 時傳入 `false`。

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

- `mesh(vertices, indices, skinned, dynamic, colored)` 依序交錯排列 XYZ、法線 XYZ、UV、選用的線性 RGB，以及選用的四個關節索引和四個權重。索引為 32 位元無號整數。動態網格會保留 CPU 副本。對固定拓撲的區段呼叫 `update` 時，請提供起始頂點偏移量，以及相互對應的位置和法線陣列。
- 材質列包括線性 RGBA、粗糙度、金屬度、自發光 RGB、底色／法線／自發光的紋理 ID（−1 表示無）、法線縮放、雙面旗標及透明模式（−1 不透明、−2 混合，其他值為遮罩閾值）。仍可使用 15 個浮點數的舊格式。19 個浮點數的擴充格式附加 ORM 紋理 ID、遮蔽強度、清漆強度和清漆粗糙度。以 `texture(width, height, bytes, srgb)` 上傳 RGBA8。
- 若要為共用網格的不同區域上色，請將 `{ regions: new Float32Array(16) }` 作為 `packPbrMaterial` 的第三個參數。這個格式共 35 個浮點數，附加四組線性 RGB（0–4）及閾值（0–1）。頂點 RGB 依序表示中性亮度、區域 ID（0 為不變，1–4 代表對應群組）及漸層座標（0–1）。在接縫處拆分頂點，讓每個三角形內的 ID 保持一致。正閾值會在低於該座標的位置為底色上色，保留貼圖細節並以 ±0.025 柔化邊緣。閾值設為零可停用上色。亮度會同時影響底色與自發光。一般 RGB 頂點色可省略 `regions`。`CharacterAppearance` 提供半透明花紋，疊加層 ID 為 5–8。55 個浮點數的格式額外加入四組 RGB 與閾值，最後是四個不透明度。
- 共用材質綁定的自訂著色器需使用 288 位元組的 uniform。四個區域向量從位元組 64 開始，四個疊加向量從位元組 128 開始，不透明度向量從位元組 192 開始，四個貼圖槽位 UV 變換向量（`offset.xy`、`scale.xy`）從位元組 208 開始，封裝旋轉向量（`vec4<f32>`）位於位元組 272。每個向量都是 `vec4<f32>`。
- 動態網格第一次呼叫 `morph` 或 `instance` 前，請先註冊所有 `shape(mesh, positionDeltas, normalDeltas)` 陣列。沒有法線差值時請傳入空陣列。`instance(mesh)` 會建立獨立實例，共用靜止姿勢、變形目標與 GPU 索引。`morph(id, weights)` 會按註冊順序計算絕對權重。GPU 可處理 12 個啟用的目標通道，每個頂點最多受三個目標影響。位置保留 f32 精度。能以 1/256 為單位存入一個有號位元組的法線差值可無損打包。其餘部分由 CPU 更新緩衝區前段。全部符合條件時，即使重播跳轉也能共用 GPU 頂點與索引緩衝區。用 `skin(slot, matrices)` 設定第 1–256 個槽位，每個槽位最多容納 64 個按欄儲存的關節矩陣。
- `draw` 接受一列 14 個浮點數的相機資料、最多四列光源和 65,536 列可見物件。相機欄位為視點 XYZ、前方 XYZ、上方 XYZ、垂直視角（弧度）、近裁剪面、遠裁剪面及鏡頭偏移 XY。光源列為方向或位置 XYZ、RGB、強度及範圍，方向光的範圍為零。物件列為網格 ID、材質 ID、骨架槽位（0 表示無）、陰影旗標及按欄儲存的世界矩陣。
- 成功繪製後，`last_upload_bytes()`、`last_vertex_allocations()` 和 `last_index_allocations()` 會回報自上次繪製起的網格及骨架矩陣傳輸量，不包括紋理、每幀的 uniform 或實例變換。網格、紋理、材質及變形目標的常駐資料上限為 256 MiB。用 `resource_stats()` 查詢數量和位元組。`reset_resources()` 會使所有 ID 失效並保留裝置，`free()` 則釋放資源池。

Rust 用戶端仍可建立原有的 56 位元組資產 `Vertex`。使用內建著色器的自訂 GPU 管線需支援 120 位元組的串流頂點，`color_tangent: vec4<f32>`（線性 RGB + 13-bit 八面體封裝顯式切線 + 1-bit 手性）位於位置 9，三組 Uint32x4 位移位於 10、11 和 15。112 位元組的實例包含變換及位於 12–14 的三組 Float32x4 混合權重。Rust 對 `ProjectionType` 做窮舉比對時，須處理 `ShiftedPerspective`。

在 WebGPU 上，渲染器每幀可為最多 32 個大型單一姿勢批次預先計算一次陰影位置。所有批次合計上限為 2,097,152 個頂點（32 MiB）。符合條件的角色與地面倒影可重用世界空間姿勢。其他變換的副本可重用局部姿勢。只有使用相同頂點緩衝區的繪製操作才會共用 UV 和顏色資料。

合併緩衝區按需擴充，最大為 128 MiB，並受裝置儲存緩衝區的綁定上限限制。用 `pose_buffer_bytes()` 查看保留的空間。Rust 可呼叫 `PbrRenderer::set_pose_reuse(false)` 停用額外姿勢資料，同時保留陰影位置。小型、多實例及超出預算的批次改用頂點蒙皮。WebGL 2 一律使用頂點蒙皮。

若相機與燈光固定，可使用 `renderer.shadow_extent(towards, away)` 在兩個後端保守地逐一裁剪投影物件。以**每個投影物件的模型原點**為基準，沿相機前向軸用正數指定兩側的世界單位距離。範圍須涵蓋所有變形頂點、各接收面上的陰影、倒影及陰影濾波範圍。渲染器會考慮相鄰級聯的重疊區域。多實例批次會保留在每個分區。若範圍未知或相機、光源、幾何或接收面配置改變，請用 `renderer.shadow_extent(0, 0)` 清除提示。距離過小可能截斷陰影。重設資源也會清除提示。

全解析度合成器假設場景紋理與輸出為 1:1。中心與對角取樣採用限制在邊界內的整數座標，泛光的小數偏移仍採用線性取樣。直接整合 PBR 著色器時，需測試透明度的材質請使用 `fs_main`。`fs_unmasked` 忽略透明度閾值，讓 GPU 可提早剔除未通過深度測試的片元。

## 3D 沙圈

使用 `@ogre-wm/sdk/procedural` 的 `ParadeRing` 建立賽前馬匹隊列或旋轉模型展示。模型站在 XZ 平面，面向局部 −Z，保留原有的姿勢層級。沙圈負責管理各模型的父節點。先把透視相機放在場景的 +Z 一側。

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

提交可見網格前先呼叫 `update`。把正規化的畫布座標傳入 `tap`，左上角為 (0, 0)。拾取會在 CPU 端計算射線與有方向包圍盒的交點。尺寸為模型單位下的完整寬、高、長。使用 `ring.project(slot, point, camera, out)` 將標籤固定在模型的局部座標點上。

左右按鈕分別綁定 `step(-1)` 與 `step(1)`。每按一次，目的位置就移動一格，轉過整圈仍會保持方向和速度。使用 `focus(index)` 以最短路徑選取特定模型。兩個方法都可將第二個參數設為 `true`，立即切換以減少動態效果。索引會循環，新選取可中斷轉動。`inspect(radians)` 可額外調整中央模型的水平轉角，直到下次選取。直向顯示時，呼叫 `setLayout(spacing, 1)` 讓中央模型左右各保留一個鄰近模型，再重新計算相機投影。把模型放回其他場景前請先用 `removeFromParent()` 解除掛載。沙圈本身不會配置網格或 GPU 資源。

## 子路徑匯出項目

- `@ogre-wm/sdk/procedural` 提供程序化場景基本元件、`ProceduralRenderer`、動畫、反向運動學、效能分析、`ParadeRing` 與選用的 `FramePacer`。

- `@ogre-wm/sdk` 提供核心類別 `OgreRoot`、`SceneManager`、`SceneNode`、`OrbitCameraController`。
- `@ogre-wm/sdk/adapters/react` 提供生命週期掛載工具 `mountOgreForReact`。
- `@ogre-wm/sdk/adapters/vue` 提供 `mountOgreForVue` 和 `createOgreVueDirective`。
- `@ogre-wm/sdk/worker` 與 `@ogre-wm/sdk/worker-host` 提供 `OffscreenCanvas` Web Worker 用戶端及主機端。
- `@ogre-wm/sdk/xr`: `WebXrController`
- `@ogre-wm/sdk/wasm-webgpu` 僅包含 WebGPU 的輕量 WASM 套件（`< 400 KB` gzip）。
- `@ogre-wm/sdk/wasm-webgl` 按需載入 WebGL 2 後備 WASM 套件。

## 授權條款

MIT
