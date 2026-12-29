# OgreWM 使用文件

[English](README.en.md) · **繁體中文** · [简体中文](README.zh-Hans.md)　|　[OgreWM](../README.md)

先到[互動展示](https://roadwalkertt.github.io/ogre-web-mobile/)試用渲染器，或按照[安裝指南](../README.md)建立自己的場景。

## 教學

| 指南 | 實作內容 |
| --- | --- |
| [01 · 第一個 3D 場景](tutorials/01-hello-cube.md) | 建立畫布、軌道相機與旋轉立方體 |
| [02 · glTF 與 PBR](tutorials/02-gltf-pbr-textures.md) | 載入帶有貼圖的模型，設定環境光照與後處理 |
| [03 · OGRE 資產](tutorials/03-migrating-ogre-assets.md) | 用材質腳本、網格與 DotScene 檔案建立場景 |
| [04 · React、Vue 與行動平台](tutorials/04-react-vue-mobile-hud.md) | 整合框架元件並建立多 ABI Android 函式庫 |
| [05 · v1.3.0 進階渲染、GPU 剖析與物理外掛](tutorials/05-v130-rendering-profiling-physics.md) | Skybox、Kawase Bloom、MSAA 4x、GPU 計時、Rapier 物理與多框架樣板 |

## 平台整合

- [TypeScript SDK](../packages/sdk/README.zh-Hant.md) 介紹離線啟動、程序化幾何、角色動畫、3D 沙圈與 GPU 計時。
- [API 參考](API.md) 列出場景操作、原生介面、匯入限制與後端切換行為。
- [iOS 與 Android 範例](../apps/mobile-shell/README.md) 說明如何連接原生檢視元件。
- [OGRE 遷移指南](MIGRATION_FROM_OGRE.md) 對照新舊類別及資產格式。

## 引擎與專案

- [架構](ARCHITECTURE.md) · [效能基準](BENCHMARKS.md) · [發展計畫](ROADMAP.md) · [變更紀錄](../CHANGELOG.md)
- [為何採用 Rust 與 wgpu](adr/0001-rust-wgpu-core.md) · [場景圖與渲染管線的關係](adr/0002-hybrid-ogre-api.md)
- [動畫實例的 GPU 資料配置](adr/0003-animated-instances.md) · [實例更新與共用網格的生命週期](adr/0004-instance-updates.md)
- [貢獻指南](../CONTRIBUTING.md) · [安全性政策](../SECURITY.zh-Hant.md) · [MIT 授權條款](../LICENSE)
