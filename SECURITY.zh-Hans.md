# 安全策略

[English](SECURITY.md) · [繁體中文](SECURITY.zh-Hant.md) · **简体中文**　|　[文档目录](docs/README.zh-Hans.md)

## 受支持的版本

| 版本 | 是否支持 |
| :--- | :--- |
| 1.0.x | 是 |
| < 1.0.0 | 否 |

## 通报安全漏洞

如果发现 OgreWM 的安全问题，例如 `crates/ogre-mobile` 的 Rust unsafe FFI 边界、绕过 WGSL 着色器验证的情况，或 `crates/ogre-assets` 的二进制资产解析器漏洞，请使用本仓库的 GitHub Security Advisories 私下通报。请勿创建公开的 Issue。

通报时请提供以下数据。
1. 受影响的版本、平台和图形后端（WebGPU / WebGL 2 / Metal / Vulkan）。
2. 最少的重现步骤或格式错误的输入样本。
3. 预期行为与实际结果。
