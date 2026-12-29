# OgreWM 系统架构设计书（v1.3.0）

[English](ARCHITECTURE.en.md) · [繁體中文](ARCHITECTURE.md) · **简体中文**　|　[文档目录](README.zh-Hans.md)

## 一、 设计目标与边界

### 1. 内核目标
1. **单一内核覆盖 Web 与 Mobile**：以 Rust 搭配 `wgpu` 实现唯一渲染与场景引擎内核，统一输出 WebGPU、WebGL 2、iOS Metal 与 Android Vulkan / GLES 3.0。
2. **熟悉且低门槛的 OGRE 开发模型**：在 TypeScript / Swift / Kotlin 层维持经典 OGRE 概念（`OgreRoot`、`SceneManager`、`SceneNode`、`Entity`、`Camera`、`Light`）。
3. **现代 DOD 与 PBR 内部管线**：内部借鉴 Ogre-Next，将转换矩阵、视锥裁剪、距离 LOD、GPU Instancing 与粒子仿真置于 SoA 连续内存，消除 GC 停顿与跨边界往返开销。
4. **资产平滑迁移**：以 glTF 2.0 与 KTX2 为一等公民，同时通过统一大括号词法器兼容经典 OGRE `.material`、`.mesh`、`.scene`、`.skeleton`、`.particle` 与 `.compositor`。

### 2. 明确排除项目
1. 不支持固定功能管线（Fixed-Function Pipeline）与 Direct3D 9 / OpenGL ES 2.0。
2. 维持引擎轻量化边界：内核不强制捆绑重量级物理引擎（内核仅提供解耦 `PhysicsWorld` Trait 与零依赖内置 `SimplePhysicsWorld`，另提供可选独立插件包 `crates/ogre-physics-rapier`）与 UI 框架。
3. 不追求二进制 C++ ABI 兼容于 `OGRECave/ogre`。

---

## 二、 分层架构图

```text
+-------------------------------------------------------------------------+
|                        应用程序与开发者接口层                             |
|  Web: @ogre-wm/sdk (TS OOP / React & Vue / Worker Client+Host / WebXR)  |
|  iOS: Swift OgreMetalView (SPM)  |  Android: Kotlin OgreSurfaceView AAR |
+----------------------------------+--------------------------------------+
                                   |
        wasm-bindgen (Canvas /     |  C-ABI (iOS) / JNI ANativeWindow
        OffscreenCanvas Worker)    |  (Android arm64-v8a 16KB + armeabi-v7a)
                                   v
+-------------------------------------------------------------------------+
|                            平台桥接层                                    |
|            crates/ogre-wasm       |       crates/ogre-mobile            |
+-----------------------------------+-------------------------------------+
                                    |
                                    v
+-------------------------------------------------------------------------+
|                           Rust 引擎内核层                                |
|                                                                         |
|  +--------------------+  +--------------------+  +-------------------+  |
|  | crates/ogre-core   |  | crates/ogre-assets |  | crates/ogre-render|  |
|  |                    |  |                    |  |                   |  |
|  | - 64-bit Handle    |  | - glTF 2.0 + KHR   |  | - 4-Tile CSM+Spot |  |
|  | - Transform SoA    |  | - KTX2 + opt Zstd  |  | - Multi-Skin Pool |  |
|  | - Frustum + LOD    |  | - Unified Lexer    |  | - Skybox + IBL    |  |
|  | - 3D Raycast Pick  |  | - OGRE .material/  |  | - MSAA 4x + Morph |  |
|  | - PhysicsWorld     |  |   .mesh/.skeleton/ |  | - GpuTimer + SSIM |  |
|  |   (+ opt Rapier)   |  |   .particle/.comp  |  | - Kawase/ACES/FXAA|  |
|  +--------------------+  +--------------------+  +-------------------+  |
+-------------------------------------------------------------------------+
                                    |
                                    v
+-------------------------------------------------------------------------+
|                      底层图形 API（由 wgpu 转译）                         |
|  WebGPU (Web) | WebGL 2 (Web 降级) | Metal (iOS) | Vulkan/GLES (Android)|
+-------------------------------------------------------------------------+
```

---

## 三、 内核模块与渲染管线设计

### 1. `ogre-core`：世代索引、SoA 场景图、LOD 与射线拾取
1. **64-bit 世代 Handle**：所有 `SceneNode`、`Entity`、`Camera`、`Light` 以 32-bit `index` + 32-bit `generation` 识别，彻底杜绝跨语言边界之 Use-After-Free。
2. **SoA 转换保存与批量裁剪**：每帧依拓朴顺序批量计算脏节点世界矩阵，再以 Gribb-Hartmann 六平面视锥裁剪与相机距离 LOD（`LodLevel`）抽出可视实例。
3. **3D 射线拾取与解耦物理**：提供 `Camera::screen_point_to_ray` 与 AABB Slab 相交测试；`PhysicsWorld` Trait 允许外部替换任意物理引擎并通过 `sync_to_scene` 写回节点转换。

### 2. `ogre-assets`：统一资产中立表示与 OGRE 词法器
1. **零软件图像解码器设计**：`gltf_loader.rs` 提取 `KHR_materials_clearcoat`、`KHR_materials_unlit`、四槽位 `KHR_texture_transform`（有效坐标集仅限 `TEXCOORD_0`，其他 UV 坐标选择会明确拒绝）、显式顶点 `TANGENT`、Morph Targets、多骨架与内嵌图像原始字节，将 PNG / JPEG / WebP 解码委派至平台原生接口（Web `createImageBitmap`、iOS `UIImage`、Android `BitmapFactory`），避免 WASM 体积膨胀；可选 Feature `ktx2-transcode`（默认关闭）额外提供纯 Rust `ruzstd` KTX2 流式解压。
2. **统一大括号词法器（`ogre_lexer.rs`）**：以单一串流词法器驱动 `.material`、`.particle` 与 `.compositor` 解析器，同时支持传统多行与单行 `{ ... }` 语法。

### 3. `ogre-render`：多通道 PBR 与后处理管线
1. **Pass 1：4 分区 CSM + 聚光灯阴影图集（`2048 x 512` `Depth32Float`）**：于单一 `RenderPass` 内通过动态偏移 `ShadowCascadeUniform` 与 `set_viewport` 绘制方向光 3 级联（分区 0..2）与首盏聚光灯透视阴影（分区 3），略过 `cast_shadows == false` 批量，并于片元着色器运行 3x3 PCF 与 15% 级联边界平滑混合。
2. **Pass 2：Cook-Torrance GGX PBR、HDRI Skybox、可选 MSAA 4x 与调试叠加层**：
   * 两种 WASM 中的 WebGPU 后端都会为三盏平行光按需创建片元着色器。常规表面按不透明、双面和透明分组。只有同一组所有材质的清漆强度均为零时才移除第二层反射运算。改变光源类型、数量或不透明组的清漆状态会使不兼容的预录指令失效。仅当动画实例的材质标志正好为 72 时才固定采样分支。光照、纹理、颜色、花纹和阴影仍会实时更新。运行 `node scripts/verify-packed-web.mjs --lighting archive.tgz` 可验证直接绘制、画面复用和预录指令的切换效果。
   * Android Vulkan 可选用 `ogre-render/android-specialized-lights`。此 Cargo 功能为三盏平行光下的常规表面及标志为 72 的动画实例按需创建含常量的着色器。其他光源或动画材质会使用通用管线。WebGL 2、Metal 以及未启用此功能的 Vulkan 使用通用管线。
   * 整个场景的网格都符合条件且未使用骨骼或形变时，WebGL 2 仅读取绘制所需的顶点属性。Metal 和 Vulkan 可通过 Cargo 功能 `ogre-render/native-rigid` 启用相同路径，并同时启用 `native-paint`。此功能仅适用于单次采样，MSAA 沿用原有管线。若所有材质都只用法线贴图（标志 13）、不透明表面没有透明涂层，而且场景使用一盏平行光和一盏点光，则会缓存专用的不透明着色器。即使材质数据未变，仍会逐帧确认条件。相机、法线贴图、颜色、灯光和阴影仍可更新。
   * 上述平行光与点光的组合，以及三盏平行光的场景，在 WebGL 2 会展开直接光照循环。只有数组索引固定，位置、颜色、强度、衰减、阴影过滤和累加顺序均维持原有处理方式。其他组合沿用动态循环。打包测试会同时核对生成的 GLSL 索引。
   * 仅 iOS Metal 模拟器会在首次绘制成组动画网格时，先用同一组材质绘制一次，丢弃颜色和深度，再等待该次提交完成，以稳定首帧的纹理坐标梯度。启动测试须计入这次等待。实体设备不会执行该步骤。
   * WASM 使用 14 个无需对齐的 64 位整数逐位比较每条 112 字节的实例数据，优先检查平移。画面复用和差异上传共用上次提交的实例副本。重新分配缓冲区会清空副本。排序、材质、相机、光源和提交成功与否仍需分别验证。
   * `u_skin` 采动态偏移多骨架调色板缓冲（槽位 `0` 为单位矩阵，槽位 `1..N` 为独立角色骨架，自动倍增扩容），批量器依 `(material_id, mesh_id, skin_index, cast_shadows)` 分群减少状态切换。
   * WebGPU 在 2 至 32 个角色共用顶点缓冲区且顶点数相同时，每个工作组使用 64 个线程。每个线程仅读取一次顶点，依次应用每个角色独立的骨骼矩阵、形变权重和模型变换。首项任务在 256 字节的行内偏移 132 处记录有效任务数，列表缩短后不会处理旧数据。来源不同或只绘制阴影时沿用逐姿势路径。
   * 对符合条件的单次采样刚性场景，渲染器会检查所有接收阴影的物体边界，包括不投射阴影的物体。只有整个场景超出第一层阴影的分界和安全距离，才略过最近一层。两层的混合在分界前完成，每次深度比较均限制在该层的范围。遇到未知边界、形变、聚光灯阴影或接近分界的物体时保留完整贴图。要捕获所有层，可调用 `set_shadow_receiver_culling(false)`。
   * 支持非均匀缩放法线矩阵（`cofactor_mat3` Inverse-Transpose）、13-bit 八面体封装显式顶点 `TANGENT`（于 `@location(9) color_tangent: vec4<f32>` 维持 WebGL 2 16 属性上限）、`KHR_materials_unlit`、四槽位 `KHR_texture_transform`（有效坐标集仅限 `TEXCOORD_0`，其他 UV 坐标选择会明确拒绝）、PBR Clearcoat、Double-Sided 专用管线、Split-Sum HDRI IBL + HDRI Skybox 背景（`skybox.wgsl`）、运行期可选 MSAA 4x（WebGL 2 自动降级 1x），以及透明对象由远至近排序 Pass 与世界空间 `LineList` 调试叠加层。
3. **Pass 3：Compositor 与 Dual Kawase Bloom 后处理**：将 HDR 离屏纹理（`Rgba16Float`，WebGL 2 自动降级 `Rgba8Unorm`）经由多级 Dual Kawase Bloom（`bloom.wgsl`）、FXAA 与 ACES Filmic Tone Mapping 输出至目标 Surface，并于支持 `TIMESTAMP_QUERY` 之后端（WebGPU / Metal / Vulkan）经由 `GpuTimer` 回报各通道毫秒耗时。
4. **显存生命周期管理**：提供 `unload_mesh`、`unload_texture` 与 `gc_unused_resources` 主动回收未引用 VRAM。
5. **Android Vulkan 帧提交**。 `PbrRenderer` 将有变化的骨骼矩阵、实例变换与阴影参数写入可复用的暂存缓冲区。默认先提交阴影、场景与泛光，再获取交换链图像，最后由同一队列提交合成工作。若获取图像超时，只重试一次，不会重复提交场景。若表面丢失或过期，则重新配置并返回绘制次数为零的帧。WebGPU、WebGL 2、Metal 与 Android GLES 维持单次提交。设备须满足计算与存储缓冲区限制才能共享姿势计算，否则沿用顶点蒙皮。

   阴影绘制会在连续使用预先计算的位置时复用同一个位置缓冲区，通过基准顶点选择角色。共享几何数据时也能复用索引缓冲区。计算着色器每次读取两个 32 位数值，保持原有的每个顶点 120 字节布局和变形、UV、权重及颜色的精度。

   执行 `bash scripts/build-android.sh` 时设置 `OGRE_ANDROID_VULKAN_QUEUE=1` 即可试用 Android 队列优化。需要支持 `tomllib` 和 tar 数据过滤器的 Python 3.11.4 或更高版本、`patch` 及 Cargo 本地缓存中锁定的包。[构建辅助脚本](../scripts/android-vulkan/stage.py) 比对 SDK 和应用的锁定文件，在临时目录中为 wgpu-core 24.0.5 和 wgpu-hal 24.0.4 的副本应用补丁。常规 Cargo 构建沿用上游依赖。更新依赖时需重新验证补丁。

   启用后会先记录阴影、场景与泛光指令，获取交换链图像后将合成指令加入同一个命令缓冲区，只提交一次。如果获取图像失败，仍会提交一次已记录的上传和离屏指令，保持 GPU 和 CPU 副本一致。队列在提交前持有栅栏锁并查询进度，清理时只回收驱动程序已确认完成的工作。查询失败时沿用常规的提交后轮询。主动等待仍会查询实时进度。每个时间线信号量都会缓存已确认的最大完成值，只有无法确认上一次使用结束时才会等待，超时则避免过早复用信号量。

   设置 `OGRE_ANDROID_VULKAN_QUEUE=overlap` 后会先提交场景，再等待交换链图像。此模式沿用时间线检查，只允许带有标记的离屏场景延后一次资源清理轮询。合成时会执行轮询，若无法获取图像则由渲染器主动轮询。两次提交都保留栅栏和资源跟踪。

   `OGRE_ANDROID_VULKAN_QUEUE=adaptive` 会在运行时选择提交方式。显示帧默认沿用上述两次提交。调用 `PbrRenderer::set_offscreen_capture(true)` 后，场景、合成和全尺寸纹理复制会一起提交，省去交换链图像的获取与呈现。渲染器会复用目标、纹理视图和快照，直到尺寸变化或停止捕获。绘制后可通过 `captured_frame()` 访问使用表面格式的最新快照。如需保留快照，请在下一帧之前复制。将捕获设置为 `false` 即可恢复显示。这些方法仅适用于 Android，捕获需要 Vulkan。

   可独立设置 `OGRE_ANDROID_VULKAN_COVERAGE=1`，在颜色通道过滤不透明动画实例的三角形。计算着色器依据视口大小和设备的亚像素精度计算覆盖范围，精度上限为 8 位。每个方向预留一格的距离，另加 0.0075 像素容纳投影误差。`portable` 设置使用 4 位网格。过滤时保留索引顺序，阴影沿用完整网格。此功能需要标准采样位置、单个样本、宽高均为偶数且每边不超过 2048 像素、最多 32 个实例共享索引、支持计算、间接绘制和完整的 32 位绘制索引，以及足够的缓冲区容量。其他情况沿用普通实例绘制。`PbrRenderer::coverage_stats()` 会等待 GPU 完成，返回输入和提交的三角形数量及临时缓冲区字节数，仅供诊断结束后使用。 [ADR 0003](adr/0003-animated-instances.zh-Hans.md)

   构建时设置 `OGRE_ANDROID_VULKAN_COVERAGE=fused`，可在分类三角形时直接投影，并在计算前缀和时重置每个实例的计数器。这会把计算调度次数由四次减至三次，也省去暂存屏幕坐标的读写。共享顶点可能需要多次投影，建议在目标设备上比较两种模式。`1` 和 `portable` 仍使用投影缓存。采样位置、裁剪规则、保留边界和输出顺序均保持不变。

   在 Android Vulkan 构建中，可同时启用单次提交、覆盖范围过滤、异步图像获取和批量动画。这些选项不影响 WebGPU、WebGL 2 或 Metal。

   ```bash
   OGRE_ANDROID_VULKAN_QUEUE=1 OGRE_ANDROID_VULKAN_COVERAGE=1 \
   OGRE_ANDROID_VULKAN_PACING=1 OGRE_ANDROID_VULKAN_ANIMATION=1 \
   bash scripts/build-android.sh
   ```

   设置 `OGRE_ANDROID_VULKAN_PACING=1` 后，单次提交模式会在录制命令时由后台线程获取当前帧的交换链图像。一次只允许一个待处理的请求，合成前才等待结果。如果无法创建线程，则改用同步获取。调用 `set_offscreen_capture(true)` 后会跳过交换链，绘制后可通过 `captured_frame()` 读取快照。下一帧会覆盖快照。

   设置 `OGRE_ANDROID_VULKAN_ANIMATION=1` 后，共享同一顶点缓冲区且顶点数相同的 2 至 32 个兼容姿势可通过一次二维 GPU 调度计算。每个实例保留各自的骨骼矩阵、变形权重和模型变换。如果数据或设备限制不符，则逐一计算姿势。覆盖范围过滤会在计算前缀和时一并生成各材质的间接绘制命令。

   渲染图从显示或快照输出回溯所需的通道，并复用最近一次的执行计划。场景通道结束时保留解析后的颜色，并以 `StoreOp::Discard` 丢弃临时的深度和多重采样附件。

   Android 的 HDR 泛光在尺寸足够时，使用同一张 RGBA16Float 纹理上两个 mip 层级的独立视图。预过滤与降采样时会清除各自的目标，升采样时则加载半分辨率的结果进行加法混合。三组滤镜参数共用一个按设备要求对齐的 uniform 缓冲区。

   **Vulkan 自动调度。** 构建时搭配 `adaptive` 和 `auto`，即可比较分两次提交与提前获取图像后单次提交的效果。

   ```bash
   OGRE_ANDROID_VULKAN_QUEUE=adaptive OGRE_ANDROID_VULKAN_PACING=auto \
   OGRE_ANDROID_VULKAN_ANIMATION=1 OGRE_ANDROID_VULKAN_COVERAGE=1 \
   bash scripts/build-android.sh
   ```

   启用以上构建选项后，`PbrRenderer::set_android_submission("auto")` 选择默认的自动调度。传入 `"single"` 可在录制指令时并行获取图像，再一次提交。传入 `"split"` 则先提交场景，再获取显示图像。构建配置、后端或参数不支持时会返回 `false` 并保留当前策略。离屏捕获始终只提交一次。

   自动模式从单次提交开始，重置后跳过前 8 个间隔。每 20 帧中，若至少 10 帧在录制指令后仍需等待获取图像达 2.5 毫秒，且完成通知延迟少于 5 帧，就试用分段提交。采样间隔至少 4 帧，同一轮采样最多只有一个未完成的回调。若再提交两帧仍未收到通知，就逐帧计为延迟，直到收到为止。通知时间受 wgpu 处理回调的时机影响，只能提示队列可能积压，无法直接测量 GPU 执行时间。采样无需额外等待或轮询 GPU。

   切换时留出两个间隔，再取 20 个间隔，以中位数的两倍加上第 90 百分位数评分。试用策略的分数须降低超过 8% 才会胜出。试用分段提交时若有至少 5 帧完成通知延迟，也会回到单次提交。选定后保持 120 个间隔再恢复测量。若分段提交胜出，下一轮测量后会再次试用单次提交。获取图像失败、间隔达到 500 毫秒、调整尺寸、更改策略或切换捕获模式会重置测量并保留手动选择。

   `PbrRenderer::android_scheduler_pressure()` 依次返回录制后等待获取图像至少 2.5 毫秒的帧数、完成通知延迟的帧数和试用次数。计数跨重置累积。只有自动模式会采样完成通知并试用其他策略。

   `PbrRenderer::android_schedule_stats()` 返回 `([combined, split, switches], driver_us)`。前三项分别累计单次和两次提交模式下成功获取显示图像的次数，以及策略切换次数（含试用切换）。重新采样会保留计数。最近一次驱动程序获取图像的耗时以微秒计，包含重试，可能与命令录制重叠，与渲染线程剩余的等待时间有别。

   覆盖范围过滤在仅有一个候选像素中心时只测试一次。前缀和扫描交替使用两行暂存数据，每步同步一次。如果顶点着色器可以读取存储缓冲区，已备好姿势且共用索引缓冲区和索引数的兼容投影物体可用实例化方式绘制深度，各自保留世界坐标位置的偏移量。其他物体沿用原有阴影路径。

   `profile(true)` 成功后，可通过 `gpu_profile()` 非阻塞地读取最新结果。每个 `times.frame` 只计一次。`times.scene_ms` 已包含 `visibility_ms` 和 `main_ms`。`bloom_ms` 涵盖三个泛光通道，`times.post_ms` 仅测量合成。可选通道可能没有样本。两个时间戳可相同，解读零值前请确认 `pre_skin_recorded`。`skipped_frames` 累计回读槽占满、映射失败及时间戳无效造成的样本缺失。仅读取最新结果时还可能漏掉较早完成的样本。

---

## 四、 跨平台性能与稳定性控管

1. **双 WASM 包与体积卡关**：`wasm-webgpu`（纯 WebGPU）维持于 400 KB gzip 门槛内，无 WebGPU 浏览器才按需加载 `wasm-webgl`。
2. **Web Worker 渲染隔离**：通过 `PbrRenderer::from_offscreen_canvas` 与 `attachOgreWorkerHost`，将场景更新与 GPU 命令编码移出主 UI 线程。
3. **移动端安全状态机**：
   * iOS 通过 `SurfaceLifecycleState` 于 `willResignActive` 立即阻断 Metal 提交，防止背景崩溃。
   * Android 强制单一后端顺序探测（`VulkanOnly -> WebGl2Fallback`），防止 `ANativeWindow` 同时连接 Vulkan 与 EGL 触发 `VK_ERROR_NATIVE_WINDOW_IN_USE_KHR`，并以 `16 KB` 分页对齐链接 `arm64-v8a` 满足 Android 15+ 规范。
