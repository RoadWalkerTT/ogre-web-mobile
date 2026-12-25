# Contributing to OgreWM

**English** · [繁體中文](CONTRIBUTING.md) · [简体中文](CONTRIBUTING.zh-Hans.md)　|　[Documentation](docs/README.en.md)

## Development principles

1. **Keep engine logic in Rust.** Implement scene updates, culling, asset parsing and render sorting in `crates/`. TypeScript and mobile wrappers handle the platform lifecycle, input and developer APIs.
2. **Document `unsafe` blocks.** Explain the invariants of each FFI or native window pointer operation in `ogre-mobile` with a `// SAFETY:` comment on the `unsafe` block.
3. **Describe platform support.** Document how new rendering features work on WebGPU, WebGL 2, Metal and Vulkan, including fallback behavior.
4. **Record architectural decisions.** Add an ADR to `docs/adr/` for changes to data layout, cross-language protocols or breaking public API changes.

---

## Pull requests

1. Create a branch from `main` named `feat/<topic>`, `fix/<topic>` or `docs/<topic>`.
2. Run the checks for both toolchains.
   * Rust · `cargo fmt --check`, `cargo clippy --workspace --all-targets` and `cargo test --workspace`
   * TypeScript · `npm run typecheck` and `npm run test:ts`
3. Open a pull request explaining the motivation, how you tested the change and which platforms it affects.

## Translating documentation

Keep each translation beside its source. The unsuffixed page keeps its original language. The SDK guide and security policy start in English. Other pages start in Traditional Chinese. Use `.en.md`, `.zh-Hant.md` or `.zh-Hans.md` for the other editions. Link to the same topic in the language bar and to the matching edition of the documentation index. When editing examples, keep commands, API names, numeric limits and release versions consistent across all three editions.
