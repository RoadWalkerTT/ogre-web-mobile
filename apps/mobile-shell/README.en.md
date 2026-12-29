# Native mobile shell examples

**English** · [繁體中文](README.md) · [简体中文](README.zh-Hans.md)　|　[Documentation](../../docs/README.en.md)

These examples connect the static and shared libraries in `crates/ogre-mobile` to iOS (Metal) and Android (Vulkan or GLES).

See the [build requirements](../../README.en.md#requirements) and run the commands from a fresh `main` checkout at the repository root. Prebuilt releases are on hold.

## 1. iOS (Metal)

```bash
./scripts/build-ios.sh
```

1. In Xcode, link `apps/mobile-shell/ios/build/OgreMobile.xcframework` to your app target with **Do Not Embed**. The root SwiftPM manifest still expects an unpublished remote ZIP.
2. Add [OgreMetalView.swift](ios/OgreMetalView.swift) to your target. Set **Objective-C Bridging Header** to [OgreMobile.h](ios/OgreMobile.h), or import it in your existing bridging header.
3. See [project.yml](ios/OgreDemoApp/project.yml) for the sample’s framework and header paths.

## 2. Android (Vulkan or OpenGL ES 3.0)

```bash
./scripts/build-android.sh
(cd apps/mobile-shell/android && ./gradlew :ogre-sdk:assembleRelease)
```

The script writes `libogre_mobile.so` to `apps/mobile-shell/android/jniLibs/<abi>/`. Gradle bundles both ABIs in `apps/mobile-shell/android/ogre-sdk/build/outputs/aar/ogre-sdk-release.aar`. The sample app uses `project(":ogre-sdk")`. For a separate app, follow the [local AAR instructions](../../README.en.md#4-android-vulkan-and-gles).

[OgreSurfaceView.kt](android/ogre-sdk/src/main/java/org/ogrewm/mobile/OgreSurfaceView.kt) passes `ANativeWindow*` through JNI to `ogre_mobile_attach_surface`.
