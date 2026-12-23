#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
source "${ROOT_DIR}/scripts/privacy-rustflags.sh"
INCLUDE_DIR="${ROOT_DIR}/apps/mobile-shell/ios/include"
OUT_DIR="${ROOT_DIR}/apps/mobile-shell/ios/build"

rustup target add aarch64-apple-ios aarch64-apple-ios-sim

for target in aarch64-apple-ios aarch64-apple-ios-sim; do
  (ogre_privacy_rustflags "${target}"; cargo build --locked --manifest-path "${ROOT_DIR}/Cargo.toml" -p ogre-mobile --release --target "${target}")
done

cp "${ROOT_DIR}/apps/mobile-shell/ios/OgreMobile.h" "${INCLUDE_DIR}/OgreMobile.h"

rm -rf "${OUT_DIR}/OgreMobile.xcframework"
mkdir -p "${OUT_DIR}"

xcodebuild -create-xcframework \
  -library "${ROOT_DIR}/target/aarch64-apple-ios/release/libogre_mobile.a" \
  -headers "${INCLUDE_DIR}" \
  -library "${ROOT_DIR}/target/aarch64-apple-ios-sim/release/libogre_mobile.a" \
  -headers "${INCLUDE_DIR}" \
  -output "${OUT_DIR}/OgreMobile.xcframework"
