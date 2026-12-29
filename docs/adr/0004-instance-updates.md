# ADR 0004 · 實例更新與共用網格的生命週期

[English](0004-instance-updates.en.md) · **繁體中文** · [简体中文](0004-instance-updates.zh-Hans.md)　|　[文件目錄](../README.md)

已採納

## 背景

修改材質可能使實例移到另一個繪製批次。多個角色也可以共用幾何資料，各自變換姿勢。兩種情況都需要穩定識別要修改的物件。

## 決策

- `updateInstances` 以 `BigUint64Array` 接收同一場景內互不重複的有效實體控制代碼。Rust 先驗證整個批次，再套用變更。省略的欄位保留原值。每個提供的欄位都須為每個控制代碼提供一筆資料。
- `transforms` 使用 `Float32Array`，依序存放局部位置 XYZ、四元數 XYZW 和縮放 XYZ，共 10 個浮點數。歐拉角格式以弧度存放俯仰、偏航和滾轉角，每筆共 9 個浮點數。每個節點在同一批次只能指定一次變換。`materialIds` 使用 `Uint32Array`，`visibility` 使用值為 0 或 1 的 `Uint8Array`。
- `loadOgreMeshXmlHandles` 傳回所屬場景的網格控制代碼。呼叫 `releaseMesh` 或 `replaceMesh` 前，須移除所有參照，包括隱藏實體及各細節層級（LOD）的參照。替換成功時，同一槽位會取得新控制代碼，舊控制代碼隨即失效。
- 程序式渲染介面的 `skin_batch` 以 `Uint8Array` 接收各組關節數，從槽位 1 起連續填入 1–256 組，每組 1–64 個關節。所有矩陣共用一個 `Float32Array`，每個關節依欄優先順序緊密存放 16 個有限浮點數。槽位 0 及已更新槽位中未使用的關節採用單位矩陣。舊版橋接介面逐組呼叫 `skin`。

## 影響

渲染器可以重排繪製資料，僅上傳變動的範圍。畫面成功呈現後才更新點選快照。CPU 修改頂點時，所有共用該頂點緩衝區的網格都會停用深度繪製時的接縫合併。

沿用 [ADR 0003](0003-animated-instances.md) 每筆 256 位元組的工作配置。當 2–32 個相容姿勢共用頂點緩衝區時，WebGPU 將有效數量寫在第一筆工作的位元組偏移量 132。Metal 採用分塊工作群組。Android Vulkan 可用 `OGRE_ANDROID_VULKAN_ANIMATION=1` 啟用姿勢分組。不符合條件時逐一處理姿勢。WebGL 2 在頂點著色器中執行蒙皮。
