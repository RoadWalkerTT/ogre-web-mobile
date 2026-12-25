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
   * `u_skin` 采动态偏移多骨架调色板缓冲（槽位 `0` 为单位矩阵，槽位 `1..N` 为独立角色骨架，自动倍增扩容），批量器依 `(material_id, mesh_id, skin_index, cast_shadows)` 分群减少状态切换。
   * 支持非均匀缩放法线矩阵（`cofactor_mat3` Inverse-Transpose）、13-bit 八面体封装显式顶点 `TANGENT`（于 `@location(9) color_tangent: vec4<f32>` 维持 WebGL 2 16 属性上限）、`KHR_materials_unlit`、四槽位 `KHR_texture_transform`（有效坐标集仅限 `TEXCOORD_0`，其他 UV 坐标选择会明确拒绝）、PBR Clearcoat、Double-Sided 专用管线、Split-Sum HDRI IBL + HDRI Skybox 背景（`skybox.wgsl`）、运行期可选 MSAA 4x（WebGL 2 自动降级 1x），以及透明对象由远至近排序 Pass 与世界空间 `LineList` 调试叠加层。
3. **Pass 3：Compositor 与 Dual Kawase Bloom 后处理**：将 HDR 离屏纹理（`Rgba16Float`，WebGL 2 自动降级 `Rgba8Unorm`）经由多级 Dual Kawase Bloom（`bloom.wgsl`）、FXAA 与 ACES Filmic Tone Mapping 输出至目标 Surface，并于支持 `TIMESTAMP_QUERY` 之后端（WebGPU / Metal / Vulkan）经由 `GpuTimer` 回报各通道毫秒耗时。
4. **显存生命周期管理**：提供 `unload_mesh`、`unload_texture` 与 `gc_unused_resources` 主动回收未引用 VRAM。

---

## 四、 跨平台性能与稳定性控管

1. **双 WASM 包与体积卡关**：`wasm-webgpu`（纯 WebGPU）维持于 400 KB gzip 门槛内，无 WebGPU 浏览器才按需加载 `wasm-webgl`。
2. **Web Worker 渲染隔离**：通过 `PbrRenderer::from_offscreen_canvas` 与 `attachOgreWorkerHost`，将场景更新与 GPU 命令编码移出主 UI 线程。
3. **移动端安全状态机**：
   * iOS 通过 `SurfaceLifecycleState` 于 `willResignActive` 立即阻断 Metal 提交，防止背景崩溃。
   * Android 强制单一后端顺序探测（`VulkanOnly -> WebGl2Fallback`），防止 `ANativeWindow` 同时连接 Vulkan 与 EGL 触发 `VK_ERROR_NATIVE_WINDOW_IN_USE_KHR`，并以 `16 KB` 分页对齐链接 `arm64-v8a` 满足 Android 15+ 规范。
