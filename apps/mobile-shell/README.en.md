# Mobile native shell examples

[繁體中文](README.md) · **English**

This directory contains minimal native bridge examples for mounting the `crates/ogre-mobile` static/dynamic libraries on iOS (Metal) and Android (Vulkan/GLES).

## 1. iOS (Metal)

1. From the repository root, run `./scripts/build-ios.sh` to produce `OgreMobile.xcframework`.
2. Add `OgreMobile.xcframework` and `ios/OgreMobile.h` (bridging header) to the Xcode project.
3. Use `ios/OgreMetalView.swift` to pass the `CAMetalLayer` pointer to `ogre_mobile_attach_surface`.

## 2. Android (Vulkan / OpenGL ES 3.0)

1. From the repository root, run `./scripts/build-android.sh` to produce `libogre_mobile.so` for each ABI.
2. Place the `.so` under `app/src/main/jniLibs/<abi>/` in your application project if integrating the native library directly, or use the multi-ABI SDK AAR.
3. Use `OgreSurfaceView.kt` with JNI to pass the `ANativeWindow*` to `ogre_mobile_attach_surface`.

See [the native API reference](../../docs/en/API.md) for lifecycle and asset import contracts. Development builds are not release artifacts; publish only after release workflow verification.
