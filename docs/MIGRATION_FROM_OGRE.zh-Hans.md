# 从经典 OGRE 1.x / Ogre-Next 迁移至 OgreWM 指南

[English](MIGRATION_FROM_OGRE.en.md) · [繁體中文](MIGRATION_FROM_OGRE.md) · **简体中文**　|　[文档目录](README.zh-Hans.md)

本指南为既有 OGRE（C++ `OGRECave/ogre` 或 `Ogre-Next`）开发者提供对照映射、资产兼容范围与跨平台生命周期注意事项，协助快速将既有场景与工作流迁移至 OgreWM（Rust `wgpu` 内核 + TypeScript / Swift / Kotlin 接口）。

---

## 一、 内核类与 API 对照

| Classic OGRE / Ogre-Next（C++） | OgreWM Rust 内核（`ogre-core` / `ogre-render`） | OgreWM Web SDK（`@ogre-wm/sdk`） | 备注 |
| :--- | :--- | :--- | :--- |
| `Ogre::Root` | `PbrRenderer` + `SceneManager` | `OgreRoot.create(options)` | 自动选择 WebGPU 轻量包，不支持时降级 WebGL 2 |
| `Ogre::SceneManager` | `ogre_core::SceneManager` | `root.getSceneManager()` | 外部维持经典 OOP 接口，内部采 SoA 连续内存 |
| `Ogre::SceneNode` | `NodeHandle`（64-bit 世代索引） | `SceneNode`（封装 `bigint` Handle） | 杜绝悬垂指针与 Use-After-Free |
| `Ogre::Entity` | `EntityHandle` + `Entity` | `Entity` / `node.attachNewEntity(...)` | 支持独立 `skin_index`、`cast_shadows` 与距离 LOD |
| `Ogre::Camera` | `ogre_core::Camera` | `root.setCameraPosition/Target` | 支持 `screen_point_to_ray` 与 3D 射线拾取 |
| `Ogre::Light` | `ogre_core::Light` | 内置多光源数组（Directional / Point / Spot） | 方向光支持 3 级联 CSM 与 15% 边界平滑混合 |
| `Ogre::HlmsPbsDatablock` | `ogre_assets::PbrMaterial` | `loadOgreMaterialScript` / `loadGltfWithTextures` | 支持 Metallic-Roughness、Clearcoat、Double-Sided 与法线贴图 |
| `Ogre::SkeletonInstance` | `Skeleton` + `AnimationPlayer` | `spawnSkinnedBeam` / `playAnimation` | 动态偏移多骨架 GPU 调色板（槽位 `1..N`，每骨架最高 64 关节） |
| `Ogre::ParticleSystem` | `ogre_assets::ParticleSystem` | `sm.loadOgreParticleScript(...)` | DOD SoA 仿真并合并为单一 GPU Instanced Draw Call |
| `Ogre::CompositorWorkspace` | `ogre_render::CompositorConfig` | `root.setCompositor(...)` / `loadOgreCompositorScript` | 支持 HDR 离屏、Bloom、FXAA、ACES 与 Split-Sum HDRI IBL |

---

## 二、 经典 OGRE 资产格式兼容矩阵（v0.8.0）

| 资产格式 | 解析器模块 | 支持程度与行为说明 |
| :--- | :--- | :--- |
| **glTF 2.0（`.glb` / 内嵌 `.gltf`）** | [gltf_loader.rs](../crates/ogre-assets/src/gltf_loader.rs) | 一等公民格式：完整节点阶层、PBR 材质、`KHR_materials_clearcoat`、Morph Targets、多骨架蒙皮动画，以及零 WASM 膨胀之内嵌贴图原生解码桥接（`loadGltfWithTextures`） |
| **OGRE `.material`** | [ogre_material_parser.rs](../crates/ogre-assets/src/ogre_material_parser.rs) | 采用统一词法器 [ogre_lexer.rs](../crates/ogre-assets/src/ogre_lexer.rs)，同时支持多行与单行 `{ ... }` 语法；转译 `diffuse`、`specular`、`emissive`、`clearcoat`、`cull_hardware none`、`scene_blend`、`alpha_rejection`、`depth_write` 与 `texture_unit` |
| **OGRE `.mesh.xml` 与二进制 `.mesh`** | [ogre_xml_parser.rs](../crates/ogre-assets/src/ogre_xml_parser.rs) / [ogre_binary_mesh.rs](../crates/ogre-assets/src/ogre_binary_mesh.rs) | 支持经典 `MeshSerializer_v1.100` 区块与 XML 子网格几何、法线与 UV |
| **OGRE DotScene（`.scene`）** | [ogre_xml_parser.rs](../crates/ogre-assets/src/ogre_xml_parser.rs) | 支持嵌套 `<node>` 位置 / 旋转 / 缩放与 `<entity>` 材质名称映射 |
| **OGRE `.skeleton.xml` 与二进制 `.skeleton`** | [ogre_skeleton.rs](../crates/ogre-assets/src/ogre_skeleton.rs) | 支持骨骼阶层重建、逆绑定矩阵计算与关键帧动画加载 |
| **OGRE `.particle`** | [ogre_particle.rs](../crates/ogre-assets/src/ogre_particle.rs) | 支持 `particle_system`、`quota`、`emitter` 与 `affector`（`LinearForce`）脚本，同时兼容多行与单行语法 |
| **OGRE `.compositor`** | [ogre_compositor.rs](../crates/ogre-assets/src/ogre_compositor.rs) | 支持 `shadows`、`tone_mapping`、`fxaa`、`exposure`、`bloom_intensity`、`ibl_intensity` 与 `environment` 声明 |
| **KTX2（`.ktx2`）与 Radiance HDR（`.hdr`）** | [texture.rs](../crates/ogre-assets/src/texture.rs) / [ibl.rs](../crates/ogre-render/src/ibl.rs) | 支持 KTX2 Level-Index 与 BC7 / ETC2 / ASTC 硬件压缩直传；支持未压缩与 RLE Radiance `.hdr` 动态预滤波环境贴图 |

---

## 三、 架构差异与迁移注意事项

### 1. 内存模型与所有权（无裸指针）
1. Classic OGRE 直接在堆积配置 `SceneNode*` 与 `Entity*`，容易在删除父节点后误用悬垂指针。
2. OgreWM 所有场景对象皆返回 64-bit 世代 Handle（`index` + `generation`）。对象删除后，旧 Handle 操作会返回明确错误，不会造成内存崩溃。

### 2. 异步初始化与主线程卸载（Web）
1. WebGPU / WebGL 2 设备请求属于异步操作，必须通过 `await OgreRoot.create({ canvas })` 初始化。
2. 若主线程 UI 负载高，可改用 `OgreOffscreenWorkerClient` 与 `attachOgreWorkerHost` 将 `OffscreenCanvas` 转交专用 Web Worker 运行渲染循环。

### 3. 移动端 Surface 生命周期（iOS / Android）
1. iOS 不可在背景状态提交 Metal Command Buffer；`OgreMetalView` 已自动监听 `willResignActive` / `didBecomeActive` 并通过 `SurfaceLifecycleState` 状态机阻断背景提交。
2. Android 不可在单一 `wgpu::Instance` 同时激活 Vulkan 与 GLES（会导致 `VK_ERROR_NATIVE_WINDOW_IN_USE_KHR`），且必须于 `surfaceDestroyed` 卸载 Surface 并释放 `ANativeWindow*`；使用 `:ogre-sdk` 的 `OgreSurfaceView` 即可自动遵守此契约。

### 4. 固定功能管线与着色器迁移
1. OgreWM 移除所有固定功能管线（Fixed-Function Pipeline），统一采用 WGSL 单一来源并由 `wgpu` / `naga` 转译至各平台原生着色器语言。
2. 既有的 Blinn-Phong `.material` 脚本可直接通过 `loadOgreMaterialScript` 转译为 Metallic-Roughness PBR 参数，无需手动重写所有材质档。
3. 导入第三方 glTF 2.0 资产前请对照 [API.md](API.zh-Hans.md) 第四节之支持与拒绝矩阵：仅支持三角形拓扑（含 Strip / Fan 展开）、每骨架上限 64 关节（含有效权重索引检查）与骨骼 `LINEAR` / `STEP` 动画；若旧资产含超过 64 关节之骨架、`CUBICSPLINE`、非关节节点动画或线段拓扑，需先于离线导出器切分骨架或烘焙为线性骨骼关键帧与三角形网格。
