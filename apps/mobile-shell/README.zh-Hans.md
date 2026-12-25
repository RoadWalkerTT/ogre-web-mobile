# Mobile Native Shell 挂载示例

[English](README.en.md) · [繁體中文](README.md) · **简体中文**　|　[文档目录](../../docs/README.zh-Hans.md)

本目录提供 iOS（Metal）与 Android（Vulkan / GLES）挂载 `crates/ogre-mobile` 静态 / 动态库的最小桥接示例。

## 1. iOS（Metal）
1. 运行根目录脚本 `./scripts/build-ios.sh` 产出 `OgreMobile.xcframework`。
2. 于 Xcode 项目中引入 `OgreMobile.xcframework` 与 `ios/OgreMobile.h`（Bridging Header）。
3. 使用 `ios/OgreMetalView.swift` 将 `CAMetalLayer` 指针传递给 `ogre_mobile_attach_surface`。

## 2. Android（Vulkan / OpenGL ES 3.0）
1. 运行根目录脚本 `./scripts/build-android.sh` 产出各 ABI 之 `libogre_mobile.so`。
2. 脚本会将 `.so` 放在 `android/jniLibs/<abi>/`，供 `:ogre-sdk` 模块读取。
3. 通过 [OgreSurfaceView.kt](android/ogre-sdk/src/main/java/org/ogrewm/mobile/OgreSurfaceView.kt) 搭配 JNI 层将 `ANativeWindow*` 传递给 `ogre_mobile_attach_surface`。
