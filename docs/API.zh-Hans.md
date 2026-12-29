# OgreWM API 参考手册

[English](API.en.md) · [繁體中文](API.md) · **简体中文**　|　[文档目录](README.zh-Hans.md)

本文档汇整 Web TypeScript SDK（`@ogre-wm/sdk`）、框架封装 / Web Worker / WebXR 模块，以及移动端原生 FFI（iOS Swift / Android Kotlin）的公开接口。

---

## 一、 Web TypeScript SDK（`@ogre-wm/sdk`）

### 1. `OgreRoot`
* `static async create(options: EngineOptions): Promise<OgreRoot>`：自动侦测 WebGPU 并优先加载轻量 `wasm-webgpu`（< 400 KB gzip）；不支持时自动降级加载 `wasm-webgl`。
* `getSceneManager(): SceneManager`：取得主场景管理器。
* `setCameraPosition(x, y, z)` / `setCameraTarget(x, y, z)`：控制主相机位置与注视目标。
* `setClearColor(r, g, b, a)`：设置背景清除色。
* `setCompositor(options: CompositorOptions)`：即时切换 3 级联 CSM 与聚光灯透视阴影、ACES Tone Mapping、Exposure、多级 Dual Kawase Bloom、FXAA、IBL 强度、HDRI Skybox 背景（`skyboxEnabled` / `skyboxRoughness`）、可选 MSAA 4x（`msaaSamples: 1 | 4`，WebGL 2 自动降级 1x）与 HDRI 环境默认（`"studio" | "sunset" | "night"`）。
* `setShadowReceiverCulling(enabled: boolean): boolean` 在所有不透明刚性物体都超出最近一级阴影的采样范围时，跳过该级的绘制。默认开启，传入 false 可捕获完整三级阴影。渲染器不可用或不支持时返回 false。
* `setGpuProfilingEnabled(enabled: boolean): boolean` / `getGpuTimings(): GpuPassTimings | null` / `getResourceStats(): EngineResourceStats`：开关 WebGPU `TIMESTAMP_QUERY` 分段耗时剖析（Pre-Skinning / Shadow / Scene / PostProcess），并查询常驻资源数量、字节与生效 MSAA 倍率。
* `getGpuProfile(): GpuProfile | null` 从同一个异步样本读取原有四项耗时、`mainMs`、`visibilityMs`、`bloomMs`、`preSkinRecorded` 和累计的 `skippedFrames`。旧版桥接或尚未收到样本时返回 `null`。程序化渲染器的 `profiler.latest?.gpu` 也会在支持时提供这些额外字段。场景计时包含可见性计算。泛光计时从预滤开始，至加法上采样结束。最后合成另记为 `postMs`。跳过可见性计算或泛光时，对应字段为 `null`，有执行但低于时钟分辨率时可为零。各项耗时可能重叠，不能直接相加推算 FPS。
* `loadHdrEnvironment(bytes: Uint8Array)`：即时上传自定义 Radiance `.hdr` 环境贴图并于 GPU 重建 5 层预滤波 Mipmap。
* `setDebugDraw({ wireframeAabb, lightGizmos })`：开关世界空间实体 AABB 线框与光源方向调试 Gizmo。
* `resize(width, height)`：同步更新 Surface 与相机长宽比。
* `renderOneFrame(): FrameStats` / `startRenderingLoop(onFrame?)` / `stopRenderingLoop()`：运行单帧或启动 / 停止 `requestAnimationFrame` 主循环。

### 2. `SceneManager` 与 `SceneNode`
* `getRootSceneNode(): SceneNode`：取得永久根节点（Handle `0n`）。
* `node.createChildSceneNode(name)`：创建子节点并继承父节点转换矩阵。
* `node.setPosition(x, y, z)` / `translate(dx, dy, dz)` / `setRotationEuler(pitch, yaw, roll)` / `setScale(sx, sy, sz)`：操作区域转换，于底层 DOD SoA 缓冲批量更新。
* `node.attachNewEntity(name, meshId, materialId): Entity`：创建并挂载可视实体。
* `setEntityMaterial(entityHandle, materialId)` / `setEntityCastShadows(entityHandle, castShadows)`：动态更换材质或控制实体是否参与 CSM 阴影投射。
* `loadGltf(bytes, parent?)` / `async loadGltfWithTextures(bytes, parent?, options?)` / `async loadGltfWithTexturesDetailed(bytes, parent?, options?)`：解析 `.glb` / 内嵌 `.gltf` 阶层、PBR / Clearcoat 材质、稀疏多骨架动画；`loadGltfWithTextures` 默认采 Fail-Closed 策略仅允许 PNG / JPEG / WebP / GIF 等可头部预检格式（未知格式须显式设置 `allowUnknownImageFormats: true` 方能解码），搭配引擎级解码预算与浏览器原生 `createImageBitmap` 解码；于 `strictTextures: true` 失败时默认通过导入所有权记录（`rollback_gltf_import`）完整回滚本次导入之场景节点、实体、未共用之网格／材质／纹理／骨架与精确常驻字节计数（可通过 `rollbackOnTextureError: false` 停用）。
* `setResidentAssetBudgetBytes(maxBytes)` / `getResidentAssetBytes()` / `getResidentDecodedTextureBytes()` / `getActiveMeshCount()` / `getActiveTextureCount()` / `destroyNodeSubtree(nodeHandle)`：设置与查找跨导入共用之引擎常驻资产字节上限（解析期与常驻累计联合控管，默认 `256 MiB`），查找实际存活资源池计数，或迭代移除指定子树并于整笔导入节点完全失效时回收未共用资源。
* `loadOgreMaterialScript(script)`：以统一词法器解析单行或多行 OGRE `.material` 脚本并转译为 PBR 材质。
* `loadOgreMeshXml(xml)` / `loadOgreBinaryMesh(bytes)` / `loadOgreDotSceneXml(xml, parent?)`：加载经典 OGRE 网格与 DotScene 阶层。
* `loadOgreSkeletonXml(xml)` / `loadOgreCompositorScript(script)` / `loadOgreParticleScript(script, x, y, z, materialId)`：加载经典 OGRE 骨骼、后处理与 DOD 粒子系统脚本。
* `spawnSkinnedBeam(x, y, z, materialId, parent?)`：于独立动态 GPU 骨架槽位（`1..N`）生成 3 关节程序化蒙皮测试体。
* `playAnimation(clipIndex, blendDurationSec?)` / `stepAnimation(dtSec)`：播放或跨片段 Cross-Fade 骨骼动画，并逐骨架上传 GPU 关节调色板。
* `stepParticles(dtSec)` / `addPhysicsBody(node, y, halfHeight?)` / `stepPhysics(dtSec)`：推进 DOD 粒子系统与解耦物理世界并回写场景节点。
* `pickEntityAtScreen(normX, normY): RayPickHit | null`：由范式屏幕座标投射 3D 射线并返回最近命中实体与距离。
* `uploadTextureRgba(...)` / `uploadImageBitmap(...)` / `loadTextureFromUrl(url, srgb?)` / `loadKtx2Texture(name, bytes)` / `bindMaterialTextures(...)`：纹理加载与 PBR 贴图插槽绑定。
* `spawnInstancedGrid(side, spacing, materialId, parent?)`：批量产生实例化立方体数组（单一 GPU Draw Call）。
* `gcUnusedGpuResources(): number`：主动释放未被引用的 GPU 网格与纹理 VRAM 资源。

只改材质时，向 `updateInstances` 传入受影响对象的句柄和材质编号即可，保留未更改的变换。排序后，可见实例的位置仍可能改变。可用以下方法测量数据传输。

* `setInstanceRelocation(true)` 让 WebGPU 和 WebGL 2 在设备上复制上一帧连续移位的实例，保留绘制顺序。默认关闭，不支持时返回 false。传入 false 可释放暂存缓冲区。
* `getInstanceUploadStats()` 的 `changedInstances`、`uploadedBytes`、`writes` 分别表示上一个渲染帧改变的可见实例数、主机上传字节和写入次数。
* `getInstanceCopyStats()` 返回 `relocatedInstances`、`copiedBytes` 和 `copies`，表示重用的实例数、设备复制字节和复制次数，包含进出暂存缓冲区的两段复制。旧版桥接层返回零。启用前请一并比较主机流量和末帧等待时间。

单面、不透明的刚性场景使用正交阴影时，WebGL 2 可用三组属性传送仿射变换。聚光灯透视阴影或非仿射变换会选用完整格式。大型网格的形变完全由 GPU 计算时，WebGPU 和 WebGL 2 可增加共享的深度索引，彩色绘制保留原始索引。CPU 修改顶点后，所有共享该缓冲区的网格都会停止共用接缝上的深度顶点。

### 3. 相机、框架封装、Web Worker 与 WebXR
* `OrbitCameraController`：鼠标拖曳、滚轮缩放与双指捏合轨道相机。
* `@ogre-wm/sdk/adapters/react`（`mountOgreForReact`）与 `@ogre-wm/sdk/adapters/vue`（`mountOgreForVue` / `createOgreVueDirective`）：无额外运行时依赖之框架生命周期挂载封装，支持 `onCanvasReplaced`、`createFallbackCanvas` 与 `session.canvas` 同步；默认 DOM 替换具交易性，当 WebGPU 与 WebGL 2 双重初始化失败、`onCanvasReplaced` / `onReady` 抛错或 `dispose()` 时皆会自动还原原 `<canvas>` 并通知 ref 拥有者，避免孤儿节点或框架卸载冲突；若使用自定义 `createFallbackCanvas`，其生命周期与回滚由调用端负责。
* `@ogre-wm/sdk/worker`（`OgreOffscreenWorkerClient`、`supportsOffscreenCanvas`）与 `@ogre-wm/sdk/worker-host`（`attachOgreWorkerHost`）：将 `OffscreenCanvas` 转交专用 Web Worker 运行 `WasmOgreEngine.create_with_offscreen_canvas` 渲染循环。
* `@ogre-wm/sdk/xr`（`WebXrController`）：封装 `immersive-vr` / `immersive-ar` WebXR 会话侦测与生命周期控制。

---

## 二、 移动端原生接口（`ogre-mobile`）

### 1. iOS（Swift / SPM `OgreMobile`）
通过根目录 [Package.swift](../Package.swift) 与 C 头部 [OgreMobile.h](../apps/mobile-shell/ios/OgreMobile.h) 提供 `OgreMetalView` 与 `OgreMobileEngine`（Metal 后端）：
* 生命周期与视口：`attach(view:width:height:)`、`pause()`、`resume()`、`detachSurface()`、`resize(logicalWidth:logicalHeight:dpr:)`。
* 相机与交互：`orbitCamera(deltaYaw:deltaPitch:zoomDelta:)`、`pickScreenPoint(normX:normY:)`、`onFrameStats`、`onEntityPicked`。
* 资产与渲染：`loadGltf(data:)`、`pendingImageCount()`、`replaceTextureRgba(...)`、`loadOgreMaterial(script:)`、`loadOgreCompositor(script:)`、`loadOgreParticle(script:x:y:z:materialId:)`、`loadHdrEnvironment(data:)`、`loadKtx2Texture(data:)`、`setEnvironmentPreset(_:)`、`setCompositorV2(...)`（Skybox / MSAA 4x / Dual Kawase Bloom）、`setGpuProfiling(_:)`、`gpuTimings()`（`GpuTimings`）、`residentAssetBytes()`、`playAnimation(clipIndex:blendDurationSec:)`、`setDebugDraw(wireframeAabb:lightGizmos:)`、`gcGpuResources()`。

### 2. Android（Kotlin / JNI `:ogre-sdk` 多 ABI `.aar`）
通过 `org.ogrewm.mobile.OgreSurfaceView`（[OgreSurfaceView.kt](../apps/mobile-shell/android/ogre-sdk/src/main/java/org/ogrewm/mobile/OgreSurfaceView.kt)）经由 [android_jni.rs](../crates/ogre-mobile/src/android_jni.rs) 绑定 `ANativeWindow*` 与单一后端顺序探测（Vulkan 优先、OpenGL ES 3.0 降级）：
* 完整对齐上述生命周期（`onActivityPause` / `onActivityResume` / `releaseEngine`）、触摸与拾取（`onEntityPicked` / `pickScreenPoint`）、环境、Compositor 与剖析（`setEnvironmentPreset` / `setCompositorV2` / `setGpuProfiling` / `getGpuTimings` / `getResidentAssetBytes` / `playAnimation` / `playSkeletonAnimation`）、glTF 与贴图替换（`loadGltf` / `loadGltfWithTextures` / `pendingImageCount` / `replaceTextureRgba` / `loadHdrEnvironment` / `loadKtx2Texture`）、OGRE 脚本（`loadOgreMaterial` / `loadOgreCompositor` / `loadOgreParticle`），以及 `setDebugDraw` 与 `gcGpuResources`。

---

## 三、 程序化渲染、独立物理插件与可选 KTX2 转码（v1.1.0 – v1.3.0）

* **程序化渲染**：请参阅 [TypeScript SDK 指南](../packages/sdk/README.zh-Hans.md) 中的 `MeshRenderer`、`FramePacer`、`CharacterAppearance`、`EquipmentSlots` 和 `ParadeRing`。
* **独立物理插件（`ogre-physics-rapier`）**：[crates/ogre-physics-rapier](../crates/ogre-physics-rapier/src/lib.rs) 基于纯 Rust `rapier3d 0.36` 实现 `ogre_core::PhysicsWorld`，提供 `RapierPhysicsWorld`、`ColliderShape`（`Cuboid` / `Ball` / `CapsuleY`）、`add_static_ground`、`add_shaped_body`、`raycast` 与 `sync_to_scene`，零 WASM 膨胀。
* **可选 KTX2 Zstd 转码（`ogre-assets` Feature `ktx2-transcode`）**：启用 `--features ktx2-transcode` 后可使用 `TextureData::from_ktx2_bytes_transcoded(bytes, Ktx2TranscodeTarget)` 安全流式解压 Zstd 超压缩 KTX2（受 64 MiB `MAX_KTX2_UNCOMPRESSED_BYTES` 炸弹限额保护）。
* **框架最小启动样板**：请参阅 [examples/react-starter](../examples/react-starter/README.md)、[examples/vue-starter](../examples/vue-starter/README.md) 与 [examples/nextjs-starter](../examples/nextjs-starter/README.md)，以及教程 [05 v1.3.0 高级渲染、GPU 剖析与 Rapier 物理](tutorials/05-v130-rendering-profiling-physics.zh-Hans.md)。

---

## 四、 资产导入预算与 glTF 2.0 支持矩阵

1. **单次导入与引擎常驻资源预算（分配前 Preflight 验证）**：
   * 引擎常驻累计上限：WASM 与移动端引擎实例默认跨重复／并行导入共用 `256 MiB` 常驻资产预算（可通过 `setResidentAssetBudgetBytes` 调整），并通过 `load_gltf_from_slice_with_budget` 于解析阶段即联合限制剩余预算，同步计入节点、节点名称、实体、材质、网格元数据与内嵌图像头部；引擎级活体节点上限 `65,536`、活体骨架上限 `256`。
   * Radiance `.hdr`：默认解码预算 `64 MiB`（`DEFAULT_HDR_MAX_DECODED_BYTES`），支持通过 `parse_radiance_hdr_with_budget` 自定义上限；截断或超额文件于零像素分配前即拒绝。
   * glTF 2.0 / `.glb`：顶点上限 `2,000,000`、索引上限 `6,000,000`、总解码预算 `128 MiB`、内嵌图像总编码上限 `128 MiB`、节点数上限 `65,536`、阶层深度上限 `16,384`、实例化实体上限 `65,536`、单 Primitive Morph Targets 上限 `64`、骨架上限 `256`、单骨架关节上限 `64`（与 GPU `MAX_SKIN_JOINTS` 一致）、动画上限 `1,024`、动画频道上限 `65,536`、关键帧上限 `1,000,000`；多骨架动画采稀疏 `SkinAnimationTable` 保存（$O(\text{skins} + \text{targeted channels})$），避免平方级内存成长。
   * OGRE 二进制 `.mesh`：Submesh 上限 `256`、累计顶点 `2,000,000`、索引 `6,000,000`、解码字节 `128 MiB`，共用顶点依各 Submesh 实引用索引压缩。
   * 浏览器与移动端解码贴图预算：单边上限 `4096 px`、单张上限 `4096 x 4096` 像素、引擎累计解码 RGBA 上限 `128 MiB`；Web 端默认仅接受可头部预检之 PNG / JPEG / WebP / GIF 格式（未知格式须显式打开 `allowUnknownImageFormats: true`），头部损毁或截断时于调用解码器前即 Fail-Closed 拒绝；移动端 iOS / Android 于锁内解码前即原子预扣预算，避免并行解码超配峰值内存。
2. **glTF 2.0 功能支持与明确拒绝项目**：
   * **完整支持**：选定场景（`default_scene` 或首个场景）父优先层级、独立默认 PBR 材质、`KHR_materials_clearcoat`、`KHR_materials_unlit`、四贴图槽位独立 `KHR_texture_transform`（有效坐标集仅限 `TEXCOORD_0`，其他 UV 坐标选择会明确拒绝）（Offset / Scale / Rotation）、显式顶点 `TANGENT`（13-bit 八面体封装维持 WebGL 2 16 属性上限）、sRGB / Linear 内嵌 PNG / JPEG / WebP 纹理、`Triangles` / `TriangleStrip` / `TriangleFan` 拓扑、多骨架稀疏隔离固定槽位动画（`LINEAR` 与 `STEP` 插值）与单骨架指定播放（`playSkeletonAnimation`）。
   * **明确拒绝（返回结构化错误而非静默损毁或错误变形）**：循环或多重父节点图、超过 64 关节之骨架或具非零权重之越界关节索引、`Points` / `Lines` / `LineLoop` / `LineStrip` 拓扑、`CUBICSPLINE` 插值、非关节节点变换动画与 Morph 权重动画。
3. **WebGPU 降级、部分导入语义与移动端线程契约**：
   * `OgreRoot.create` 与 `attachOgreWorkerHost` 区分 `[pre_surface]` 与 `[post_surface]` 失败：未触碰画布之预表面失败可直接于原画布（包含脱离 DOM 画布）复用启动 WebGL 2；仅于画布遭 WebGPU 锁定时通过 `createFallbackCanvas` / 交易式原地 DOM 替换或 `fallback_required` 切换新画布。若默认 DOM 替换后 WebGL 2 亦失败，`OgreRoot.create` 会立即还原原 `<canvas>` 并将该画布标记为 WebGPU 已污染，确保后续重试不会直接于已污染画布切换不同上下文模式；严格 `preferredBackend: "webgpu"` 绝不降级。
   * Web 端 `loadGltfWithTextures` 默认在 `strictTextures: true` 失败时通过稳定 `import_id` 运行所有权回滚（`rollback_gltf_import`），真实释放该次导入且未被其他活体实体共用之节点、实体、CPU / GPU 网格、材质、纹理与骨架（保留其他已导入对象之稳定 ID，且仅在资源确实释放后才扣减常驻资产与解码纹理预算）；亦可改用 `loadGltfWithTexturesDetailed` 查看完整成功／失败贴图清单。
   * Android `OgreSurfaceView`（`nativeLock` + `engineGeneration`）与 iOS `OgreMobileEngine`（`NSLock`）均支持可选 `strictTextures` 参数（失败返回 `-2`、引擎销毁中止返回 `-1`），强制单边 `4096 px` 与锁内预扣之累计 `128 MiB` 解码预算；移动端 `strictTextures` 属**非交易性**回报（几何提交后仅回报错误码，不自动回滚已提交之原生场景节点）。
