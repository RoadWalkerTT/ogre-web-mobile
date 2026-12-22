## Summary
- Briefly describe the change and motivation.

## Cross-Platform Impact
- [ ] WebGPU (`wasm-webgpu` < 400 KB gzip)
- [ ] WebGL 2 (`wasm-webgl`)
- [ ] iOS Metal (`OgreMobile.xcframework`)
- [ ] Android Vulkan / GLES (`:ogre-sdk` multi-ABI `.aar`)

## Verification Checklist
- [ ] `cargo fmt --all -- --check`
- [ ] `cargo clippy --workspace --all-targets -- -D warnings`
- [ ] `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps`
- [ ] `cargo test --workspace`
- [ ] `npm run typecheck && npm run test:ts && npm run build:web`
