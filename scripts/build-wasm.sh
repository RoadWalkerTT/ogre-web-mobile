#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
source "${ROOT_DIR}/scripts/privacy-rustflags.sh"
ogre_privacy_rustflags wasm32-unknown-unknown

if ! command -v wasm-pack >/dev/null 2>&1; then
  echo "Error: wasm-pack is required. Install via: brew install wasm-pack or cargo install wasm-pack" >&2
  exit 1
fi

echo "==> Building slim WebGPU-only WASM package (packages/sdk/wasm-webgpu)..."
wasm-pack build "${ROOT_DIR}/crates/ogre-wasm" \
  --target web \
  --release \
  --out-dir "${ROOT_DIR}/packages/sdk/wasm-webgpu" \
  -- --locked --no-default-features

echo "==> Building WebGL 2 fallback WASM package (packages/sdk/wasm-webgl)..."
wasm-pack build "${ROOT_DIR}/crates/ogre-wasm" \
  --target web \
  --release \
  --out-dir "${ROOT_DIR}/packages/sdk/wasm-webgl" \
  -- --locked --features webgl

# Remove wasm-pack generated .gitignore so `npm pack` includes compiled WASM bundles.
rm -f "${ROOT_DIR}/packages/sdk/wasm-webgpu/.gitignore" "${ROOT_DIR}/packages/sdk/wasm-webgl/.gitignore"

echo "==> WASM Bundle Sizes:"
for pkg in wasm-webgpu wasm-webgl; do
  WASM_FILE="${ROOT_DIR}/packages/sdk/${pkg}/ogre_wasm_bg.wasm"
  RAW_BYTES=$(wc -c < "${WASM_FILE}" | tr -d ' ')
  GZIP_BYTES=$(gzip -c "${WASM_FILE}" | wc -c | tr -d ' ')
  RAW_KB=$(awk -v b="${RAW_BYTES}" 'BEGIN { printf "%.1f", b/1024 }')
  GZIP_KB=$(awk -v b="${GZIP_BYTES}" 'BEGIN { printf "%.1f", b/1024 }')
  echo "  ${pkg}: raw=${RAW_BYTES} B (${RAW_KB} KB) | gzip=${GZIP_BYTES} B (${GZIP_KB} KB)"
done
