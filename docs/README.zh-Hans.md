# OgreWM 使用文档

[English](README.en.md) · [繁體中文](README.md) · **简体中文**　|　[OgreWM](../README.zh-Hans.md)

先到[交互展示](https://roadwalkertt.github.io/ogre-web-mobile/)试用渲染器，或按照[安装指南](../README.zh-Hans.md)创建自己的场景。

## 教程

| 指南 | 实现内容 |
| --- | --- |
| [01 · 第一个 3D 场景](tutorials/01-hello-cube.zh-Hans.md) | 创建画布、轨道相机与旋转立方体 |
| [02 · glTF 与 PBR](tutorials/02-gltf-pbr-textures.zh-Hans.md) | 加载带有贴图的模型，设置环境光照与后处理 |
| [03 · OGRE 资产](tutorials/03-migrating-ogre-assets.zh-Hans.md) | 用材质脚本、网格与 DotScene 文件创建场景 |
| [04 · React、Vue 与移动平台](tutorials/04-react-vue-mobile-hud.zh-Hans.md) | 集成框架组件并创建多 ABI Android 库 |
| [05 · v1.3.0 进阶渲染、GPU 剖析与物理插件](tutorials/05-v130-rendering-profiling-physics.zh-Hans.md) | Skybox、Kawase Bloom、MSAA 4x、GPU 计时、Rapier 物理与多框架模板 |

## 平台集成

- [TypeScript SDK](../packages/sdk/README.zh-Hans.md) 介绍离线启动、程序化几何、角色动画、3D 沙圈与 GPU 计时。
- [API 参考](API.zh-Hans.md) 列出场景操作、原生接口、导入限制与后端切换行为。
- [iOS 与 Android 示例](../apps/mobile-shell/README.zh-Hans.md) 说明如何连接原生视图组件。
- [OGRE 迁移指南](MIGRATION_FROM_OGRE.zh-Hans.md) 对照新旧类及资产格式。

## 引擎与项目

- [架构](ARCHITECTURE.zh-Hans.md) · [性能基准](BENCHMARKS.zh-Hans.md) · [发展计划](ROADMAP.zh-Hans.md) · [变更记录](../CHANGELOG.zh-Hans.md)
- [为何采用 Rust 与 wgpu](adr/0001-rust-wgpu-core.zh-Hans.md) · [场景图与渲染管线的关系](adr/0002-hybrid-ogre-api.zh-Hans.md)
- [动画实例的 GPU 数据布局](adr/0003-animated-instances.zh-Hans.md) · [实例更新与共享网格的生命周期](adr/0004-instance-updates.zh-Hans.md)
- [贡献指南](../CONTRIBUTING.zh-Hans.md) · [安全策略](../SECURITY.zh-Hans.md) · [MIT 授权条款](../LICENSE)
