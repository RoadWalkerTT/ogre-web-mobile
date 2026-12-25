# 安全性政策

[English](SECURITY.md) · **繁體中文** · [简体中文](SECURITY.zh-Hans.md)　|　[文件目錄](docs/README.md)

## 受支援的版本

| 版本 | 是否支援 |
| :--- | :--- |
| 1.0.x | 是 |
| < 1.0.0 | 否 |

## 通報安全漏洞

如果發現 OgreWM 的安全問題，例如 `crates/ogre-mobile` 的 Rust unsafe FFI 邊界、繞過 WGSL 著色器驗證的情況，或 `crates/ogre-assets` 的二進位資產解析器漏洞，請使用本儲存庫的 GitHub Security Advisories 私下通報。請勿建立公開的 Issue。

通報時請提供以下資料。
1. 受影響的版本、平台和圖形後端（WebGPU / WebGL 2 / Metal / Vulkan）。
2. 最少的重現步驟或格式錯誤的輸入樣本。
3. 預期行為與實際結果。
