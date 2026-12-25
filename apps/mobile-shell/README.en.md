# Native mobile shell examples

**English** · [繁體中文](README.md) · [简体中文](README.zh-Hans.md)　|　[Documentation](../../docs/README.en.md)

These examples connect the static and shared libraries in `crates/ogre-mobile` to iOS (Metal) and Android (Vulkan or GLES).

## 1. iOS (Metal)
1. Run `./scripts/build-ios.sh` from the repository root to produce `OgreMobile.xcframework`.
2. Add `OgreMobile.xcframework` to your Xcode project and import `ios/OgreMobile.h` in the bridging header.
3. Use `ios/OgreMetalView.swift` to pass the `CAMetalLayer` pointer to `ogre_mobile_attach_surface`.

## 2. Android (Vulkan or OpenGL ES 3.0)
1. Run `./scripts/build-android.sh` from the repository root to build `libogre_mobile.so` for each ABI.
2. The script puts the `.so` files in `android/jniLibs/<abi>/`, which the `:ogre-sdk` module reads.
3. [OgreSurfaceView.kt](android/ogre-sdk/src/main/java/org/ogrewm/mobile/OgreSurfaceView.kt) passes `ANativeWindow*` through JNI to `ogre_mobile_attach_surface`.
