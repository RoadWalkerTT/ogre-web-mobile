#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
OUT_DIR="${ROOT_DIR}/apps/mobile-shell/android/jniLibs"

rustup target add aarch64-linux-android

if command -v cargo-ndk >/dev/null 2>&1; then
  rustup target add armv7-linux-androideabi x86_64-linux-android
  cargo ndk \
    -t arm64-v8a \
    -t armeabi-v7a \
    -t x86_64 \
    -o "${OUT_DIR}" \
    build --manifest-path "${ROOT_DIR}/Cargo.toml" -p ogre-mobile --release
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
LINKER="${TOOLCHAIN_BIN}/aarch64-linux-android28-clang"
AR_BIN="${TOOLCHAIN_BIN}/llvm-ar"

if [ ! -x "${LINKER}" ]; then
  echo "Error: Expected NDK clang linker at ${LINKER}" >&2
  exit 1
fi

echo "==> Building 16KB-aligned arm64-v8a libogre_mobile.so using NDK at ${NDK_DIR}..."
CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER="${LINKER}" \
CARGO_TARGET_AARCH64_LINUX_ANDROID_AR="${AR_BIN}" \
CARGO_TARGET_AARCH64_LINUX_ANDROID_RUSTFLAGS="-C link-arg=-Wl,-z,max-page-size=16384" \
cargo build \
  --manifest-path "${ROOT_DIR}/Cargo.toml" \
  -p ogre-mobile \
  --release \
  --target aarch64-linux-android

mkdir -p "${OUT_DIR}/arm64-v8a"
cp "${ROOT_DIR}/target/aarch64-linux-android/release/libogre_mobile.so" "${OUT_DIR}/arm64-v8a/libogre_mobile.so"
ls -lh "${OUT_DIR}/arm64-v8a/libogre_mobile.so"
