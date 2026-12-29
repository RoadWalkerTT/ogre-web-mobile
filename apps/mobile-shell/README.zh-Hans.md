# Mobile Native Shell 挂载示例

[English](README.en.md) · [繁體中文](README.md) · **简体中文**　|　[文档目录](../../docs/README.zh-Hans.md)

本目录提供 iOS（Metal）与 Android（Vulkan / GLES）挂载 `crates/ogre-mobile` 静态 / 动态库的最小桥接示例。

预构建的软件包暂缓发布。请参阅[系统需求](../../README.zh-Hans.md#系统需求)，在新克隆的 `main` 仓库根目录运行命令。

## 1. iOS（Metal）

```bash
./scripts/build-ios.sh
```

1. 在 Xcode 中将 `apps/mobile-shell/ios/build/OgreMobile.xcframework` 链接到应用目标，选择 **Do Not Embed**。根目录的 SwiftPM 清单仍指向尚未发布的远程 ZIP。
2. 将 [OgreMetalView.swift](ios/OgreMetalView.swift) 添加到目标。将 **Objective-C Bridging Header** 设为 [OgreMobile.h](ios/OgreMobile.h)，或在已有的桥接头文件中引入它。
3. 请参阅示例的 [project.yml](ios/OgreDemoApp/project.yml)，了解框架和头文件路径的设置。

## 2. Android（Vulkan 或 OpenGL ES 3.0）

```bash
./scripts/build-android.sh
(cd apps/mobile-shell/android && ./gradlew :ogre-sdk:assembleRelease)
```

脚本会将 `libogre_mobile.so` 写入 `apps/mobile-shell/android/jniLibs/<abi>/`。Gradle 将两种 ABI 打包至 `apps/mobile-shell/android/ogre-sdk/build/outputs/aar/ogre-sdk-release.aar`。示例使用 `project(":ogre-sdk")`。要在其他应用中集成，请参阅[本地 AAR 安装指南](../../README.zh-Hans.md#4-androidvulkan-和-gles)。

[OgreSurfaceView.kt](android/ogre-sdk/src/main/java/org/ogrewm/mobile/OgreSurfaceView.kt) 通过 JNI 将 `ANativeWindow*` 传递给 `ogre_mobile_attach_surface`。
