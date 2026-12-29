#!/usr/bin/env bash
# Full regression run, including real WASM, headless wgpu and packaged Chromium.
set -euo pipefail
cd "$(dirname "$0")/.."

export PROPTEST_RNG_SEED="${PROPTEST_RNG_SEED:-20261228}"
export FC_SEED="${FC_SEED:-1330074181}"
export OGRE_REQUIRE_GPU_TESTS=1
printf 'Rust seed %s, JavaScript seed %s\n' "$PROPTEST_RNG_SEED" "$FC_SEED"
cargo test --locked --workspace --all-features --lib properties:: -- --test-threads=1
cargo check --locked --tests --target wasm32-unknown-unknown -p ogre-wasm

./scripts/build-wasm.sh
for pkg in packages/sdk/wasm-{webgpu,webgl}; do
  test -s "$pkg/ogre_wasm_bg.wasm"
  test -s "$pkg/ogre_wasm.js"
done
npm run build:sdk
node --test --test-name-pattern='^property:' packages/sdk/dist/*.properties.test.js \
  packages/sdk/dist/procedural/*.properties.test.js packages/sdk/dist/procedural/renderer.test.js
python3 -B -m unittest discover -s scripts -p 'test_privacy*.py'

# Isolate the candidate from old tarballs without touching any previous build.
out="$(mktemp -d)"
trap 'rm -rf "$out"' EXIT
python3 -B scripts/package-web-sdk.py --output "$out"
python3 -B scripts/test_web_sdk_archive.py "$out"/*.tgz
node scripts/verify-packed-web.mjs --properties "$out"/*.tgz
