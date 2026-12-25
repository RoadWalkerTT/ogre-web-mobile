# ADR-0002：對外經典 OGRE 場景圖 API 與內部 DOD PBR 管線分離

[English](0002-hybrid-ogre-api.en.md) · **繁體中文** · [简体中文](0002-hybrid-ogre-api.zh-Hans.md)　|　[文件目錄](../README.md)

## 狀態
已定案（Accepted）

## 背景與問題
經典 OGRE 1.x 的物件導向場景圖 API（`SceneManager`、`SceneNode`、`Entity`、`Camera`）對開發者直覺且易於上手，但其堆積物件分散配置在現代多核 CPU 與批次渲染下效能不佳。相對地，Ogre-Next 的 DOD 與 HLMS 設計效能優異，但 API 門檻較高且與舊資產不相容。

## 決策
採取「對外介面與內部儲存解耦」的混合架構：
1. **對外層（`@ogre-wm/sdk` 與 `SceneManager` 外觀）**：維持經典 OGRE 命名與階層操作語意，降低既有 OGRE 與 Web 3D 開發者的學習成本。
2. **內部核心（`ogre-core` / `ogre-render`）**：以 64-bit 世代 Handle（`index + generation`）取代原始物件指標，所有轉換資料以 SoA（Structure of Arrays）連續陣列存放，每幀批次更新世界矩陣並提取給 PBR 渲染管線。
3. **資產層（`ogre-assets`）**：以 glTF 2.0 作為標準工作流，同時內建 `.material` 文本腳本解析器，將傳統 Blinn-Phong 參數映射至 PBR 材質模型。

## 後果與權衡
### 優勢
1. TypeScript 開發者可無痛使用熟悉物件操作，同時享有底層 DOD 批次更新與零懸垂指標安全性。
2. 透過中立 `PbrMaterial` IR，未來可持續擴充 `.mesh` / `.scene` 解析器而不影響渲染器程式碼。

### 代價與風險
1. 傳統 `.material` 腳本的 Blinn-Phong 參數轉換至 PBR 僅能達到視覺近似，無法保證與舊版固定管線逐像素完全一致。
