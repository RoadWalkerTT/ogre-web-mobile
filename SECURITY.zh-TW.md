# 安全政策

**繁體中文** · [English](SECURITY.md)

## 支援版本

| 版本 | 支援 |
| :--- | :--- |
| 1.0.x | 是 |
| < 1.0.0 | 否 |

## 回報安全漏洞

若發現 OgreWM 的安全問題（包括 `crates/ogre-mobile` 的 Rust unsafe FFI 邊界、WGSL 著色器驗證繞過或 `crates/ogre-assets` 的二進位資產解析器），請經本儲存庫的 GitHub Security Advisories 私下回報，而非建立公開 Issue。

請提供：

1. 受影響版本、平台與圖形後端（WebGPU / WebGL 2 / Metal / Vulkan）。
2. 最小重現步驟或有問題的輸入測試檔案。
3. 預期行為與實際所見行為。

若報告涉及憑證、個人資料或本機路徑，請勿在公開 Issue、Pull Request 或日誌貼出敏感原文；以遮罩後的資料說明影響範圍並透過私下管道協調修復。
