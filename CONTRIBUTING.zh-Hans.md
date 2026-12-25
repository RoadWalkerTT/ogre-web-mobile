# 贡献指南（Contributing Guide）

[English](CONTRIBUTING.en.md) · [繁體中文](CONTRIBUTING.md) · **简体中文**　|　[文档目录](docs/README.zh-Hans.md)

## 一、 开发原则

1. **内核逻辑集中于 Rust**：场景图更新、视锥裁剪、资产解析与渲染排序皆实现于 `crates/`，TypeScript 与移动端封装仅负责平台生命周期、输入事件与开发者接口。
2. **禁止无文档之 `unsafe`**：所有涉及 FFI 或原生窗口指针（`ogre-mobile`）的 `unsafe` 区块，必须附上明确的 `// SAFETY:` 不变量说明。
3. **跨平台行为一致**：任何添加渲染功能必须明确标注其在 WebGPU、WebGL 2、Metal 与 Vulkan 四种后端的支持状态与降级策略。
4. **架构变更须附 ADR**：凡涉及数据结构布局、跨语言边界协定或公开 API 破坏性变更，必须于 `docs/adr/` 添加决策记录。

---

## 二、 提交流程

1. 从 `main` 创建功能分支，命名格式为 `feat/<topic>`、`fix/<topic>` 或 `docs/<topic>`。
2. 运行必要验证：
   * Rust：`cargo fmt --check`、`cargo clippy --workspace --all-targets`、`cargo test --workspace`
   * TypeScript：`npm run typecheck`、`npm run test:ts`
3. 提交 Pull Request 并于说明中附上修改动机、测试方式与受影响平台清单。

## 翻译文档

译本与原文放在同一个目录。未加语言后缀的页面保留原有语言。SDK 指南与安全策略以英文为原文，其余页面以繁体中文为原文。其他语言版本使用 `.en.md`、`.zh-Hant.md` 或 `.zh-Hans.md` 后缀。语言列应连到同一主题的译本，并提供相同语言的文档目录链接。更新示例时，请保持三个版本的指令、API 名称、数值上限与发行版本一致。
