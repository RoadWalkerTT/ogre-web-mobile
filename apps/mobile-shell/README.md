# Mobile Native Shell 掛載範本

[English](README.en.md) · **繁體中文** · [简体中文](README.zh-Hans.md)　|　[文件目錄](../../docs/README.md)

本目錄提供 iOS（Metal）與 Android（Vulkan / GLES）掛載 `crates/ogre-mobile` 靜態 / 動態函式庫的最小橋接範例。

預先建置的套件暫緩發佈。請參考[系統需求](../../README.md#系統需求)，在新複製的 `main` 儲存庫根目錄執行指令。

## 1. iOS（Metal）

```bash
./scripts/build-ios.sh
```

1. 在 Xcode 將 `apps/mobile-shell/ios/build/OgreMobile.xcframework` 連結至應用程式目標，選擇 **Do Not Embed**。根目錄的 SwiftPM 清單仍指向尚未發佈的遠端 ZIP。
2. 將 [OgreMetalView.swift](ios/OgreMetalView.swift) 加入目標。將 **Objective-C Bridging Header** 設為 [OgreMobile.h](ios/OgreMobile.h)，或在已有的橋接標頭檔中引入它。
3. 請參閱範例的 [project.yml](ios/OgreDemoApp/project.yml)，了解框架和標頭檔路徑的設定。

## 2. Android（Vulkan 或 OpenGL ES 3.0）

```bash
./scripts/build-android.sh
(cd apps/mobile-shell/android && ./gradlew :ogre-sdk:assembleRelease)
```

腳本會將 `libogre_mobile.so` 寫入 `apps/mobile-shell/android/jniLibs/<abi>/`。Gradle 將兩種 ABI 封裝至 `apps/mobile-shell/android/ogre-sdk/build/outputs/aar/ogre-sdk-release.aar`。範例使用 `project(":ogre-sdk")`。若要整合至其他應用程式，請參考[本機 AAR 安裝指引](../../README.md#4-androidvulkan-與-gles)。

[OgreSurfaceView.kt](android/ogre-sdk/src/main/java/org/ogrewm/mobile/OgreSurfaceView.kt) 透過 JNI 將 `ANativeWindow*` 傳遞給 `ogre_mobile_attach_surface`。
