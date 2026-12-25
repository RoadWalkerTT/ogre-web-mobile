# OgreWM 实测性能与产物体积基准报告（v1.0.0）

[English](BENCHMARKS.en.md) · [繁體中文](BENCHMARKS.md) · **简体中文**　|　[文档目录](README.zh-Hans.md)

本报告记录于本机环境（macOS Apple Silicon `aarch64-apple-darwin`、Rust 1.100.1、`wasm-pack` 0.15.2、Vite 6.4.6、Android NDK 27.1）于 `--release` 模式实际量测之压力基准与三端构建产物体积。

---

## 一、 v0.8.0 综合压力基准（Release）

测试程序：[bench_v08_stress.rs](../crates/ogre-render/examples/bench_v08_stress.rs)（`cargo run --release -p ogre-render --example bench_v08_stress`）

| 压力项目 | 测试规模与条件 | 实测耗时 | 关键吞吐 / 状态 |
| :--- | :--- | ---: | :--- |
| **DOD 场景图 + 3 阶距离 LOD + 批量化** | 50,000 动态旋转节点、8 材质 x 3 LOD 层级 | **1.357 ms / 帧** | 转换 0.500 ms + 裁剪/LOD/批量 0.856 ms；可见 10,069、裁剪 39,931、仅 **24** Draw Calls |
| **多骨架独立骨骼动画求值** | 16 角色 x 16 关节（共 256 根骨骼，200 帧平均） | **0.010 ms / 帧** | 单帧仅 10 微秒，可支撑大规模群体角色蒙皮 |
| **DOD 粒子仿真与实例矩阵打包** | 10,000 颗活跃粒子（100 帧平均，共 100 万样本） | **0.061 ms / 帧** | 物理积分 0.030 ms + `Mat4` 打包 0.030 ms，单一 Instanced Draw Call 绘制 |
| **3D 射线拾取查找** | 1,000 个场景实体 AABB Slab 相交（500 次查找） | **16.31 us / 次** | 命中率 486 / 500，单次点击拾取低于 0.02 ms |
| **Metal 真机离屏全管线渲染** | `640 x 360`，3-CSM + 4 独立骨架 + Clearcoat + Double-Sided + Morph + 读回 | **224.56 ms**（冷启动含设备初始化） | 平均亮度 `121.26`，验证多通道着色器与动态偏移无异常 |

### 基准对照：纯 DOD 节点缩放线性度（[bench_dod.rs](../crates/ogre-render/examples/bench_dod.rs)）

| 节点与实体总数 | 材质种类 | 世界矩阵更新（ms） | 裁剪 + 批量合并（ms） | 单帧 CPU 总耗时（ms） | 可见实体 | 裁剪实体 | 最终 Draw Calls |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 1,000 | 4 | 0.014 ms | 0.029 ms | **0.043 ms** | 388 | 612 | **4** |
| 10,000 | 4 | 0.078 ms | 0.124 ms | **0.202 ms** | 2,317 | 7,683 | **4** |
| 50,000 | 8 | 0.392 ms | 0.595 ms | **0.987 ms** | 9,963 | 40,037 | **8** |

---

## 二、 跨平台构建产物体积与真机帧率（v1.0.0）

| 平台与产物 | 未压缩大小 | gzip 压缩大小 | 真机 / 仿真器实测备注 |
| :--- | ---: | ---: | :--- |
| Web 主包（`wasm-webgpu/ogre_wasm_bg.wasm`） | 619.2 KB | **252.0 KB** | 纯 WebGPU 薄层，远低于 400 KB 预算门槛；Playwright WebGPU **60 FPS** |
| Web 降级包（`wasm-webgl/ogre_wasm_bg.wasm`） | 2,049.7 KB | 791.7 KB | 含 `wgpu-core` + `naga`，按需加载；Playwright WebGL 2 **60 FPS** |
| Web Playground 应用 JS（`index.js`） | 24.8 KB | 8.1 KB | Vite 6.4.6 生产构建（189 ms），含即时 Inspector 与 OGRE 脚本编辑器 |
| iOS 原生包（`OgreMobile.xcframework`） | 双架构静态库 | N/A | `aarch64-apple-ios` + `aarch64-apple-ios-sim`，iOS 仿真器 Metal 即时渲染通过 |
| Android 多 ABI 库（`ogre-sdk-release.aar`） | 4.1 MB | N/A | 含 `arm64-v8a`（16 KB 分页对齐）+ `armeabi-v7a`，Android Emulator Vulkan 即时渲染通过 |

---

## 三、 与既有方案之架构特性对照

（注：下表为架构层级实证对照，未运行未安装之第三方引擎同场跑分。）

| 比较项目 | OgreWM（Rust `wgpu` + TS / Swift / Kotlin） | Classic OGRE 14（C++ Emscripten） | 原生 JS 引擎（Three.js / Babylon.js） |
| :--- | :--- | :--- | :--- |
| 跨平台内核统一性 | 单一 Rust 内核涵盖 WebGPU / WebGL 2 / Metal / Vulkan | 单一 C++ 内核，Web 限 WebGL 1 / 2 | 仅限 Web 运行环境 |
| 场景图与内存模型 | 外部 OGRE OOP API，内部 SoA DOD 批量化 | 传统 OOD 堆积对象 | JS 对象树，受 GC 停顿影响 |
| 着色器维护成本 | 单一 WGSL 来源经 Naga 自动转译 | GLSL / HLSL / Metal 多套维护 | GLSL / WGSL 双轨维护 |
| 移动端原生支持 | 原生 Metal（iOS SPM）与 Vulkan（Android `.aar`） | iOS GLES / Metal、Android GLES | 需通过 WebView 或独立原生转译层 |
