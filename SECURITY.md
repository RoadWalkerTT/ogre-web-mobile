# Security Policy

**English** · [繁體中文](SECURITY.zh-Hant.md) · [简体中文](SECURITY.zh-Hans.md)　|　[Documentation](docs/README.en.md)

## Supported Versions

| Version | Supported |
| :--- | :--- |
| 1.0.x | Yes |
| < 1.0.0 | No |

## Reporting a Vulnerability

If you discover a security issue in OgreWM (including Rust unsafe FFI boundaries in `crates/ogre-mobile`, WGSL shader validation bypasses, or binary asset parsers in `crates/ogre-assets`), please report it privately via GitHub Security Advisories on this repository rather than opening a public issue.

Include:
1. Affected version, platform, and graphics backend (WebGPU / WebGL 2 / Metal / Vulkan).
2. Minimal reproduction steps or malformed input fixture.
3. Expected versus observed behavior.
