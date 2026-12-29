# ADR 0004 · 实例更新与共享网格的生命周期

[English](0004-instance-updates.en.md) · [繁體中文](0004-instance-updates.md) · **简体中文**　|　[文档目录](../README.zh-Hans.md)

已采纳

## 背景

修改材质可能使实例移到另一个绘制批次。多个角色也可以共享几何数据，各自变换姿势。两种情况都需要稳定识别要修改的对象。

## 决策

- `updateInstances` 以 `BigUint64Array` 接收同一场景内互不重复的有效实体句柄。Rust 先验证整个批次，再应用更改。省略的列保留原值。每个提供的列都须为每个句柄提供一条记录。
- `transforms` 使用 `Float32Array`，依次存放局部位置 XYZ、四元数 XYZW 和缩放 XYZ，共 10 个浮点数。欧拉角格式以弧度存放俯仰、偏航和滚转角，每条记录共 9 个浮点数。每个节点在同一批次只能指定一次变换。`materialIds` 使用 `Uint32Array`，`visibility` 使用值为 0 或 1 的 `Uint8Array`。
- `loadOgreMeshXmlHandles` 返回所属场景的网格句柄。调用 `releaseMesh` 或 `replaceMesh` 前，须移除所有引用，包括隐藏实体及各细节层级（LOD）的引用。替换成功时，同一槽位会取得新句柄，旧句柄随即失效。
- 程序化渲染接口的 `skin_batch` 以 `Uint8Array` 接收各组关节数，从槽位 1 起连续填入 1–256 组，每组 1–64 个关节。所有矩阵共用一个 `Float32Array`，每个关节按列优先顺序紧密存放 16 个有限浮点数。槽位 0 及已更新槽位中未使用的关节采用单位矩阵。旧版桥接接口逐组调用 `skin`。

## 影响

渲染器可以重排绘制数据，仅上传变动的范围。画面成功呈现后才更新拾取快照。CPU 修改顶点时，所有共享该顶点缓冲区的网格都会停用深度绘制时的接缝合并。

沿用 [ADR 0003](0003-animated-instances.zh-Hans.md) 每条 256 字节的任务布局。当 2–32 个兼容姿势共享顶点缓冲区时，WebGPU 将有效数量写在第一条任务的字节偏移量 132。Metal 采用分块工作组。Android Vulkan 可用 `OGRE_ANDROID_VULKAN_ANIMATION=1` 启用姿势分组。不符合条件时逐一处理姿势。WebGL 2 在顶点着色器中执行蒙皮。
