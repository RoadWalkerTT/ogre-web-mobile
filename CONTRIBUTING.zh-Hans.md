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

## 回归性质测试

请在仓库根目录执行。需要 Rust 及 `wasm32-unknown-unknown` 目标、`wasm-pack`、可供 wgpu 无头渲染的设备、Node.js 24 和 Python 3。

```sh
npm ci
npx playwright install chromium
npm run test:properties
```

| 修复历史 | 应保持的性质 | 测试位置 |
|---|---|---|
| 1.0.1–1.0.3 | 传统网格、骨架、KTX2 和 HDR 读取器检查边界、循环、截断和解码大小。 | `ogre-assets` + `ogre-render` → `src/properties.rs` |
| 0.9–1.2 | glTF 保留父子关系、UV 集合、拓扑、骨架索引和色彩空间。加载失败时只释放该次导入的预留资源。 | `ogre-{assets,wasm,mobile}` + `gltf.properties.test.ts` |
| 0.7–1.0.6 | 切换渲染后端、重试 Worker 或中断框架挂载后，只保留一个所有者和一个渲染循环。 | `{lifecycle,worker,xr}.properties.test.ts` |
| 1.0.3–1.1 | 批量操作失败时不会局部写入。两个 WASM 版本都使用有效的句柄拾取对象，并保留 Unicode 名称。 | `ogre-core` + `scene.properties.test.ts` |
| 1.1 | 每次转动都生效。变更父节点、外观、装备和 GPU 同步状态后，角色身份与绘制顺序保持正确。 | `procedural/{motion,state}.properties.test.ts` |
| 1.1–1.3 | 缓存画面和直接渲染的像素相同。几何、色调、灯光和姿势改变时使旧数据失效。 | `procedural/renderer.test.ts` + `scripts/verify-packed-web.mjs` |
| 1.3 | 射线检测忽略未跟踪的地面。相对父节点更新时保留局部缩放。 | `ogre-physics-rapier/src/properties.rs` |
| Vulkan | Vulkan 超时最多重试一次。丢失帧时不采用自适应试验结果。 | `pipeline/{scheduler,vulkan}.rs` + `timing.properties.test.ts` |
| SDK / CI | 两个 WASM 包和所有公开导出项都必须存在。重复同步同一版本不会改变文件。 | `scripts/test_{web_sdk_archive,privacy_gates}.py` |

Rust 使用 `PROPTEST_RNG_SEED`。SDK 使用 `FC_SEED` 和 `FC_RUNS`。`OGRE_GPU_CASES` 指定每个 Chromium 后端的案例数。要在构建后重现缩减的失败案例，请使用错误消息中的 `FC_SEED` 和 `FC_PATH`，只运行该项性质测试。修复问题时保留最小的合成案例。模拟浏览器生命周期和调度事件无法测量真机耗时。

```sh
FC_SEED=42 FC_PATH=0 node --test --test-name-pattern='per-instance linear tints' packages/sdk/dist/procedural/renderer.test.js
```

## 正式发布审批

暂缓发布期间，请勿设置仓库变量 `OGREWM_RELEASE_APPROVAL`。只有在正式发布获得明确批准后，才可按已审核的标签和提交设置为 `vX.Y.Z@<完整提交 SHA>`，并在流程结束后清除。切勿移动现有标签或恢复已下架的文件。

[发布流程](.github/workflows/release.yml) 会在每次发布前重新核对标签。四个 GitHub 下载文件须与已批准的清单一致，才可发布到软件包仓库。每个软件包发布后，流程会重新下载并比对。如有差异，相关任务会停止，已上传的文件仍会保留。请先私下调查再决定是否重试。
