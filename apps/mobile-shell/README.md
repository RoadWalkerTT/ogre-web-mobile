# Mobile Native Shell 掛載範本

**繁體中文** · [English](README.en.md)

本目錄提供 iOS（Metal）與 Android（Vulkan / GLES）掛載 `crates/ogre-mobile` 靜態 / 動態函式庫的最小橋接範例。

## 1. iOS（Metal）
1. 執行根目錄腳本 `./scripts/build-ios.sh` 產出 `OgreMobile.xcframework`。
2. 於 Xcode 專案中引入 `OgreMobile.xcframework` 與 `ios/OgreMobile.h`（Bridging Header）。
3. 使用 `ios/OgreMetalView.swift` 將 `CAMetalLayer` 指標傳遞給 `ogre_mobile_attach_surface`。

## 2. Android（Vulkan / OpenGL ES 3.0）
1. 執行根目錄腳本 `./scripts/build-android.sh` 產出各 ABI 之 `libogre_mobile.so`。
2. 若直接整合原生函式庫，將 `.so` 置於應用程式的 `app/src/main/jniLibs/<abi>/`，或使用多 ABI SDK AAR。
3. 透過 `OgreSurfaceView.kt` 搭配 JNI 層將 `ANativeWindow*` 傳遞給 `ogre_mobile_attach_surface`。

請參閱[原生 API 參考](../../docs/API.md) 的生命週期與資產匯入契約。本機開發建置不是正式發行資產；正式發佈須通過 Release 工作流驗證。
