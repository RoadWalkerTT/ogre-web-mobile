# Mobile Native Shell 掛載範本

[English](README.en.md) · **繁體中文** · [简体中文](README.zh-Hans.md)　|　[文件目錄](../../docs/README.md)

本目錄提供 iOS（Metal）與 Android（Vulkan / GLES）掛載 `crates/ogre-mobile` 靜態 / 動態函式庫的最小橋接範例。

## 1. iOS（Metal）
1. 執行根目錄腳本 `./scripts/build-ios.sh` 產出 `OgreMobile.xcframework`。
2. 於 Xcode 專案中引入 `OgreMobile.xcframework` 與 `ios/OgreMobile.h`（Bridging Header）。
3. 使用 `ios/OgreMetalView.swift` 將 `CAMetalLayer` 指標傳遞給 `ogre_mobile_attach_surface`。

## 2. Android（Vulkan / OpenGL ES 3.0）
1. 執行根目錄腳本 `./scripts/build-android.sh` 產出各 ABI 之 `libogre_mobile.so`。
2. 腳本會將 `.so` 放在 `android/jniLibs/<abi>/`，供 `:ogre-sdk` 模組讀取。
3. 透過 [OgreSurfaceView.kt](android/ogre-sdk/src/main/java/org/ogrewm/mobile/OgreSurfaceView.kt) 搭配 JNI 層將 `ANativeWindow*` 傳遞給 `ogre_mobile_attach_surface`。
