# OgreWM 项目路线图与实施计划

[English](ROADMAP.en.md) · [繁體中文](ROADMAP.md) · **简体中文**　|　[文档目录](README.zh-Hans.md)

本文档记录 OgreWM（Rust `wgpu` 内核 + TypeScript SDK）从架构骨架至 v1.0 完整交付的里程碑状态、交付项目与验证记录。

## 动画角色和大型地图的下一轮浏览器工作

本地 SDK 根据绘制数量和指令稳定性选择 WebGPU 提交方式。共用几何体的角色可以合并蒙皮计算，保留各自的动作。关节更新跳过尾部未使用的数据。可用 `root.frameBudget.startProfiling()` 记录主机各阶段耗时，GPU 时间戳另行测量。

WebGPU 最多可筛选 32 组连续、边界已确认在单位立方体内的不透明刚性绘制，每组至少 128 个实例，共计 2,048 至 16,384 个。局部更新只重新计算涉及的绘制范围，镜头变化则重新检查全部。阴影和拾取保留原始数据。其他场景沿用普通绘制路径。可用 `node scripts/verify-packed-web.mjs --indirect "$PREVIOUS" "$CURRENT"` 比较两个已验证的软件包。

模拟更新速度比画面慢时，网页可用 `root.setSceneReuse(true)`，Rust 可用 `renderer.set_scene_reuse(true)`。完全相同的刚性场景能保留 HDR 结果和泛光，每帧仍会合成及显示。分别记录 `lastSceneReused()` 和绘制次数，并以连续移动镜头或动画测量完整绘制的耗时。执行 `node scripts/verify-packed-web.mjs "$CURRENT"`，用打包后的 SDK 检查变换、相机、材质、背景色、合成器、尺寸和可见性变化。

共享蒙皮网格保留所有非零关节权重的顺序与数值。相邻计算工作组会为不同角色读取同一组源顶点。WebGPU 在调度上限允许时每组处理 32 个顶点。Metal 默认每组 64 个，可通过 `ogre-render/metal-crowd-32` 试用每组 32 个。两个后端在调度上限不足时均使用每组 64 个。刚性场景可选用 Cargo 功能 `ogre-render/native-paint`，在 Metal 与 Vulkan 启用网页版的颜色合批。只有连续且不透明、网格、阴影设置、纹理和其他材质字节都相同的实例可合并。分别比较原生绘制次数、回读画面、显示帧距和 GPU 完成时间。保持渲染目标精度、抗锯齿及后期效果一致。

WebGL 2 在仅有刚性网格的场景精简顶点输入。刚性网格的深度绘制仅读取位置和变换，不透明物体和颜色合批另读取法线、UV 和颜色。骨骼、显式切线或位移权重保留完整输入。写入共享缓冲区后会使相关网格的分类失效。

选用 `native-shadow-batch` 时，只有不会变化且无骨架的网格才会在逐字节比对一致后共享缓冲区。暂存上限为 8 MiB 及 2,048 条。深度绘制只合并相同几何与阴影分区的实例，不修改主绘制的数据。若同时启用 `native-paint`，由颜色合批管理绘制范围。这两个选项应独立测量。本机 14 个角色的测试在不同模拟器上结果不一，默认关闭。

顶点流接口完成形变目标的绑定后，WebGPU 可以为已预处理的大型投影网格另建阴影索引。Metal 和 Vulkan 原生程序可选用 `ogre-render/depth-locality`。引擎按每 64 个三角形估算顶点读取次数，全网格预计减少至少 5% 才保留重排结果。三角形方向、重复图元、顶点编号和彩色绘制顺序均保持原样。每份符合条件的共享网格会为三角形的每个角多用一个 32 位索引。估算值不能预测 FPS，启用前应比较分配容量、加载时间、阴影耗时和整帧间隔。

分析 Vulkan 时应同时检查各阶段的样本数。部分模拟器会为同一次计算的开始和结束记录相同时间。在支持的 Android 设备上，引擎改用命令编码器的时间戳覆盖这段工作，无需额外的绘制阶段或 CPU 等待。缺少读数或读数相同，均无法判定计算耗时为零。

### 测量场景更新、索引容量和排队时间

* 物体移入或移出视野时，可以只复查移动的物体。相机或场景结构改变时，仍需重新查询。新版桥接接口在成功设置单一变换属性后省去返回数组的开销。
* 网页版启用 `ogre-render/compact-indices`，原生应用可以自行开启。符合条件的网格使用 16 位索引，保留三角形顺序。计算用的顶点流、超过 65,535 个顶点或含无效索引的网格仍用 32 位。加载后比较 `resources().indexBytes` 和 `equivalentIndexBytes32`，或调用 `PbrRenderer::index_buffer_stats()`。实际容量包括对齐所需的空间，共用缓冲区只计一次。
* 刚性网格的顶点和索引各不超过 192 个时，阴影绘制可在 UV 或法线的接缝处共用顶点。上传时逐位比较位置、关节、权重和形变数据。只有引用的不同索引数量至少减少 25% 时才启用。主画面索引和三角形顺序不变。额外的阴影缓冲区使用相同的索引宽度，所有实例共用。修改共享顶点流时会清除派生索引和已录制的绘图命令。运行 `node scripts/verify-packed-web.mjs --casters "$ARCHIVE"` 可比较立方体的直接绘制和录制命令所绑定的索引。原生应用可选用 `ogre-render/native-caster-seams` 做实验，会一并启用共享着色功能。Vulkan 模拟器实测较慢。
* 创建原生离屏目标后，可用 `set_capture_latency(n)` 限制等待完成的提交数量。设为 0 时由驱动程序调度，1 至 64 可能让渲染线程等待。调整尺寸或更换目标会重置上限。总耗时包括最后一次等待，实际显示帧间隔单独测量。

| 优先级 | 下一步 | 验收方法 |
| --- | --- | --- |
| P0 | 在固定模拟步数下回放一分钟的建造、存档和相机操作，按帧对齐主机和 GPU 记录。 | 对比每次存档、收入和队列，报告各阶段 P95、P99 以及超过 25 和 50 ms 的次数。 |
| P0 | 在多款 GPU 上比较四种提交方式和后处理成本。 | 固定分辨率、采样、光照和阴影，交替执行顺序。列出主绘制和后处理的有效时间戳数量及延迟。 |
| P1 | 进一步压缩关节槽位内部的空白，跟踪每次实际上传量。 | 用 14 组独立骨架核对姿势、花纹、倒影和阴影，检查两个后端的长帧。 |
| P1 | 测量多网格剔除在不同可见比例下的成本。 | 在移动相机和局部编辑下核对画面与拾取，确认何时直接绘制更快。 |
| P1 | 在多层园区验证快照导入和增量更新。 | 编辑后保留坐标和对象 ID，使用已授权地图核对弯轨、斜坡、水面和步道。 |

---

## 一、 里程碑完成总览

| 里程碑 | 内核范畴 | 状态 |
| :--- | :--- | :--- |
| **Milestone 0** | Monorepo 骨架、ADR、基础 DOD 场景图与 CI | 已完成 |
| **Milestone 1** | Web 真实 GPU 渲染闭环、双 WASM 包瘦身（209.2 KB gzip）与 Orbit 相机 | 已完成 |
| **Milestone 2** | Cook-Torrance GGX PBR、纹理与 KTX2、Shadow Map、glTF 阶层与蒙皮、OGRE `.material`/`.mesh.xml`/`.scene` | 已完成 |
| **Milestone 3** | 移动端 Surface 生命周期状态机、Swift/Kotlin SDK、SPM `Package.swift`、iOS XCFramework 与 Android `.so` 交叉编译 | 已完成 |
| **Milestone 4** | Compositor 后处理（ACES / Bloom / FXAA）、GPU Instancing、Playground & Inspector、Release CI 与基准报告 | 已完成（v0.1.0 本地提交） |
| **Phase 2 (v0.2.0)** | GPU 硬件骨骼蒙皮动画、Split-Sum HDRI IBL + BRDF LUT、KTX2 硬件压缩纹理、3D 射线拾取与移动端 API 对齐 | 已完成（v0.2.0 本地提交） |
| **v0.3.0** | 移动端交互 HUD 对齐、多 ABI Android `.aar` 打包、React / Vue 组件封装与本机包发布预演 | 已完成（v0.3.0 本地提交） |
| **v0.4.0** | Cascaded Shadow Maps（CSM）、高级 PBR（Clearcoat / Double-Sided / Morph Targets / Inverse-Transpose Normal）、GPU 资源生命周期 GC 与 LOD | 已完成（v0.4.0 本地提交） |
| **v0.5.0** | OGRE `.skeleton`/`.particle`/`.compositor` 扩充、`OffscreenCanvas` Worker、可选物理接口与可视化调试层 | 已完成（v0.5.0 本地提交） |
| **v0.6.0** | 多骨架动态偏移 GPU 蒙皮、glTF 内嵌纹理自动解码桥接 + `KHR_materials_clearcoat`、`cast_shadows` 过滤与 CSM 级联平滑混合 | 已完成（v0.6.0 本地提交） |
| **v0.7.0** | OGRE 统一语法词法器、移动端 v0.5/v0.6 API 全对齐与调试 HUD、`OffscreenCanvas` Worker 真机引擎与版本同步脚本 | 已完成（v0.7.0 本地提交） |
| **v0.8.0** | 综合压力基准测试、完整文档同步、`MIGRATION_FROM_OGRE.md` 与三端真机最终稽核 | 已完成（v0.8.0 本地提交） |
| **v0.9.0** | Release Candidate 硬化：glTF sRGB / Linear 修正、移动端贴图解码闭环、复合 `.glb` 与 Worker E2E、CI / Release 与包封装修复 | 已完成（v0.9.0 本地提交） |
| **v1.0.0** | SemVer API 冻结、跨平台 Release 永久资产挂载、开源仓库标准化与 GitHub 首次公开推送 | 已完成（v1.0.0 正式发布） |
| **v1.0.1** | 三轮全栈深度稽核修复（解析器安全边界、WGSL 一致性与 `NaN` 防护、GPU GC 修正、iOS / Android 内存与手势硬化、Node 24 CI） | 已完成（v1.0.1 正式发布） |
| **v1.0.2** | 阶段 A 生态分发闭环：远程 SwiftPM `Package.swift`（修正根目录 XCFramework 压缩格式与 SHA-256 校验）、Android `maven-publish`（GitHub Packages）、npm 专用 README 与四端安装文档 | 已完成（v1.0.2 正式发布） |
| **v1.0.3** | 外部深度检讨全量硬化：HDR 零配置验证与 64 MiB 预算、Binary Mesh 总额度与压缩、glTF 父优先层级／多骨架隔离／独立默认材质／拓扑转换、并行贴图批量隔离、Worker 降级与状态机、390 px 响应式接口、JSON 射线拾取、Android / iOS 原生线程契约与锁定可重现发布 | 已完成（v1.0.3 正式发布） |
| **v1.0.4** | v1.0.3 复审硬化：glTF／场景图／骨架全链路迭代化与分配前预算（含解码前图像头部验证）、WebGPU 前置设备请求与双路径新画布自动降级、Worker 交易式初始化、`strictTextures` 明确语义、Android 世代防护、iOS 中止回报与多骨架稳定动画槽位 | 已完成（v1.0.4 正式发布） |
| **v1.0.5** | v1.0.4 复审收敛：React / Vue 降级画布重新绑定与卸载还原、稀疏 `SkinAnimationTable` 与 64 关节强制边界、预表面脱离画布复用、引擎 256 MiB 常驻预算、Fail-Closed 贴图头部与严格子树回滚、Lavapipe 串行 GPU CI 与精确 SHA Release 门槛 | 已完成（v1.0.5 正式发布） |
| **v1.0.6** | v1.0.5 复审收敛：解析期联合预算与元数据计费、WASM 墓碑槽位与 `import_id` 所有权真实回滚、双重失败交易式画布还原与已污染画布追踪、原生 iOS / Android 锁内预扣与 Web 未知图像格式 Fail-Closed、独立 macOS CI 工作流与原子化 Release 发布 | 已完成（v1.0.6 正式发布） |
| **v1.1.0** | 程序化渲染管线：`@ogre-wm/sdk/procedural`、`MeshRenderer`、`FramePacer`、WebGPU 预蒙皮姿势复用、镜头偏移、`setNodeTransforms`、`seekAnimation` 与 `CharacterAppearance` | 已完成（v1.1.0） |
| **v1.2.0** | 阶段 B 渲染品质升级：HDRI Skybox 通道、多级 Dual Kawase Bloom、可选 MSAA 4x（WebGL 2 安全降级 1x）、聚光灯透视阴影、glTF `KHR_materials_unlit` / `KHR_texture_transform` / 显式 `TANGENT` 与可选 `ktx2-transcode`（Zstd） | 已完成（v1.2.0 本地验证） |
| **v1.3.0** | 阶段 C 性能剖析与生态扩充：跨平台 GPU `TIMESTAMP_QUERY` 耗时分析（Web / iOS / Android）、SSIM 黄金图像 GPU 回归测试、独立 `ogre-physics-rapier` 物理插件与 React / Vue / Next.js 启动样板 | 已完成（v1.3.0 本地验证） |

> 项目策略记录：`v0.1.0` 至 `v0.9.0` 全部于本机完成开发、封版与三端真机验证，并于 `v1.0.0` 正式冻结公开 API 后统一推送至 GitHub 与激活 CI / Pages / Release。

---

## 二、 各阶段实际交付明细

### Milestone 1（M1）：Web 端真实 GPU 渲染闭环（已完成）
1. `ogre-render` 完成 `PbrRenderer`：`wgpu::Surface`、Depth Texture、`GpuMesh` / `GpuTexture` 资源池与动态对齐 Uniform Buffer。
2. 实现双 WASM 包构建（[build-wasm.sh](../scripts/build-wasm.sh)）：纯 WebGPU 轻量包压缩后 **209.2 KB gzip**（低于 400 KB 门槛），WebGL 2 降级包按需动态加载。
3. `@ogre-wm/sdk` 完成 `OgreRoot.create` 双包自动加载与 `OrbitCameraController`（鼠标拖曳、滚轮缩放、移动端双指捏合）。

### Milestone 2（M2）：现代 PBR 资产管线与 OGRE 资产兼容层（已完成）
1. `ogre-assets` 移除 `gltf` 默认软件图像编解码依赖，实现 KTX2 头部解析器、程序纹理生成、glTF 2.0 完整节点阶层与蒙皮动画（`Skeleton` / `AnimationClip`）。
2. 扩充 OGRE 资产兼容器：`.material` 支持 `texture_unit`、`scene_blend`、`alpha_rejection`、`depth_write`；添加 `.mesh.xml` 与 DotScene `.scene` 解析器。
3. `ogre-render` 升级 [pbr.wgsl](../crates/ogre-render/src/shaders/pbr.wgsl) 为完整 Cook-Torrance GGX BRDF、多光源数组（最多 4 盏）、进程半球 IBL、切线空间法线贴图与 3x3 PCF 方向光阴影贴图（[shadow.wgsl](../crates/ogre-render/src/shaders/shadow.wgsl)）。

### Milestone 3（M3）：移动端原生渲染闭环（已完成）
1. `ogre-mobile` 实现 `SurfaceLifecycleState` 状态机（`Detached` / `Attached` / `Paused`）与 `raw-window-handle` 原生窗口绑定（iOS `UiKitWindowHandle`、Android `AndroidNdkWindowHandle`），并通过 15 轮连续背景暂停 / 恢复 / 旋转 / 卸载单元测试。
2. 完成 Swift（[OgreMetalView.swift](../apps/mobile-shell/ios/OgreMetalView.swift)）、C 头部（[OgreMobile.h](../apps/mobile-shell/ios/include/OgreMobile.h)）、SPM（[Package.swift](../Package.swift)）与 Kotlin（[OgreSurfaceView.kt](../apps/mobile-shell/android/ogre-sdk/src/main/java/org/ogrewm/mobile/OgreSurfaceView.kt)）触摸手势与生命周期封装。
3. 本机实测产出 `OgreMobile.xcframework`（arm64 真机 + 仿真器）与 Android `arm64-v8a/libogre_mobile.so`。

### Milestone 4（M4）：Ogre-Next 高级管线与开源发布基建（已完成）
1. 实现声明式 Compositor 管线（[compositor.rs](../crates/ogre-render/src/compositor.rs) 与 [postprocess.wgsl](../crates/ogre-render/src/shaders/postprocess.wgsl)）：HDR 离屏着色、Bloom、FXAA 与 ACES Filmic Tone Mapping。
2. 实现 GPU Instancing 批量器（`VertexStepMode::Instance`）与视锥裁剪（`Frustum` / `Aabb`），50,000 节点单帧 CPU 处理仅 0.987 ms。
3. 完成交互式 Web Playground 与 Scene Graph Inspector（[index.html](../apps/web-demo/index.html) / [main.ts](../apps/web-demo/src/main.ts)）。
4. 完成 CI 体积预算卡关（[ci.yml](../.github/workflows/ci.yml)）、Tag 自动发布工作流（[release.yml](../.github/workflows/release.yml)）与实测基准报告（[BENCHMARKS.md](BENCHMARKS.zh-Hans.md)）。

### Phase 2（v0.2.0）：GPU 硬件蒙皮、Split-Sum IBL 与射线拾取（已完成）
1. 实现 64 关节 GPU 骨骼蒙皮管线（`Vertex` 56 bytes、`SkinUniform` 4096 bytes）、`AnimationPlayer` 双片段 Cross-Fade 与 Metal 离屏蒙皮像素回归测试。
2. 实现零依赖 Radiance `.hdr` 解析器、5 层预滤波环境贴图与 64x64 GGX BRDF LUT（[ibl.rs](../crates/ogre-render/src/ibl.rs)），以及 KTX2 Level-Index 与 BC7 / ETC2 / ASTC 硬件压缩纹理上传。
3. 完成 3D 射线拾取（`Camera::screen_point_to_ray` / `SceneManager::pick_entity_at_screen`）与 Web / iOS / Android 三端 API 对齐。

---

## 三、 后续本机开发计划（v0.3.0 至 v1.0.0）

### v0.3.0：移动端交互 HUD、多 ABI `.aar` 与框架封装（本地验证）
1. iOS（SwiftUI）与 Android（Kotlin）Demo App 补齐交互控制面板（HDRI 环境切换、动画 Cross-Fade、屏幕点击拾取回馈、即时 FPS 与 Draw Call 统计）。
2. Android 扩充为标准 `.aar` 库打包（含 `arm64-v8a` + `armeabi-v7a` 且维持 `16 KB` 分页对齐）。
3. Web 添加 React / Vue 轻量组件封装示例与本机 `npm pack` 包结构验证。

### v0.4.0：高级渲染品质与大规模场景管理（本地验证）
1. 实现方向光 Cascaded Shadow Maps（CSM）与聚光灯阴影贴图。
2. 实现 PBR Clearcoat、Double-Sided 材质、Morph Targets 与非均匀缩放法线矩阵（Inverse-Transpose）。
3. 实现 GPU Mesh / Texture / Material 动态卸载与参考计数 GC、LOD 自动切换与可选 KTX2 BasisU / Zstd 独立转码模块。

### v0.5.0：OGRE 生态深度兼容、多线程与调试层（本地验证）
1. 扩充 OGRE `.skeleton`、`.particle` 与 `.compositor` 脚本支持。
2. 添加 Web `OffscreenCanvas` + Web Worker 背景渲染、WebXR 视口接口与可选物理桥接（Feature Gate）。
3. 实现 Wireframe / AABB / Skeleton 可视化调试绘制层与 GPU Pass 耗时统计。

### v0.6.0：多骨架动态偏移蒙皮、glTF 贴图桥接与 CSM 平滑混合（已完成）
1. 升级 `u_skin` 为动态偏移多骨架调色板（槽位 `1..N`），并通过 Metal 离屏双骨架独立变形回归测试。
2. 实现 glTF `KHR_materials_clearcoat` 提取与零 WASM 解码膨胀之内嵌图像原生解码替换（`loadGltfWithTextures` / `replace_texture_rgba`）。
3. 添加 `set_entity_cast_shadows` 阴影投射过滤与 CSM 级联边界 15% 平滑混合。

### v0.7.0：OGRE 统一词法器、移动端全对齐与 OffscreenCanvas Worker（已完成）
1. 创建大括号感知串流词法器 [ogre_lexer.rs](../crates/ogre-assets/src/ogre_lexer.rs)，使 `.material` / `.particle` / `.compositor` 同步支持单行与多行语法。
2. 移动端（C-ABI / JNI / Swift / Kotlin）全面补齐 Debug Draw、OGRE Compositor / Particle、GPU GC 与 iOS / Android HUD `AABB` 切换按钮。
3. 完成 `PbrRenderer::from_offscreen_canvas`、`attachOgreWorkerHost`、扩充版 Web Playwright E2E 与跨语言版本同步脚本 [sync-version.sh](../scripts/sync-version.sh)。

### v0.8.0：综合压力基准、文档全面同步与三端真机稽核（已完成）
1. 添加 [bench_v08_stress.rs](../crates/ogre-render/examples/bench_v08_stress.rs) 完成 50,000 节点 LOD、16 骨架、10,000 粒子、1,000 实体射线拾取与 Metal 离屏全管线实测。
2. 添加 [MIGRATION_FROM_OGRE.md](MIGRATION_FROM_OGRE.zh-Hans.md) 并全面同步 `README.md`、`docs/API.md`、`docs/ARCHITECTURE.md`、`docs/BENCHMARKS.md` 与 `CHANGELOG.md`。
3. 通过 Rust、双 WASM、TypeScript、`npm pack`、WebGPU / WebGL 2 E2E、iOS Simulator Metal 与 Android Emulator Vulkan 三端真机稽核。

### v0.9.0：Release Candidate 硬化与 CI / 封装就绪（已完成）
1. 修正 glTF 内嵌纹理索引与 sRGB / Linear 色彩空间分类，并补齐 iOS CoreGraphics 与 Android BitmapFactory `loadGltfWithTextures` 解码闭环。
2. 补齐含真实内嵌 PNG 与 Clearcoat 之复合 `.glb` 浏览器 E2E 上传测试，以及 `attachOgreWorkerHost` 生命周期单元测试。
3. 修复 CI / Release 工作流（Lavapipe、双 ABI Android `.aar`、crate 内部版本依赖、`cargo doc` 零警告与干净 `npm pack` tarball）。

### v1.0.0：API 冻结、开源标准化与 GitHub 首次公开发布（已完成）
1. 冻结 SemVer 1.0.0 公开 API（`ogre-core`、`ogre-assets`、`ogre-render`、`@ogre-wm/sdk`、C-ABI / Swift / Kotlin），补齐 crates.io `readme`/`keywords`/`categories` 与 `SECURITY.md` / Issue / PR 模板。
2. 升级 `release.yml` 自动创建 GitHub Release 并永久挂载 `OgreMobile.xcframework.zip`、`ogre-sdk-release.aar` 与 `ogre-wm-sdk-1.0.0.tgz`。
3. 清除全部文档中之本机绝对路径为 GitHub 相对链接，通过三端真机与自动化终审并推送至 GitHub 公开仓库。

---

## 四、 后 v1.0 演进计划（v1.0.1 至 v1.3.0）

### v1.0.1：全栈深度稽核与安全硬化（已完成）
1. 完成 Rust 解析器溢出 / OOM / 循环骨架防护、WGSL 一致性与 `safe_normalize` 修正、按需上传 GPU 资源 GC 修复，以及 iOS `DisplayLinkProxy` 与 Android 多指手势 / 非预乘 Alpha 硬化。
2. 全工作流升级至原生 Node 24 Actions 与 `wasm-pack v0.15.2`，消除全部 Node 20 警告，达成 `CI`、`Pages` 与 `Release` 全绿。

### v1.0.2：阶段 A 生态分发闭环（已完成）
1. 添加 [package-ios-xcframework.sh](../scripts/package-ios-xcframework.sh) 修正 `OgreMobile.xcframework.zip` 顶层目录结构（使 `OgreMobile.xcframework/Info.plist` 位于压缩档根目录），并将 [Package.swift](../Package.swift) 切换为远程 `.binaryTarget(url:checksum:)` 通过真实 `swift package resolve` 验证。
2. 为 Android `:ogre-sdk` 补齐 `maven-publish`（含 `sourcesJar`、MIT POM 与 GitHub Packages Maven Registry 自动发布），并为 `@ogre-wm/sdk` 添加专用 [packages/sdk/README.md](../packages/sdk/README.zh-Hans.md)。
3. 验证 `ogre-core`、`ogre-assets` 与 `ogre-render` crates.io 封装预演，并于 `README.md` 补齐 CI / Pages / Release 状态徽章与四端标准安装指南。

### v1.0.3：安全硬化、glTF / Worker 正确性与可重现发布（已完成）
1. 完成外部深度检讨全部 13 项修补与 iOS 原生线程契约同步：HDR 64 MiB 预算与零配置扫描线预验证、Binary Mesh 共用顶点压缩与总额度、glTF 选定场景父优先层级／多骨架动画隔离／`STEP` 插值／独立默认材质／`TriangleStrip` 与 `TriangleFan` 展开，以及并行 glTF 内嵌贴图批量隔离与释放保护。
2. 修正 Offscreen Worker `auto` 降级至 WebGL 2 与生命周期状态机、`OgreRoot` 真实后端回报与明确失败接口、结构化 JSON 射线拾取，以及 320 / 390 / 430 px 响应式行动 Playground。
3. 纳入 `Cargo.lock` 版控、全面采用 `--locked` 与 `npm ci`、钉选 GitHub Actions Commit SHA 与 Rust `1.100.1`、激活 `wasm-pack` SHA-256 校验与 `release.yml` Checksum Fail-Closed 保护。

### v1.0.4：复审全量硬化与多骨架契约完备（已完成）
1. 将 glTF 导入器、场景图世界矩阵与骨架解析全面迭代化，并在配置与解码前完成 Accessor / Sparse / 索引展开 / 图像头部尺寸预算检核。
2. 调整 WebGPU 设备初始化顺序先于 Surface 创建，并于 Window 与 Worker 双路径补齐 `auto` 新画布自动降级至 WebGL 2（严格 `webgpu` 不降级）。
3. 落实 Worker 交易式初始化与 `strictTextures` 严格语义，补齐 Android `engineGeneration` 防护、iOS 中止回报与多骨架 1 对 1 动画槽位及 `playSkeletonAnimation` 接口。

### v1.0.5：适配器降级生命周期、稀疏动画表、常驻预算与精确 SHA 发布门槛（已完成）
1. 修复 React / Vue 适配器于后期画布降级后事件与尺寸脱钩，添加 `onCanvasReplaced`、`session.canvas` 与默认 DOM 替换卸载还原；同步支持预表面未触碰画布（含脱离 DOM 画布）直接复用启动 WebGL 2。
2. 将多骨架动画表重构为稀疏 `SkinAnimationTable` 消除 256 × 256 平方级内存成长，强制 64 关节 GPU 调色板与非零权重索引验证，并于 WASM 与移动端导入 256 MiB 常驻资产预算、支持格式 Fail-Closed 头部预检与 `strictTextures` 子树自动回滚。
3. 强化 GPU CI 输出实际 `wgpu::AdapterInfo`、以 `OGRE_REQUIRE_GPU_TESTS=1` 禁止静默略过并串行运行 Lavapipe 测试，且于 `release.yml` 纳入完整 Rust／Lavapipe／macOS Metal 精确 SHA 发布门槛。

### v1.0.6：所有权真实回滚、交易式画布还原、原生锁内预扣与原子化发布（已完成）
1. 添加 `load_gltf_from_slice_with_budget` 与元数据完整计费，并于 WASM 导入 `GltfImportRecord`、墓碑槽位与尾部回收，让严格失败回滚、0 根节点导入与祖先删除皆真实释放未共用 CPU / GPU 资源、骨架与精确常驻字节。
2. 实现 `OgreRoot.create` 双重失败交易式画布还原、`WeakSet` 已污染画布追踪，以及 React / Vue 适配器 `onReady` / `onCanvasReplaced` 抛错与中途 `dispose()` 清理及 ref 还原通知。
3. 补齐 iOS / Android 锁内解码前原子预扣、Web 未知图像格式 Fail-Closed 默认策略；将 macOS CI 拆分至独立 `macos-ios.yml` 消除与正式 Release 的 Mac Runner 争用，并将 `release.yml` 升级为全平台验证全数通过后才发布之原子流程。

### v1.1.0：程序化渲染管线、`MeshRenderer` 与 WebGPU 性能优化（已完成）
1. 添加 `@ogre-wm/sdk/procedural` 零依赖程序化场景图、叠加动画、阻尼弹簧、`TwoBoneIK` 与 `ParadeRing`，并于双 WASM 导出 `MeshRenderer` 流式接口与 `FramePacer` 帧调度。
2. 实现 WebGPU Compute 预蒙皮姿势复用、`ShiftedPerspective` 镜头偏移、`setNodeTransforms` 批量变换、`seekAnimation` / `getSkinMatrices` 回放 API 与 `CharacterAppearance` 区域花纹上色。

### v1.2.0：阶段 B 渲染品质与资产标准升级（已完成）
1. 添加复用 Split-Sum IBL 环境贴图之 HDRI Skybox 通道（[skybox.wgsl](../crates/ogre-render/src/shaders/skybox.wgsl)）、多级 Dual Kawase Bloom（[bloom.wgsl](../crates/ogre-render/src/shaders/bloom.wgsl)）与可选 MSAA 4x（WebGL 2 自动降级 1x + FXAA）。
2. 扩充 4 分区阴影图集补齐聚光灯透视阴影投影；实现 glTF `KHR_materials_unlit`、四槽位独立 `KHR_texture_transform`、13-bit 八面体封装显式顶点 `TANGENT`，以及 Feature-Gated `ktx2-transcode`（纯 Rust `ruzstd` 流式限额解压）。

### v1.3.0：阶段 C GPU 剖析、黄金图像与生态插件（已完成）
1. 跨平台接入 `wgpu::Features::TIMESTAMP_QUERY`（WebGPU / iOS Metal / Android Vulkan），于 Web Playground Inspector / HUD 与移动端 Swift / Kotlin 接口输出 Pre-Skinning / Shadow / Scene / PostProcess 分段毫秒耗时与常驻资产统计。
2. 于 `headless.rs` 实现 8×8 窗口 SSIM 指标与 `v1.2.0` 全功能视觉回归测试；添加独立纯 Rust [crates/ogre-physics-rapier](../crates/ogre-physics-rapier/src/lib.rs) 物理插件与 [examples/react-starter](../examples/react-starter/README.md) / [examples/vue-starter](../examples/vue-starter/README.md) / [examples/nextjs-starter](../examples/nextjs-starter/README.md) 最小启动样板。
