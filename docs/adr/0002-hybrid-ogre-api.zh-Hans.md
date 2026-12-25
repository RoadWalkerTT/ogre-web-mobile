# ADR-0002：对外经典 OGRE 场景图 API 与内部 DOD PBR 管线分离

[English](0002-hybrid-ogre-api.en.md) · [繁體中文](0002-hybrid-ogre-api.md) · **简体中文**　|　[文档目录](../README.zh-Hans.md)

## 状态
已定案（Accepted）

## 背景与问题
经典 OGRE 1.x 的面向对象场景图 API（`SceneManager`、`SceneNode`、`Entity`、`Camera`）对开发者直觉且易于上手，但其堆积对象分散配置在现代多核 CPU 与批量渲染下性能不佳。相对地，Ogre-Next 的 DOD 与 HLMS 设计性能优异，但 API 门槛较高且与旧资产不兼容。

## 决策
采取「对外接口与内部保存解耦」的混合架构：
1. **对外层（`@ogre-wm/sdk` 与 `SceneManager` 外观）**：维持经典 OGRE 命名与阶层操作语义，降低既有 OGRE 与 Web 3D 开发者的学习成本。
2. **内部内核（`ogre-core` / `ogre-render`）**：以 64-bit 世代 Handle（`index + generation`）取代原始对象指针，所有转换数据以 SoA（Structure of Arrays）连续数组存放，每帧批量更新世界矩阵并提取给 PBR 渲染管线。
3. **资产层（`ogre-assets`）**：以 glTF 2.0 作为标准工作流，同时内置 `.material` 文本脚本解析器，将传统 Blinn-Phong 参数映射至 PBR 材质模型。

## 后果与权衡
### 优势
1. TypeScript 开发者可无痛使用熟悉对象操作，同时享有底层 DOD 批量更新与零悬垂指针安全性。
2. 通过中立 `PbrMaterial` IR，未来可持续扩充 `.mesh` / `.scene` 解析器而不影响渲染器代码。

### 代价与风险
1. 传统 `.material` 脚本的 Blinn-Phong 参数转换至 PBR 仅能达到视觉近似，无法保证与旧版固定管线逐像素完全一致。
