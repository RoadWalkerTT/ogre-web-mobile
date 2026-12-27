#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
source "${ROOT_DIR}/scripts/privacy-rustflags.sh"
OUT_DIR="${ROOT_DIR}/apps/mobile-shell/android/jniLibs"

rustup target add aarch64-linux-android armv7-linux-androideabi

# Opt-in path overrides are private to these Android builds. Keep ordinary
# cargo builds and the shared registry untouched.
build_flags=(--locked)
if [[ "${OGRE_ANDROID_VULKAN_QUEUE:-0}" =~ ^(1|overlap|adaptive)$ ]]; then
  mkdir -p "${ROOT_DIR}/target"
  queue_work="$(mktemp -d "${ROOT_DIR}/target/vulkan.XXXXXXXX")"
  trap 'python3 -c "import shutil,sys; shutil.rmtree(sys.argv[1])" "$queue_work"' EXIT
  python3 "${ROOT_DIR}/scripts/android-vulkan/stage.py" "${queue_work}/deps" "${ROOT_DIR}/Cargo.lock"
  build_flags+=(--config "${queue_work}/deps/cargo.toml")
fi

if command -v cargo-ndk >/dev/null 2>&1; then
  (ogre_privacy_rustflags aarch64-linux-android -C link-arg=-Wl,-z,max-page-size=16384; cargo ndk -t arm64-v8a -o "${OUT_DIR}" build "${build_flags[@]}" --manifest-path "${ROOT_DIR}/Cargo.toml" -p ogre-mobile --release)
  (ogre_privacy_rustflags armv7-linux-androideabi; cargo ndk -t armeabi-v7a -o "${OUT_DIR}" build "${build_flags[@]}" --manifest-path "${ROOT_DIR}/Cargo.toml" -p ogre-mobile --release)
  exit 0
fi

# Direct NDK toolchain fallback when cargo-ndk is not installed.
NDK_DIR="${ANDROID_NDK_HOME:-}"
if [ -z "${NDK_DIR}" ] && [ -d "${HOME}/Library/Android/sdk/ndk" ]; then
  NDK_DIR="$(ls -d "${HOME}/Library/Android/sdk/ndk"/* | sort -V | tail -n 1)"
fi
if [ -z "${NDK_DIR}" ] && [ -d "${ANDROID_HOME:-}/ndk" ]; then
  NDK_DIR="$(ls -d "${ANDROID_HOME}/ndk"/* | sort -V | tail -n 1)"
fi

if [ -z "${NDK_DIR}" ] || [ ! -d "${NDK_DIR}" ]; then
  echo "Error: Android NDK not found. Set ANDROID_NDK_HOME or install cargo-ndk." >&2
  exit 1
fi

HOST_TAG="darwin-x86_64"
if [ "$(uname -s)" = "Linux" ]; then
  HOST_TAG="linux-x86_64"
fi

TOOLCHAIN_BIN="${NDK_DIR}/toolchains/llvm/prebuilt/${HOST_TAG}/bin"
LINKER_ARM64="${TOOLCHAIN_BIN}/aarch64-linux-android28-clang"
LINKER_ARMV7="${TOOLCHAIN_BIN}/armv7a-linux-androideabi28-clang"
AR_BIN="${TOOLCHAIN_BIN}/llvm-ar"

if [ ! -x "${LINKER_ARM64}" ] || [ ! -x "${LINKER_ARMV7}" ]; then
  echo "Error: Expected NDK clang linkers not found" >&2
  exit 1
fi

echo "==> Building 16KB-aligned arm64-v8a libogre_mobile.so..."
(
ogre_privacy_rustflags aarch64-linux-android -C link-arg=-Wl,-z,max-page-size=16384
CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER="${LINKER_ARM64}" \
CARGO_TARGET_AARCH64_LINUX_ANDROID_AR="${AR_BIN}" \
cargo build \
  "${build_flags[@]}" \
  --manifest-path "${ROOT_DIR}/Cargo.toml" \
  -p ogre-mobile \
  --release \
  --target aarch64-linux-android
)

mkdir -p "${OUT_DIR}/arm64-v8a"
cp "${ROOT_DIR}/target/aarch64-linux-android/release/libogre_mobile.so" "${OUT_DIR}/arm64-v8a/libogre_mobile.so"

echo "==> Building armeabi-v7a libogre_mobile.so..."
(
ogre_privacy_rustflags armv7-linux-androideabi
CARGO_TARGET_ARMV7_LINUX_ANDROIDEABI_LINKER="${LINKER_ARMV7}" \
CARGO_TARGET_ARMV7_LINUX_ANDROIDEABI_AR="${AR_BIN}" \
cargo build \
  "${build_flags[@]}" \
  --manifest-path "${ROOT_DIR}/Cargo.toml" \
  -p ogre-mobile \
  --release \
  --target armv7-linux-androideabi
)

mkdir -p "${OUT_DIR}/armeabi-v7a"
cp "${ROOT_DIR}/target/armv7-linux-androideabi/release/libogre_mobile.so" "${OUT_DIR}/armeabi-v7a/libogre_mobile.so"

ls -lh "${OUT_DIR}/arm64-v8a/libogre_mobile.so" "${OUT_DIR}/armeabi-v7a/libogre_mobile.so"
