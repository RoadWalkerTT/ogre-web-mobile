# Contributing guide

[繁體中文](CONTRIBUTING.md) · **English**

## Development principles

1. **Keep the core in Rust.** Scene updates, frustum culling, asset parsing and rendering order belong in `crates/`; TypeScript and native wrappers handle platform lifecycle, input and the developer API.
2. **Document every unsafe block.** FFI or native-window pointers in `ogre-mobile` require an explicit `// SAFETY:` statement of the invariant.
3. **Keep cross-platform behavior consistent.** New rendering features must document support and fallback for WebGPU, WebGL 2, Metal and Vulkan.
4. **Record architecture changes in ADRs.** For changes involving storage layout, cross-language protocols or breaking public APIs, add a decision record in [the ADR directory](docs/adr/).

## Contribution process

1. Branch from `main` using `feat/<topic>`, `fix/<topic>` or `docs/<topic>`.
2. Run the relevant checks:
   * Rust: `cargo fmt --check`, `cargo clippy --workspace --all-targets`, `cargo test --workspace`.
   * TypeScript: `npm run typecheck`, `npm run test:ts`.
3. Open a pull request with the motivation, test procedure and affected platforms.
4. Keep Traditional Chinese and English documentation in sync. For translation layout and checks, see [documentation maintenance](docs/en/README.md).
5. Before committing or packaging, ensure author/committer identities and files do not expose private addresses, account paths, tokens, or other sensitive information. Use an appropriate public commit identity and repository-relative paths.
