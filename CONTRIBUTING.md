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

## 回歸性質測試

請在儲存庫根目錄執行。需要 Rust 與 `wasm32-unknown-unknown` 目標、`wasm-pack`、可供 wgpu 無頭渲染的裝置、Node.js 24 和 Python 3。

```sh
npm ci
npx playwright install chromium
npm run test:properties
```

| 修正歷史 | 應保持的性質 | 測試位置 |
|---|---|---|
| 1.0.1–1.0.3 | 傳統網格、骨架、KTX2 和 HDR 讀取器檢查邊界、循環、截斷和解碼大小。 | `ogre-assets` + `ogre-render` → `src/properties.rs` |
| 0.9–1.2 | glTF 保留父子關係、UV 集合、拓撲、骨架索引和色彩空間。載入失敗時只釋放該次匯入的預留資源。 | `ogre-{assets,wasm,mobile}` + `gltf.properties.test.ts` |
| 0.7–1.0.6 | 切換渲染後端、重試 Worker 或中斷框架掛載後，只保留一個擁有者和一個渲染迴圈。 | `{lifecycle,worker,xr}.properties.test.ts` |
| 1.0.3–1.1 | 批次失敗時不會局部寫入。兩個 WASM 版本都使用有效的控制代碼拾取物件，並保留 Unicode 名稱。 | `ogre-core` + `scene.properties.test.ts` |
| 1.1 | 每次轉動都生效。變更父節點、外觀、裝備和 GPU 同步狀態後，角色身分與繪製順序保持正確。 | `procedural/{motion,state}.properties.test.ts` |
| 1.1–1.3 | 快取畫面和直接渲染的像素相同。幾何、色調、燈光和姿勢改變時使舊資料失效。 | `procedural/renderer.test.ts` + `scripts/verify-packed-web.mjs` |
| 1.3 | 射線檢測忽略未追蹤的地面。相對父節點更新時保留局部縮放。 | `ogre-physics-rapier/src/properties.rs` |
| Vulkan | Vulkan 逾時最多重試一次。遺失影格時不採用自適應試驗結果。 | `pipeline/{scheduler,vulkan}.rs` + `timing.properties.test.ts` |
| SDK / CI | 兩個 WASM 套件和所有公開匯出項目都必須存在。重複同步同一版本不會改變檔案。 | `scripts/test_{web_sdk_archive,privacy_gates}.py` |

Rust 使用 `PROPTEST_RNG_SEED`。SDK 使用 `FC_SEED` 和 `FC_RUNS`。`OGRE_GPU_CASES` 指定每個 Chromium 後端的案例數。要在建置後重播縮減的失敗案例，請使用錯誤訊息中的 `FC_SEED` 和 `FC_PATH`，只執行該項性質測試。修正問題時保留最小的合成案例。模擬瀏覽器生命週期和排程事件無法量度實機耗時。

```sh
FC_SEED=42 FC_PATH=0 node --test --test-name-pattern='per-instance linear tints' packages/sdk/dist/procedural/renderer.test.js
```

## 正式發佈審批

暫緩發佈期間，請勿設定儲存庫變數 `OGREWM_RELEASE_APPROVAL`。只有在正式發佈獲明確批准後，才可按已審查的標籤和提交設定為 `vX.Y.Z@<完整提交 SHA>`，並在流程結束後清除。切勿移動現有標籤或恢復已下架的檔案。

[發佈流程](.github/workflows/release.yml) 會在每次發佈前重新核對標籤。四個 GitHub 下載檔案須與已審批的清單一致，才可發佈至套件庫。每個套件發佈後，流程會重新下載並比對。如有差異，相關工作會停止，已上載的檔案仍會保留。請先私下調查再決定是否重試。
