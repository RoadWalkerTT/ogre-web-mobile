# English documentation

[繁體中文](../README.md) · **English** · [Project home](../../README.en.md)

| Topic | English | 繁體中文 |
| --- | --- | --- |
| Architecture | [Architecture](ARCHITECTURE.md) | [系統架構](../ARCHITECTURE.md) |
| API | [API reference](API.md) | [API 參考手冊](../API.md) |
| Benchmarks | [Benchmarks](BENCHMARKS.md) | [效能基準](../BENCHMARKS.md) |
| Migration | [Migration from OGRE](MIGRATION_FROM_OGRE.md) | [遷移指南](../MIGRATION_FROM_OGRE.md) |
| Roadmap | [Milestones](ROADMAP.md) | [里程碑](../ROADMAP.md) |
| Tutorial 01 | [Hello cube](tutorials/01-hello-cube.md) | [Hello Cube](../tutorials/01-hello-cube.md) |
| Tutorial 02 | [glTF textures](tutorials/02-gltf-pbr-textures.md) | [glTF 貼圖](../tutorials/02-gltf-pbr-textures.md) |
| Tutorial 03 | [OGRE assets](tutorials/03-migrating-ogre-assets.md) | [OGRE 資產](../tutorials/03-migrating-ogre-assets.md) |
| Tutorial 04 | [React/Vue and mobile HUD](tutorials/04-react-vue-mobile-hud.md) | [React/Vue 與行動端 HUD](../tutorials/04-react-vue-mobile-hud.md) |
| ADR-0001 | [Rust and wgpu](adr/0001-rust-wgpu-core.md) | [Rust 與 wgpu](../adr/0001-rust-wgpu-core.md) |
| ADR-0002 | [Hybrid API](adr/0002-hybrid-ogre-api.md) | [混合 API](../adr/0002-hybrid-ogre-api.md) |
| Contributing | [Contributor guide](../../CONTRIBUTING.en.md) | [貢獻指南](../../CONTRIBUTING.md) |
| Release privacy | [Release verification](RELEASE_PRIVACY.md) | [發佈驗證指南](../RELEASE_PRIVACY.md) |
| Security | [Security policy](../../SECURITY.md) | [安全政策](../../SECURITY.zh-TW.md) |
| SDK | [SDK README](../../packages/sdk/README.md) | [SDK 說明](../../packages/sdk/README.zh-TW.md) |
| Mobile | [Native shell](../../apps/mobile-shell/README.en.md) | [原生掛載](../../apps/mobile-shell/README.md) |
| Release history | [English release history](../../CHANGELOG.en.md) | [完整變更紀錄](../../CHANGELOG.md) |

## Translation maintenance

- The existing Traditional Chinese root README and technical documents keep their original paths. English equivalents use `README.en.md` or `docs/en/`. Canonical English security and SDK files keep their original paths with a `.zh-TW.md` counterpart. Both use explicit language switches and relative repository links.
- Change both locales in the same pull request when changing public APIs, limits, examples, supported versions, or release behavior. Preserve code identifiers and keep examples runnable. The full changelog is recorded in Traditional Chinese; the English release history summarizes each version and links to the original details.
- Use repository-relative source links, never absolute local paths or identifying credentials in documentation, examples, or release artifacts. Keep example versions synchronized with the released tag.
- Verify relative links and paired files before review. A reviewer should check both language versions for technical parity and be explicit about platform-specific limitations.
