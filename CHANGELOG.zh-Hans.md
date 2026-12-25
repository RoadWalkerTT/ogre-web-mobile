# 变更记录

[English](CHANGELOG.en.md) · [繁體中文](CHANGELOG.md) · **简体中文**　|　[文档目录](docs/README.zh-Hans.md)

## 尚未发布（审查修正）

- Procedural 场景遍历、变换和复制采用迭代方式，并设置节点、深度及循环限制。
- 几何缓存正确识别属性标识、版本、拓扑及包围球变化；兼容动态流原位更新。旧流保留于资源预算中，仅在 renderer reset 时回收。
- Rapier 射线排除独立地面 collider；场景同步将世界位姿转为父节点相对 TRS 并保留局部缩放，遇奇异、反射或不可表示的剪切变换时不修改节点。
- glTF 贴图坐标遵守 extension override；明确拒绝不支持的有效 UV 集，避免静默采样 UV0。
- Release 候选分支可运行现有 CI，无需建立 PR，完整历史隐私关卡保持不变。

## v1.3.0 (2026-12-26)

### 跨平台 GPU Pass 耗时剖析、SSIM 黄金图像回归、独立 Rapier 物理插件与多框架启动样板
* **跨平台 GPU `TIMESTAMP_QUERY` 剖析与资源统计**：
  * [pipeline.rs](crates/ogre-render/src/pipeline.rs) 扩大启用 `GpuTimer`（覆盖 WebGPU、iOS Metal 与 Android Vulkan 等支持 `TIMESTAMP_QUERY` 之后端），测量 Shadow、PBR 主场景、Pre-Skinning 与后处理通道毫秒耗时。
  * [lib.rs](crates/ogre-wasm/src/lib.rs)、[engine.ts](packages/sdk/src/engine.ts) 与 [types.ts](packages/sdk/src/types.ts) 添加 `setGpuProfilingEnabled`、`getGpuTimings`（`GpuPassTimings`）与 `getResourceStats`（`EngineResourceStats`）；[index.html](apps/web-demo/index.html) 与 [main.ts](apps/web-demo/src/main.ts) 于 Playground Inspector 与 HUD 补齐 GPU Pass 剖析开关、MSAA 4x 与 Skybox 控制项及常驻资源显示。
  * [lib.rs](crates/ogre-mobile/src/lib.rs)、[android_jni.rs](crates/ogre-mobile/src/android_jni.rs)、[OgreMobile.h](apps/mobile-shell/ios/OgreMobile.h)、[OgreMetalView.swift](apps/mobile-shell/ios/OgreMetalView.swift) 与 [OgreSurfaceView.kt](apps/mobile-shell/android/ogre-sdk/src/main/java/org/ogrewm/mobile/OgreSurfaceView.kt) 同步添加 `ogre_mobile_set_compositor_v2`、`ogre_mobile_set_gpu_profiling`、`ogre_mobile_get_gpu_timings` 与 `ogre_mobile_resident_asset_bytes`（Swift / Kotlin `GpuTimings`）。
* **SSIM 黄金图像 GPU 视觉回归测试**：
  * [headless.rs](crates/ogre-render/src/headless.rs) 添加 8×8 窗口 SSIM 指标（`OffscreenFrame::ssim_rgb`）与 `gpu_v12_skybox_kawase_bloom_msaa4_and_spot_shadow_visual_regression` 集成测试，验证聚光灯透视阴影、HDRI Skybox、Dual Kawase Bloom、MSAA 4x 可重现性（`SSIM > 0.999`）、`KHR_materials_unlit`、`KHR_texture_transform` 与显式顶点 `TANGENT`。
* **独立纯 Rust 物理插件与多框架最小启动样板**：
  * 添加独立工作区包 [crates/ogre-physics-rapier](crates/ogre-physics-rapier/src/lib.rs)（基于纯 Rust `rapier3d 0.36` 实现 `ogre_core::PhysicsWorld`，提供刚体几何形状 `Cuboid` / `Ball` / `CapsuleY`、静态地面、冲量施加、3D 射线检测与 `SceneManager` 位姿回写），不增加内核与轻量 WebGPU WASM 体积。
  * 添加 [examples/react-starter](examples/react-starter/README.md)、[examples/vue-starter](examples/vue-starter/README.md) 与 [examples/nextjs-starter](examples/nextjs-starter/README.md) 最小启动样板，并补齐三语教程 [05-v130-rendering-profiling-physics.zh-Hans.md](docs/tutorials/05-v130-rendering-profiling-physics.zh-Hans.md)。

## v1.2.0 (2026-12-26)

### HDRI Skybox、多级 Dual Kawase Bloom、可选 MSAA 4x、聚光灯阴影、glTF 扩充与 KTX2 Zstd 转码
* **现代渲染品质升级**：
  * 添加 [skybox.wgsl](crates/ogre-render/src/shaders/skybox.wgsl) 复用 Split-Sum IBL 预滤波环境贴图（可调粗糙度模糊）与 [bloom.wgsl](crates/ogre-render/src/shaders/bloom.wgsl) 多级 Dual Kawase 降／升采样 Bloom 金字塔。
  * [compositor.rs](crates/ogre-render/src/compositor.rs)、[pipeline.rs](crates/ogre-render/src/pipeline.rs) 与 [headless.rs](crates/ogre-render/src/headless.rs) 支持运行期切换可选 MSAA 4x（`msaa_samples: 1 | 4`，WebGL 2 与不支持 4x 设备自动降级为 `1x + FXAA`）。
  * 阴影图集扩充为 4 分区（`2048 × 512`：分区 0..2 为方向光 3 级联 CSM，分区 3 为首盏聚光灯透视阴影 + 3×3 PCF）。
* **glTF 2.0 扩充与显式顶点切线（维持 WebGL 2 16 属性上限）**：
  * [gltf_loader.rs](crates/ogre-assets/src/gltf_loader.rs)、[material.rs](crates/ogre-assets/src/material.rs) 与 [pbr.wgsl](crates/ogre-render/src/shaders/pbr.wgsl) 添加 `KHR_materials_unlit`、四贴图槽位独立 `KHR_texture_transform`（Offset / Scale / Rotation）与显式顶点 `TANGENT` 读取（以 13-bit 八面体编码 + 1-bit 手性封装于 `@location(9) color_tangent: vec4<f32>`，`StreamVertex` 为 120 bytes、`MaterialUniform` 为 288 bytes，零新增顶点属性）。
* **可选 KTX2 Zstd 超压缩转码**：
  * [texture.rs](crates/ogre-assets/src/texture.rs) 添加 Feature-Gated `ktx2-transcode`（默认关闭，纯 Rust `ruzstd`、`MAX_KTX2_UNCOMPRESSED_BYTES = 64 MiB` 流式限额防护解压炸弹），不影响轻量 WebGPU WASM 体积预算。

## v1.1.0 (2026-12-25)

### 程序化渲染管线、`MeshRenderer`、`FramePacer`、GPU 预蒙皮与角色外观分区
* 添加 `@ogre-wm/sdk/procedural` 零依赖程序化场景图、叠加动画控制器、阻尼弹簧、`TwoBoneIK` 与 `ParadeRing` 展示环。
* 添加双 WASM 导出之 `MeshRenderer` 流式渲染接口、WebGPU `FramePacer` 帧调度、WebGPU Compute 预蒙皮姿势复用、镜头光轴偏移（`ShiftedPerspective`）、`setNodeTransforms` 批量变换、`seekAnimation` / `getSkinMatrices` 回放支持与 `CharacterAppearance` 分区上色。

## v1.0.6 (2026-12-24)

### glTF 所有权真实回滚、双重失败交易式画布还原、原生锁内预扣与独立 Mac CI / 原子发布
* **解析期联合预算与真实资源所有权回滚（P1）**：
  * [gltf_loader.rs](crates/ogre-assets/src/gltf_loader.rs) 添加 `load_gltf_from_slice_with_budget`，于解析期直接依引擎剩余常驻预算控管，将材质、网格元数据、节点与名称、实体记录、骨架关节名称及内嵌图像元数据纳入计费；同步于 WASM 与移动端强制引擎级存活节点（`65,536`）与骨架（`256`）上限。
  * [lib.rs](crates/ogre-wasm/src/lib.rs)、[scene_manager.rs](crates/ogre-core/src/scene_manager.rs) 与 [scene-manager.ts](packages/sdk/src/scene-manager.ts) 创建稳定 `import_id` 对应之 `GltfImportRecord`、墓碑槽位回收与尾部空槽释放；添加 `take_last_gltf_import_id`、`rollback_gltf_import`、`resident_decoded_texture_bytes`、`active_mesh_count`、`active_material_count` 与 `active_texture_count`，于失败回滚、0 根节点导入、嵌套／重挂父节点与祖先移除时真实释放无外部参照之 CPU / GPU 资源与骨架，且仅依实际释放量扣减常驻资产与解码纹理预算（保留相邻存活导入之稳定 ID）。
* **双重失败交易式画布还原与框架适配器清理（P2）**：
  * [engine.ts](packages/sdk/src/engine.ts) 将默认 DOM 替换改为交易式，若 WebGPU 失败后替换画布且 WebGL 2 亦失败，立即还原原始 `<canvas>` 并以 `WeakSet` 追踪已污染画布避免后续重试直接切换上下文模式。
  * [react.ts](packages/sdk/src/adapters/react.ts) 防护 `onCanvasReplaced` / `onReady` 抛错与初始化中途 `dispose()`，统一释放资源、还原默认替换画布并通知 ref 拥有者同步；文档明确界定自定义 `createFallbackCanvas` 归属调用端管理。
* **原生锁内解码预扣、Web 未知格式 Fail-Closed 与独立 Mac CI / 原子发布**：
  * [OgreMetalView.swift](apps/mobile-shell/ios/OgreMetalView.swift) 与 [OgreSurfaceView.kt](apps/mobile-shell/android/ogre-sdk/src/main/java/org/ogrewm/mobile/OgreSurfaceView.kt) 改为在锁内解码前先原子预扣 `residentDecodedTextureBytes`，并于失败／世代过期时归还；明确标注原生端 `strictTextures` 属非交易性回报。
  * [scene-manager.ts](packages/sdk/src/scene-manager.ts) 默认于解码前 Fail-Closed 拒绝非 PNG / JPEG / WebP / GIF 之未知格式（需显式 `allowUnknownImageFormats: true` 才放行）。
  * [ci.yml](.github/workflows/ci.yml) 移除 Mac 工作保持纯 Linux 运行；添加独立 [macos-ios.yml](.github/workflows/macos-ios.yml)（仅于 native / Rust / iOS PR 路径、`release/**`、RC 标签或手动触发运行，并具同分支并行取消机制）；[release.yml](.github/workflows/release.yml) 拆分为「5 平台全数验证与打包」完全通过后才运行任何对外发布之原子化流程。

## v1.0.5 (2026-12-23)

### React / Vue 降级画布生命周期、稀疏多骨架动画表、64 关节强制检核与 Release 严格门槛
* **React / Vue 适配器降级画布重新绑定（P1）**：
  * [react.ts](packages/sdk/src/adapters/react.ts) 与 [vue.ts](packages/sdk/src/adapters/vue.ts) 于 `"auto"` 后期降级替换画布后，将尺寸同步、`OrbitCameraController`、射线拾取、`ResizeObserver` 与清除进程全数改绑至活跃画布（`session.canvas`），添加 `onCanvasReplaced` 回调并于默认 DOM 替换的 `dispose()` 自动还原原始画布节点，确保框架卸载与严格模式重新挂载零冲突。
  * [orbit-camera.ts](packages/sdk/src/orbit-camera.ts) 防护合成或脱离 `PointerEvent` 之 `setPointerCapture` / `releasePointerCapture` 异常。
* **稀疏多骨架动画保存与 GPU 64 关节强制边界（P1 & P2）**：
  * [skeleton.rs](crates/ogre-assets/src/skeleton.rs) 与 [gltf_loader.rs](crates/ogre-assets/src/gltf_loader.rs) 导入稀疏 `SkinAnimationTable`（$O(\text{skins} + \text{targeted channels})$），彻底消除 256 × 256 多骨架无关动画之平方级内存成长，同时维持稳定全域动画槽位索引。
  * 强制共用 `MAX_GPU_SKIN_JOINTS = 64`（与 [uniforms.rs](crates/ogre-render/src/uniforms.rs) `MAX_SKIN_JOINTS` 编译期静态断言锁定一致），预检骨架关节数并验证所有非零权重 `JOINTS_0` 索引，杜绝静默截断与错误变形。
* **确定性 GPU CI 诊断与精确 SHA Release 门槛（发布阻断项）**：
  * [headless.rs](crates/ogre-render/src/headless.rs) 与 [pipeline.rs](crates/ogre-render/src/pipeline.rs) 输出实际 `wgpu::AdapterInfo` 并支持 `OGRE_REQUIRE_GPU_TESTS=1` 禁止静默略过 GPU 测试；[ci.yml](.github/workflows/ci.yml) 对 Ubuntu Lavapipe 连续运行两轮串行 GPU 测试（`--test-threads=1 --nocapture`）。
  * [release.yml](.github/workflows/release.yml) 添加 `verify-rust` 与 `package-ios` Metal GPU 测试门槛，强制所有包发布与 `create-github-release` 依赖精确 `GITHUB_SHA` 全部通过。
* **预表面未触碰复用、常驻资产预算、Fail-Closed 贴图预检与严格子树回滚（P2）**：
  * [pipeline.rs](crates/ogre-render/src/pipeline.rs) 标记 `[pre_surface]` / `[post_surface]` 阶段，[engine.ts](packages/sdk/src/engine.ts) 与 [ogre-worker-host.ts](packages/sdk/src/worker/ogre-worker-host.ts) 于预表面失败时直接复用原画布（包含脱离 DOM 画布）。
  * [scene_node.rs](crates/ogre-core/src/scene_node.rs)、[scene_manager.rs](crates/ogre-core/src/scene_manager.rs)、[lib.rs](crates/ogre-wasm/src/lib.rs) 与 [lib.rs](crates/ogre-mobile/src/lib.rs) 添加跨重复导入共用之 `256 MiB` 常驻资产上限与迭代式 `destroy_node_subtree` 子树回滚。
  * [scene-manager.ts](packages/sdk/src/scene-manager.ts) 实现支持图像格式损毁头部 Fail-Closed 拦截、单边 `4096 px` 上限、跨并行导入共用解码预算、`loadGltfWithTexturesDetailed` 与 `strictTextures: true` 默认自动子树回滚；iOS [OgreMetalView.swift](apps/mobile-shell/ios/OgreMetalView.swift) 与 Android [OgreSurfaceView.kt](apps/mobile-shell/android/ogre-sdk/src/main/java/org/ogrewm/mobile/OgreSurfaceView.kt) 同步补齐单边 4096、累计 128 MiB 与可选 `strictTextures` 参数。

## v1.0.4 (2026-12-23)

### glTF 迭代遍历与分配前预算、后期新画布降级、Worker 交易式初始化与原生世代防护
* **glTF 深度阶层安全与分配前预算（P1）**：
  * 将 [gltf_loader.rs](crates/ogre-assets/src/gltf_loader.rs)、[scene_node.rs](crates/ogre-core/src/scene_node.rs) 与 [skeleton.rs](crates/ogre-assets/src/skeleton.rs) 之环路侦测、节点展开、世界矩阵解析、场景树输出与关节变换全面改为显式堆栈迭代，实测于 `wasm-webgpu` 与 `wasm-webgl` 双包皆可安全导入并渲染 8,192 层合法阶层。
  * 于 [gltf_loader.rs](crates/ogre-assets/src/gltf_loader.rs) 导入分配前预检（含 Sparse Accessor、索引展开、Base64 Data URI、Morph、Skin、关键帧与内嵌图像）及 `Vec::try_reserve_exact`；并于 [scene-manager.ts](packages/sdk/src/scene-manager.ts)（PNG / JPEG / WebP / GIF 头部）、[OgreMetalView.swift](apps/mobile-shell/ios/OgreMetalView.swift)（`CGImageSourceCopyPropertiesAtIndex`）与 [OgreSurfaceView.kt](apps/mobile-shell/android/ogre-sdk/src/main/java/org/ogrewm/mobile/OgreSurfaceView.kt)（`inJustDecodeBounds`）落实解码前像素与累计内存预算拦截。
* **WebGPU 前置设备初始化与双路径新画布自动降级（P1）**：
  * [pipeline.rs](crates/ogre-render/src/pipeline.rs) 于 `BROWSER_WEBGPU` 改为先完成 Adapter / Device 请求再调用 `create_surface`，避免设备初始化失败锁死画布情境。
  * [engine.ts](packages/sdk/src/engine.ts)、[main.ts](apps/web-demo/src/main.ts)、[ogre-worker-host.ts](packages/sdk/src/worker/ogre-worker-host.ts) 与 [ogre-worker.ts](packages/sdk/src/worker/ogre-worker.ts) 支持 `createFallbackCanvas` / `root.canvas` 与 `fallback_required` 协定，在 `auto` 模式后期失败时自动替换全新画布并切换至 WebGL 2（严格 `webgpu` 模式绝不降级）。
* **Worker 交易式初始化与严格贴图语义（P2）**：
  * [ogre-worker-host.ts](packages/sdk/src/worker/ogre-worker-host.ts) 仅于全数暂存指令与调度成功后才提交 `ready` 状态；任一失败即释放候选引擎一次、清空缓冲并回报单一 `error`，维持可重试状态。
  * [scene-manager.ts](packages/sdk/src/scene-manager.ts) 明确区分零纹理与缺少解码器、畸形元数据、头部尺寸炸弹与中途 `dispose()` 取消错误。
* **原生世代防护、多骨架独立动画槽位与支持矩阵（P2）**：
  * Android [OgreSurfaceView.kt](apps/mobile-shell/android/ogre-sdk/src/main/java/org/ogrewm/mobile/OgreSurfaceView.kt) 加入 `engineGeneration` 防护重建后上传过期纹理；iOS [OgreMetalView.swift](apps/mobile-shell/ios/OgreMetalView.swift) 于销毁后明确返回 `-1`，并于 [Package.swift](Package.swift) 补齐 `ImageIO` 链接设置。
  * [gltf_loader.rs](crates/ogre-assets/src/gltf_loader.rs) 维持多骨架 `gltf.animations()` 1 对 1 槽位对齐，并跨 Rust、WASM、C-ABI、JNI、Swift、Kotlin 与 TypeScript 添加 `playSkeletonAnimation(skinSlot, clipIndex, blendDurationSec)` 与 `getSkeletonCount()`；同步更新 [API.md](docs/API.zh-Hans.md) 与 [MIGRATION_FROM_OGRE.md](docs/MIGRATION_FROM_OGRE.zh-Hans.md)。

## v1.0.3 (2026-12-23)

### 安全硬化、glTF / Worker 正确性修复与可重现发布
* **资产导入内存与数据安全**：
  * [ibl.rs](crates/ogre-render/src/ibl.rs) 添加 `DEFAULT_HDR_MAX_DECODED_BYTES`（64 MiB）与 `parse_radiance_hdr_with_budget`，于配置像素缓冲前运行最小扫描线负载检核与零配置扫描线预验证，并采 `Vec::try_reserve_exact` 配置；[main.ts](apps/web-demo/src/main.ts) 添加 64 MiB 上传文件上限拦截。
  * [ogre_binary_mesh.rs](crates/ogre-assets/src/ogre_binary_mesh.rs) 添加单档 Submesh 上限（256）、累计顶点／索引／字节预算、索引越界检查与共用顶点 Submesh 按需压缩重映射。
* **glTF 2.0 层级、多骨架动画、拓扑与并行贴图隔离**：
  * [gltf_loader.rs](crates/ogre-assets/src/gltf_loader.rs) 实现单一父节点与无环验证、依选定场景以父优先前序输出节点，彻底修复子节点先于父节点时层级被压平的问题（同步覆盖 WASM 与行动原生端）。
  * [skeleton.rs](crates/ogre-assets/src/skeleton.rs) 与 [gltf_loader.rs](crates/ogre-assets/src/gltf_loader.rs) 隔离多骨架 `skin_animations`、添加 `STEP` 插值支持并明确拒绝 `CUBICSPLINE` 与非关节动画；独立分配 `DefaultGltfMaterial` 不再误借 0 号材质；支持展开 `TriangleStrip` / `TriangleFan` 并明确拒绝非三角形拓扑。
  * [scene-manager.ts](packages/sdk/src/scene-manager.ts) 改于第一个 `await` 之前同步抽离并清空 WASM 待解码图像队列，确保并行 `Promise.all` 加载不遗失贴图，加入 `isDisposed()` 释放保护与 `onTextureError` / `strictTextures` 错误回报。
* **Worker 自动降级、状态机、真实后端回报与移动版 Playground**：
  * [wasm-bridge.ts](packages/sdk/src/wasm-bridge.ts)、[engine.ts](packages/sdk/src/engine.ts) 与 [ogre-worker-host.ts](packages/sdk/src/worker/ogre-worker-host.ts) 共用 `probeBrowserWebGpuAdapter` 与 `resolveWebBackendPlan`，修正 Worker `auto` 模式自动切换 `loadWebGlWasm`；导入 `idle` / `initializing` / `ready` / `disposed` 状态机、就绪前消息暂存与 `dispose` 竞态清理；`OgreRoot` 一律回报真实桥接后端并于 `webgpu` 不可用时明确失败。
  * [lib.rs](crates/ogre-wasm/src/lib.rs) 与 [scene-manager.ts](packages/sdk/src/scene-manager.ts) 改采结构化 JSON 串行化射线拾取结果，完整支持含 `|`、双引号与 Unicode 之实体名称。
  * [index.html](apps/web-demo/index.html) 与 [main.ts](apps/web-demo/src/main.ts) 实现 320 / 390 / 430 px 响应式行动接口（精简安全区顶部 HUD、默认收合底部 Inspector 抽屉与 GPU 初始化错误重试遮罩）。
* **移动端线程契约与发布可重现性**：
  * Android [OgreSurfaceView.kt](apps/mobile-shell/android/ogre-sdk/src/main/java/org/ogrewm/mobile/OgreSurfaceView.kt)（`nativeLock`）与 iOS [OgreMetalView.swift](apps/mobile-shell/ios/OgreMetalView.swift)（`NSLock` 与幂等 `destroy()`）同步保护全部 C ABI 调用与内嵌图像抽离，并于 [OgreMobile.h](apps/mobile-shell/ios/OgreMobile.h) 与 [crates/ogre-mobile/src/lib.rs](crates/ogre-mobile/src/lib.rs) 明定单一拥有者线程契约。
  * 纳入 `Cargo.lock` 版控、全面采用 `--locked` 与 `npm ci`、钉选 GitHub Actions Commit SHA 与 Rust `1.100.1`、激活 `wasm-pack` SHA-256 验证、下放最小 Job 权限，并于 [release.yml](.github/workflows/release.yml) 强制 `OgreMobile.xcframework.zip` 哈希与 `Package.swift` Fail-Closed 校验。

## v1.0.2 (2026-12-23)

### 阶段 A 跨平台包生态分发闭环
* **iOS SwiftPM 远程二进制正式化**：
  * 添加 [package-ios-xcframework.sh](scripts/package-ios-xcframework.sh)，确保 `OgreMobile.xcframework/` 位于压缩档根目录（无 `__MACOSX` 残留）并输出 `swift package compute-checksum` SHA-256 验证档，修正旧版压缩档含 `apps/mobile-shell/ios/build/` 嵌套路径导致 Xcode SPM 无法解析之问题。
  * 将 [Package.swift](Package.swift) 由本机 `path` 切换为远程 GitHub Release `.binaryTarget(url:checksum:)`，外部 iOS 项目可零本机 Rust 工具链直接通过 Xcode / SwiftPM 导入。
* **Android Maven 封装与 GitHub Packages 自动发布**：
  * [ogre-sdk/build.gradle.kts](apps/mobile-shell/android/ogre-sdk/build.gradle.kts) 添加 `maven-publish` 插件、`singleVariant("release") { withSourcesJar() }`、MIT POM 元数据与 GitHub Packages Maven Registry 目标（`org.ogrewm:ogre-sdk:1.0.2`），并由 [sync-version.sh](scripts/sync-version.sh) 自动同步版号。
  * [release.yml](.github/workflows/release.yml) 加入 `packages: write` 权限，于 Tag 发布时自动将 `:ogre-sdk` 推送至 GitHub Packages、运行 `crates.io` 打包预演，并保留与 `Package.swift` SHA-256 一致之 `OgreMobile.xcframework.zip`。
* **Web npm 封装完善与文档升级**：
  * 添加 [packages/sdk/README.md](packages/sdk/README.zh-Hans.md) 并纳入 `@ogre-wm/sdk` tarball；更新 [README.md](README.zh-Hans.md) 加入 CI / Pages / Release / MIT 徽章与四端一键安装指南，同步更新 [ROADMAP.md](docs/ROADMAP.zh-Hans.md) 后 `v1.0` 演进蓝图。

## v1.0.1 (2026-12-23)

### 深度稽核安全加固、渲染管线修正与移动端防泄漏
* **资产解析与边界安全**：
  * [ogre_binary_mesh.rs](crates/ogre-assets/src/ogre_binary_mesh.rs) 与 [texture.rs](crates/ogre-assets/src/texture.rs) 全面导入 `checked_add` / `checked_mul` 与顶点 / 索引上限检查，防止畸形 `.mesh` 与 `.ktx2` 在 `wasm32` 32 比特环境触发整数溢出或 OOM。
  * [skeleton.rs](crates/ogre-assets/src/skeleton.rs) 与 [ogre_skeleton.rs](crates/ogre-assets/src/ogre_skeleton.rs) 改采三态递归状态机（未访问 / 访问中 / 已解析），彻底防止循环骨骼父子图造成堆栈溢出；同步修正 [ogre_xml_parser.rs](crates/ogre-assets/src/ogre_xml_parser.rs) 与 `ogre_skeleton.rs` 属性名称边界比对（避免 `x="` 误配 `qx="`）。
  * [gltf_loader.rs](crates/ogre-assets/src/gltf_loader.rs) 维持 `gltf.images()` 一对一索引对齐，确保前方含外部 URI 图像时不会错移后续内嵌纹理槽位；[mesh.rs](crates/ogre-assets/src/mesh.rs) 忽略非有限 `NaN` Morph 权重。
* **内核场景图与 GPU 渲染修正**：
  * [scene_node.rs](crates/ogre-core/src/scene_node.rs) 修正 `destroy_node` 重新挂载子节点时改以 `mark_subtree_dirty` 递归标记整棵子树，确保孙节点世界矩阵正确重算；[camera.rs](crates/ogre-core/src/camera.rs) 与 [scene_manager.rs](crates/ogre-core/src/scene_manager.rs) 防护重合目标点、共线 `up` 矢量与非有限宽高比。
  * [uniforms.rs](crates/ogre-render/src/uniforms.rs)、[pipeline.rs](crates/ogre-render/src/pipeline.rs) 与 [headless.rs](crates/ogre-render/src/headless.rs) 固定将主方向光（`LightType::Directional`）置入槽位 `0` 与 CSM 阴影通道对齐，不受光源添加顺序影响。
  * [pbr.wgsl](crates/ogre-render/src/shaders/pbr.wgsl) 将 `perturb_normal` 导数运算移至 Alpha Mask `discard` 之前以严格符合 WGSL 一致性规范、以 `safe_normalize` 消除背光 `v + l == 0` 的 `NaN` 风险、于停用阴影时跳过 PCF 采样并补齐 Clearcoat IBL 能量守恒；[postprocess.wgsl](crates/ogre-render/src/shaders/postprocess.wgsl) 改用 `textureSampleLevel(..., 0.0)` 并钳制负值 HDR 输入。
  * [pipeline.rs](crates/ogre-render/src/pipeline.rs) 修正 `render_instanced` 改采按需上传现役网格 / 纹理，让 `gc_unused_resources` 真正持续生效；强化 `GpuTexture::from_texture_data` 检查硬件维度上限与无效 KTX2 回退至 1x1 安全纹理；[ibl.rs](crates/ogre-render/src/ibl.rs) 验证 HDR 轴向并支持 `+Y +X` 垂直翻转。
* **Web SDK、iOS Swift、Android Kotlin 与 CI 升级**：
  * `@ogre-wm/sdk`（[engine.ts](packages/sdk/src/engine.ts)、[orbit-camera.ts](packages/sdk/src/orbit-camera.ts)、[scene-manager.ts](packages/sdk/src/scene-manager.ts)、[ogre-worker.ts](packages/sdk/src/worker/ogre-worker.ts)、[ogre-worker-host.ts](packages/sdk/src/worker/ogre-worker-host.ts)、[react.ts](packages/sdk/src/adapters/react.ts)、[webxr-session.ts](packages/sdk/src/xr/webxr-session.ts)）添加幂等 `OgreRoot.dispose()` 释放 WASM 内存、修复 `onFrame` 内停止循环竞态、防护双指捏合跳动、补齐 `OgreOffscreenWorkerClient.orbit()` / `onMessage()`，并让 `loadGltfWithTextures` 支持 Worker `OffscreenCanvas` 与单张图像错误隔离。
  * `ogre-mobile`（[lib.rs](crates/ogre-mobile/src/lib.rs)）升级多骨架动态调色板槽位（加载 `.glb` 不再覆写内置骨架）、实现 `Drop` 确保先释放 `wgpu` 表面再释放 `ANativeWindow*`、全面拦截 FFI `NaN` 浮点输入并以 `catch_unwind` 防护 `ogre_mobile_render_frame`。
  * iOS（[OgreMetalView.swift](apps/mobile-shell/ios/OgreMetalView.swift)）以弱参考 `DisplayLinkProxy` 打破 `CADisplayLink` 循环参考泄漏、去重复 SwiftUI 状态 FFI 调用并于 `CGContext` 还原非预乘 Alpha；Android（[OgreSurfaceView.kt](apps/mobile-shell/android/ogre-sdk/src/main/java/org/ogrewm/mobile/OgreSurfaceView.kt) 与 [MainActivity.kt](apps/mobile-shell/android/app/src/main/java/org/ogrewm/mobile/MainActivity.kt)）修复双指缩放后单指跳动、停用 `BitmapFactory` 预乘 Alpha 并同步动画按钮文本。
  * GitHub Actions（[ci.yml](.github/workflows/ci.yml)、[pages.yml](.github/workflows/pages.yml)、[release.yml](.github/workflows/release.yml)）全面升级至原生 Node 24 Actions 与直接下载 `wasm-pack v0.15.2`，消除所有 Node 20 弃用警告。

## v1.0.0 (2026-12-23)

### SemVer 1.0.0 公开 API 冻结与开源发布标准化
* 冻结 Rust 内核（`ogre-core`、`ogre-assets`、`ogre-render`）、Web SDK（`@ogre-wm/sdk`）与移动端原生桥接（`OgreMobile` Swift / `:ogre-sdk` Android `.aar`）之 SemVer `1.0.0` 公开接口，全工作区同步至 `1.0.0`（Android `versionCode = 10000`）。
* 升级 [release.yml](.github/workflows/release.yml) 添加 `create-github-release` 工作流，于 Tag 发布时自动挂载永久可下载之 `OgreMobile.xcframework.zip`、`ogre-sdk-release.aar` 与 `ogre-wm-sdk-1.0.0.tgz`。
* 补齐 [SECURITY.md](SECURITY.zh-Hans.md)、Issue / PR 模板、crates.io 元数据（`readme`、`keywords`、`categories`），并将全项目文档链接范式为 GitHub 相对路径。
* 完成全平台（WebGPU / WebGL 2 / iOS Metal / Android Vulkan）最终真机稽核与首次 GitHub 公开推送。

## v0.9.0 (2026-12-23)

### glTF 纹理色彩空间正确性与移动端解码闭环
* 修正 [gltf_loader.rs](crates/ogre-assets/src/gltf_loader.rs)：改以 `texture().source().index()` 精确映射 `images[]` 索引，并依材质槽位区分色彩空间（Albedo / Emissive 为 sRGB，Normal / Metallic-Roughness / Occlusion 为 Linear），同步修正 Web [scene-manager.ts](packages/sdk/src/scene-manager.ts) `loadGltfWithTextures` 传入正确 `srgb` 标志。
* 补齐 `crates/ogre-mobile`（C-ABI 与 Android JNI）读取待解码图像元数据与字节接口，并于 Swift（[OgreMetalView.swift](apps/mobile-shell/ios/OgreMetalView.swift) `CGContext`）与 Kotlin（[OgreSurfaceView.kt](apps/mobile-shell/android/ogre-sdk/src/main/java/org/ogrewm/mobile/OgreSurfaceView.kt) `BitmapFactory`）实现 `loadGltfWithTextures`。

### 复合 `.glb` 与 OffscreenCanvas Worker 自动化测试
* 添加含真实内嵌 PNG Albedo（sRGB）+ Normal（Linear）+ `KHR_materials_clearcoat` 之 `.glb` 单元测试与浏览器上传端对端验证（[verify-web-e2e.py](scripts/verify-web-e2e.py)）。
* 添加 [engine.test.ts](packages/sdk/src/engine.test.ts) `attachOgreWorkerHost` 完整生命周期单元测试与浏览器 `OffscreenCanvas` API 验证。

### CI / Release 工作流与三端发布封装硬化
* 修正 [ci.yml](.github/workflows/ci.yml) 与 [release.yml](.github/workflows/release.yml)：补齐 Ubuntu `mesa-vulkan-drivers`（Lavapipe）、`cargo doc --workspace --no-deps`、macOS Metal GPU 测试、`armv7-linux-androideabi` 双 ABI 与 Gradle `:ogre-sdk:assembleRelease` `.aar` 打包，以及 `crates.io` 发布顺序等待。
* 为 workspace 内部 crate 依赖加上同步版号并由 [sync-version.sh](scripts/sync-version.sh) 自动维护；补齐 `@ogre-wm/sdk` 包元数据与 `LICENSE`，并排除 tarball 内 `dist/**/*.test.*` 测试文件。

## v0.8.0 (2026-12-23)

### 综合压力基准实测
* 添加 [bench_v08_stress.rs](crates/ogre-render/examples/bench_v08_stress.rs)：于 Release 模式完成五大压力实测：
  * 50,000 节点 + 3 阶距离 LOD + 视锥裁剪 + GPU Instancing：**1.357 ms / 帧**（24 Draw Calls）。
  * 16 独立骨架 x 16 关节（256 根骨骼）动画求值：**0.010 ms / 帧**。
  * 10,000 颗活跃 DOD 粒子积分与矩阵打包：**0.061 ms / 帧**。
  * 1,000 实体 3D 射线拾取：**16.31 us / 次**。
  * Metal 离屏全管线（`640 x 360`，3-CSM + 4 独立骨架 + Clearcoat + Double-Sided + Morph）真机验证通过。

### WebGPU WGSL 严格一致性修复与自动化防护
* 修正 [pbr.wgsl](crates/ogre-render/src/shaders/pbr.wgsl) 的 CSM 阴影采样由隐式导数 `textureSampleCompare` 改为显式零层采样 `textureSampleCompareLevel`，通过 Chrome Dawn 严格 WGSL Uniformity Analysis 验证并消除非一致控制流编译错误。
* 强化 [verify-web-e2e.py](scripts/verify-web-e2e.py) 监控浏览器 `WGSL` / `GPUValidationError` 警告，防止着色器验证错误于静默状态下漏过 CI。

### 完整文档同步、OGRE 迁移指南与三端真机最终稽核
* 添加 [MIGRATION_FROM_OGRE.md](docs/MIGRATION_FROM_OGRE.zh-Hans.md)，完整对照 Classic OGRE / Ogre-Next 与 OgreWM 类别、资产格式兼容范围与三端生命周期差异。
* 全面同步 [README.md](README.zh-Hans.md)、[API.md](docs/API.zh-Hans.md)、[ARCHITECTURE.md](docs/ARCHITECTURE.zh-Hans.md)、[BENCHMARKS.md](docs/BENCHMARKS.zh-Hans.md) 与 [ROADMAP.md](docs/ROADMAP.zh-Hans.md)。
* 通过 `./scripts/sync-version.sh 0.8.0` 同步全工作区版本号至 `0.8.0`（Android `versionCode = 800`），完成 Rust、双 WASM、TypeScript、`npm pack`、WebGPU / WebGL 2 E2E、iOS Simulator Metal 与 Android Emulator Vulkan 三端真机与截屏稽核。

## v0.7.0 (2026-12-23)

### OGRE 统一语法词法器
* 添加 [ogre_lexer.rs](crates/ogre-assets/src/ogre_lexer.rs)：支持 `//` 注解、双引号识别符与大括号感知串流扫描（`tokenize_ogre_script` / `OgreTokenCursor`）。
* 全面重构 `.material`、`.particle` 与 `.compositor` 解析器，原生兼容传统多行与单行精简 `{ ... }` 语法，并补齐单行解析单元测试与编译后 WASM 集成验证。

### 移动端 API 全对齐与调试 HUD
* 于 `crates/ogre-mobile`（C-ABI、Android JNI）、Swift（[OgreMetalView.swift](apps/mobile-shell/ios/OgreMetalView.swift)）与 Kotlin（[OgreSurfaceView.kt](apps/mobile-shell/android/ogre-sdk/src/main/java/org/ogrewm/mobile/OgreSurfaceView.kt)）补齐 `set_debug_draw`、`load_ogre_compositor`、`load_ogre_particle`、`gc_gpu_resources` 与逐帧 DOD 粒子更新。
* iOS SwiftUI（[OgreDemoApp.swift](apps/mobile-shell/ios/OgreDemoApp/OgreDemoApp.swift)）与 Android（[MainActivity.kt](apps/mobile-shell/android/app/src/main/java/org/ogrewm/mobile/MainActivity.kt)）交互 HUD 添加 `AABB` 调试线框切换按钮。

### OffscreenCanvas Worker 真机引擎与版本同步
* `ogre-render` 与 `ogre-wasm` 添加 `PbrRenderer::from_offscreen_canvas` 及 `WasmOgreEngine::create_with_offscreen_canvas`，并于 `@ogre-wm/sdk` 添加 [ogre-worker-host.ts](packages/sdk/src/worker/ogre-worker-host.ts)（`attachOgreWorkerHost`）。
* 扩充 [verify-web-e2e.py](scripts/verify-web-e2e.py) 实测覆盖 Debug AABB 叠加层、OGRE 粒子系统、动画 Cross-Fade 与画布射线拾取；添加 [sync-version.sh](scripts/sync-version.sh) 统一同步 Rust / npm / Android 版本号至 `0.7.0`。

## v0.6.0 (2026-12-23)

### 多骨架独立动态偏移 GPU 蒙皮
* 升级 [pipeline.rs](crates/ogre-render/src/pipeline.rs) 的 `u_skin` 绑定为动态偏移多骨架调色板缓冲（`INITIAL_SKIN_CAPACITY = 8`，支持自动倍增扩容），槽位 `0` 保留给未蒙皮对象之单位矩阵，槽位 `1..N` 通过 `update_skin_palette(slot, matrices)` 驱动多角色独立骨骼变形。
* 扩充 `ogre-core`（`Entity::skin_index`、`SceneManager::set_entity_skin`）与 `ogre-render`（`InstancedBatch` 依 `(material_id, mesh_id, skin_index, cast_shadows)` 分群批量），并添加 Metal 离屏双骨架独立变形 GPU 像素回归测试（`gpu_v06_multi_skeleton_independent_deformation`）。

### glTF 内嵌纹理自动解码桥接与 PBR Clearcoat 扩充
* [gltf_loader.rs](crates/ogre-assets/src/gltf_loader.rs) 激活 `gltf` `extensions` 读取 `KHR_materials_clearcoat`（`clearcoatFactor` / `clearcoatRoughnessFactor`），并保留节点 `skin_index`。
* `ogre-wasm`、`@ogre-wm/sdk`（`SceneManager::loadGltfWithTextures`）与 `ogre-mobile`（C-ABI / JNI / Swift / Kotlin）实现 glTF 内嵌图像占位与零 WASM 解码膨胀之平台原生解码替换（`replace_texture_rgba`）。

### 阴影渲染品质与控制优化
* 添加 `SceneManager::set_entity_cast_shadows` 与 `InstancedBatch::cast_shadows`，于 Pass 1 CSM 阴影通道略过不投射阴影之几何体（如接收地面）。
* [pbr.wgsl](crates/ogre-render/src/shaders/pbr.wgsl) 升级 `sample_csm_shadow_pcf` 加入级联边界 15% 平滑混合（Cascade Boundary Blending），消除级联接缝跳变。

## v0.5.0 (2026-12-22)

### OGRE 经典生态深度兼容
* 添加 [ogre_skeleton.rs](crates/ogre-assets/src/ogre_skeleton.rs)：支持 OGRE `.skeleton.xml` 与二进制 `.skeleton` 解析与逆绑定矩阵重建。
* 添加 [ogre_particle.rs](crates/ogre-assets/src/ogre_particle.rs)：支持 `.particle` 脚本解析与 DOD SoA 粒子仿真器，并通过 `RenderQueue::push_extra_instances` 以单一 GPU Instanced Draw Call 绘制。
* 添加 [ogre_compositor.rs](crates/ogre-assets/src/ogre_compositor.rs)：支持经典 `.compositor` 脚本直译并套用至 `CompositorConfig`。

### 可视化调试绘制层、解耦物理接口与 Web Worker / WebXR
* 添加 [debug.wgsl](crates/ogre-render/src/shaders/debug.wgsl) 与 [debug_draw.rs](crates/ogre-render/src/debug_draw.rs)：世界空间深度测试 `LineList` 管线，支持实体 AABB 线框与光源方向 Gizmo 调试叠加层。
* 添加 [physics.rs](crates/ogre-core/src/physics.rs)：解耦 `PhysicsWorld` Trait（含 `physics` Feature Gate）与零依赖内置 `SimplePhysicsWorld` 刚体解算器。
* `@ogre-wm/sdk`（`0.5.0`）添加 `OffscreenCanvas` Web Worker 客户端（[ogre-worker.ts](packages/sdk/src/worker/ogre-worker.ts)）与 WebXR 视口控制（[webxr-session.ts](packages/sdk/src/xr/webxr-session.ts)）。

## v0.4.0 (2026-12-22)

### Cascaded Shadow Maps（CSM）与高级 PBR 渲染
* 将方向光阴影升级为 3 级联 CSM 图集（`1536 x 512` `Depth32Float`，单一 `RenderPass` 搭配动态偏移 `ShadowCascadeUniform` 与 `set_viewport`），[pbr.wgsl](crates/ogre-render/src/shaders/pbr.wgsl) 依视空间深度自动选择级联运行 3x3 PCF 滤波，并实现聚光灯平滑锥角衰减（Spot Light Cone Attenuation）。
* 添加非均匀缩放法线矩阵（`cofactor_mat3` Inverse-Transpose）、PBR Clearcoat 双层镜面反射、Double-Sided 专用管线与背面法线翻转（`@builtin(front_facing)`），以及 glTF / 进程 Morph Targets 变形网格（`MeshData::evaluate_morphed`），并通过 Metal 离屏 GPU 像素回归测试。

### GPU 资源生命周期 GC 与自动 LOD
* [pipeline.rs](crates/ogre-render/src/pipeline.rs) 添加 `unload_mesh`、`unload_texture`、`gc_unused_resources` 与 `GpuResourceStats` 显存监控。
* `ogre-core` 添加 `LodLevel` 与 `SceneManager::set_entity_lods`，于视锥裁剪抽取阶段依相机距离自动切换网格细致度。
* [build-wasm.sh](scripts/build-wasm.sh) 清除 `wasm-pack` 产生的内层 `.gitignore`，使 `npm pack` 完整封装双 WASM 包。

## v0.3.0 (2026-12-22)

### 移动端交互 HUD 与多 ABI `.aar` 库
* iOS [OgreMetalView.swift](apps/mobile-shell/ios/OgreMetalView.swift) 与 [OgreDemoApp.swift](apps/mobile-shell/ios/OgreDemoApp/OgreDemoApp.swift) 添加即时 FPS / Draw Call 回报、点击射线拾取（`UITapGestureRecognizer`）、HDRI 环境分段切换器与动画 Cross-Fade 按钮。
* Android 拆分可重用库模块 `:ogre-sdk`（`com.android.library`），[build-android.sh](scripts/build-android.sh) 同步编译 `arm64-v8a`（16 KB 分页对齐）与 `armeabi-v7a`，可通过 `./gradlew :ogre-sdk:assembleRelease` 产出标准多 ABI `.aar`；[MainActivity.kt](apps/mobile-shell/android/app/src/main/java/org/ogrewm/mobile/MainActivity.kt) 补齐即时交互 HUD。

### Web 框架封装与包发布预演
* `@ogre-wm/sdk` 添加无额外运行时依赖之 React（`mountOgreForReact`）与 Vue 3（`mountOgreForVue` / `createOgreVueDirective`）封装，补齐 `files` / `exports` 清单并通过 `npm pack --dry-run` 验证。

## v0.2.0 (2026-12-22)

### GPU 骨骼蒙皮与动画管线
* 扩充 `Vertex`（56 bytes，含 `JOINTS_0` `Uint16x4` 与 `WEIGHTS_0` `Float32x4`），[gltf_loader.rs](crates/ogre-assets/src/gltf_loader.rs) 完整提取并范式 glTF 蒙皮权重。
* 添加 `AnimationPlayer`（支持循环播放、倍速与双片段 Cross-Fade 混合）与 3 关节进程测试骨架（`MeshData::skinned_beam` + `Skeleton::procedural_wave_rig`）。
* [pbr.wgsl](crates/ogre-render/src/shaders/pbr.wgsl) 与 [shadow.wgsl](crates/ogre-render/src/shaders/shadow.wgsl) 接入 64 关节 `SkinUniform`（4096 bytes，兼容 WebGL 2），动画角色与即时阴影同步变形，并通过 Metal 离屏 GPU 像素回归测试。

### 真实 Split-Sum HDRI IBL 与 KTX2 硬件压缩纹理
* 添加 [ibl.rs](crates/ogre-render/src/ibl.rs)：零外部依赖 Radiance `.hdr` 解析器、5 层 Mipmap 粗糙度预滤波环境贴图与 64x64 GGX BRDF 积分 LUT，取代进程半球近似。
* 扩充 [texture.rs](crates/ogre-assets/src/texture.rs) 与 `GpuTexture::from_texture_data`：支持 KTX2 Level-Index 解析与 BC7 / ETC2 / ASTC 硬件压缩区块直传 GPU（依设备能力自动降级）。

### 3D 射线拾取与移动端 API 对齐
* 于 `ogre-core` 添加 `Ray`、`Camera::screen_point_to_ray` 与 `SceneManager::pick_entity_at_screen`（AABB Slab 交点拾取）。
* 于 `ogre-mobile`（C-ABI、Android JNI、Swift 与 Kotlin）全面对齐 `ogre_mobile_set_environment`、`ogre_mobile_load_hdr_environment`、`ogre_mobile_load_ktx2_texture`、`ogre_mobile_play_animation`、`ogre_mobile_pick_screen_point` 与完整 glTF 场景节点实例化。
* 更新 `@ogre-wm/sdk` 与 Web Playground，添加动画 Cross-Fade 切换、`.hdr` 上传与画布点击 3D 对象拾取，纯 WebGPU WASM 压缩体积维持 227.9 KB gzip（低于 400 KB 门槛）。

## v0.1.0 (2026-12-22)

### 内核引擎与渲染
* 创建 `ogre-core`：64-bit 世代 Handle、SoA `TransformStorage`、六平面视锥裁剪（`Frustum` / `Aabb`）、经典 OGRE `SceneManager` / `Camera` / `Light` / `Entity`。
* 创建 `ogre-render`：统一 `wgpu` 渲染管线，支持 Directional Shadow Map（3x3 PCF）、GPU Instancing 批量器、Cook-Torrance GGX PBR（Albedo / Normal / ORM / Emissive 贴图与 3 种 HDRI 环境默认）、透明对象由远至近排序 Pass，以及 Compositor 后处理（Bloom / FXAA / ACES Tone Mapping）。
* 添加无头 GPU 离屏像素回归测试（`render_offscreen_rgba`）。

### 资产管线
* 创建 `ogre-assets`：无软件图像解码器膨胀之 glTF 2.0 场景树与蒙皮动画加载器、KTX2 头部解析器、经典 OGRE `.material` / `.mesh.xml` / 二进制 `.mesh` / DotScene `.scene` 解析器。

### Web 与 Mobile 跨平台
* 创建双 WASM 包构建（`wasm-webgpu` 201.7 KB gzip / `wasm-webgl` 743.7 KB gzip）与 `@ogre-wm/sdk`（含 `OrbitCameraController` 与 `createImageBitmap` 贴图上传）。
* 创建 `ogre-mobile`（iOS Metal C-ABI + Android JNI `ANativeWindow` 桥接 + `SurfaceLifecycleState` 状态机）、Swift Package（`Package.swift`）与 iOS / Android 示例 App。
* 创建交互式 Web Playground & Scene Inspector、GitHub Actions CI / Release / Pages 工作流与实测性能基准报告。
