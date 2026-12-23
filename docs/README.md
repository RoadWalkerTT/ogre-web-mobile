# 技術文件（繁體中文）

**繁體中文** · [English](en/README.md) · [專案首頁](../README.md)

| 主題 | 繁體中文 | English |
| --- | --- | --- |
| 架構 | [系統架構](ARCHITECTURE.md) | [Architecture](en/ARCHITECTURE.md) |
| API | [API 參考手冊](API.md) | [API reference](en/API.md) |
| 效能 | [效能基準](BENCHMARKS.md) | [Benchmarks](en/BENCHMARKS.md) |
| 遷移 | [遷移指南](MIGRATION_FROM_OGRE.md) | [Migration](en/MIGRATION_FROM_OGRE.md) |
| 里程碑 | [Roadmap](ROADMAP.md) | [Roadmap](en/ROADMAP.md) |
| 教學 01 | [Hello Cube](tutorials/01-hello-cube.md) | [Hello cube](en/tutorials/01-hello-cube.md) |
| 教學 02 | [glTF 貼圖](tutorials/02-gltf-pbr-textures.md) | [glTF textures](en/tutorials/02-gltf-pbr-textures.md) |
| 教學 03 | [OGRE 資產](tutorials/03-migrating-ogre-assets.md) | [OGRE assets](en/tutorials/03-migrating-ogre-assets.md) |
| 教學 04 | [React/Vue 與行動端 HUD](tutorials/04-react-vue-mobile-hud.md) | [React/Vue and mobile HUD](en/tutorials/04-react-vue-mobile-hud.md) |
| ADR-0001 | [Rust 與 wgpu](adr/0001-rust-wgpu-core.md) | [Rust and wgpu](en/adr/0001-rust-wgpu-core.md) |
| ADR-0002 | [混合 API](adr/0002-hybrid-ogre-api.md) | [Hybrid API](en/adr/0002-hybrid-ogre-api.md) |
| 貢獻 | [貢獻指南](../CONTRIBUTING.md) | [Contributor guide](../CONTRIBUTING.en.md) |
| 發佈與私隱 | [發佈驗證指南](RELEASE_PRIVACY.md) | [Release privacy](en/RELEASE_PRIVACY.md) |
| 安全 | [安全政策](../SECURITY.zh-TW.md) | [Security policy](../SECURITY.md) |
| SDK | [SDK 說明](../packages/sdk/README.zh-TW.md) | [SDK README](../packages/sdk/README.md) |
| 行動端 | [原生掛載](../apps/mobile-shell/README.md) | [Native shell](../apps/mobile-shell/README.en.md) |
| 發行紀錄 | [完整變更紀錄](../CHANGELOG.md) | [English release history](../CHANGELOG.en.md) |

## 翻譯維護

- 保留既有繁體中文根目錄 README 與技術文件路徑；英文版使用 `README.en.md` 或 `docs/en/`。原以英文撰寫的安全政策及 SDK 說明則增加 `.zh-TW.md`。各頁提供語言切換與儲存庫相對連結。
- 公開 API、限制、範例、支援版本或發行行為有變更時，同一 Pull Request 必須同步更新兩種語言；保留程式識別字並確保範例可執行。完整變更紀錄以繁體中文記載，英文發行紀錄列出各版本摘要並連回詳細原文。
- 文件、範例、發行資產禁止包含本機絕對路徑、可辨認身分的資料或憑證；使用儲存庫相對連結。範例版本應與發行標籤保持同步。
- 送審前檢查相對連結與語言對應檔案。審查時核對兩種語言的技術內容，明確標記各平台限制。
