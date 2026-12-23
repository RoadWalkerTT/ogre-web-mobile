# 貢獻指南（Contributing Guide）

**繁體中文** · [English](CONTRIBUTING.en.md)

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

4. 同一 Pull Request 同步更新繁體中文及英文文件；詳見[翻譯維護](docs/README.md)。
5. 提交或封裝前，檢查作者／提交者身分與檔案不得暴露私人電郵、帳戶路徑、憑證或其他敏感資料；使用適當的公開提交身分與儲存庫相對路徑。
