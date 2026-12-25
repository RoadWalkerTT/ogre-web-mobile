# 貢獻指南（Contributing Guide）

[English](CONTRIBUTING.en.md) · **繁體中文** · [简体中文](CONTRIBUTING.zh-Hans.md)　|　[文件目錄](docs/README.md)

## 一、 開發原則

1. **核心邏輯集中於 Rust**：場景圖更新、視錐裁剪、資產解析與渲染排序皆實作於 `crates/`，TypeScript 與行動端封裝僅負責平台生命週期、輸入事件與開發者介面。
2. **禁止無文件之 `unsafe`**：所有涉及 FFI 或原生視窗指標（`ogre-mobile`）的 `unsafe` 區塊，必須附上明確的 `// SAFETY:` 不變量說明。
3. **跨平台行為一致**：任何新增渲染功能必須明確標註其在 WebGPU、WebGL 2、Metal 與 Vulkan 四種後端的支援狀態與降級策略。
4. **架構變更須附 ADR**：凡涉及資料結構布局、跨語言邊界協定或公開 API 破壞性變更，必須於 `docs/adr/` 新增決策紀錄。

---

## 二、 提交流程

1. 從 `main` 建立功能分支，命名格式為 `feat/<topic>`、`fix/<topic>` 或 `docs/<topic>`。
2. 執行必要驗證：
   * Rust：`cargo fmt --check`、`cargo clippy --workspace --all-targets`、`cargo test --workspace`
   * TypeScript：`npm run typecheck`、`npm run test:ts`
3. 提交 Pull Request 並於說明中附上修改動機、測試方式與受影響平台清單。

## 翻譯文件

譯本與原文放在同一個目錄。未加語言後綴的頁面保留原有語言。SDK 指南與安全性政策以英文為原文，其餘頁面以繁體中文為原文。其他語言版本使用 `.en.md`、`.zh-Hant.md` 或 `.zh-Hans.md` 後綴。語言列應連到同一主題的譯本，並提供相同語言的文件目錄連結。更新範例時，請保持三個版本的指令、API 名稱、數值上限與發行版本一致。
