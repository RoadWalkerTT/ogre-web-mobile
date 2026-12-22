#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
BUILD_DIR="${ROOT_DIR}/apps/mobile-shell/ios/build"
XCFRAMEWORK_DIR="${BUILD_DIR}/OgreMobile.xcframework"
OUT_ZIP="${1:-${ROOT_DIR}/OgreMobile.xcframework.zip}"

if [[ ! -d "${XCFRAMEWORK_DIR}" ]]; then
  echo "Error: ${XCFRAMEWORK_DIR} not found. Run ./scripts/build-ios.sh first." >&2
  exit 1
fi

rm -f "${OUT_ZIP}" "${OUT_ZIP}.sha256"

# Package with OgreMobile.xcframework/ at the archive root (required by SwiftPM binaryTarget),
# omitting macOS resource-fork metadata (-X) and preserving symlinks (-y).
(
  cd "${BUILD_DIR}"
  zip -r -q -y -X "${OUT_ZIP}" "OgreMobile.xcframework"
)

# Verify top-level layout so nested paths (e.g. apps/mobile-shell/...) can never slip into a release.
if ! unzip -l "${OUT_ZIP}" | grep -qE '[[:space:]]OgreMobile\.xcframework/Info\.plist$'; then
  echo "Error: ${OUT_ZIP} does not contain OgreMobile.xcframework/Info.plist at archive root!" >&2
  unzip -l "${OUT_ZIP}" >&2
  exit 1
fi

if command -v swift >/dev/null 2>&1; then
  CHECKSUM="$(swift package compute-checksum "${OUT_ZIP}")"
else
  CHECKSUM="$(shasum -a 256 "${OUT_ZIP}" | awk '{print $1}')"
fi

echo "${CHECKSUM}  $(basename "${OUT_ZIP}")" > "${OUT_ZIP}.sha256"
echo "Packaged SwiftPM XCFramework: ${OUT_ZIP}"
echo "SwiftPM SHA-256 checksum:     ${CHECKSUM}"
