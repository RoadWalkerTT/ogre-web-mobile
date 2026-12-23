# Security Policy

[繁體中文](SECURITY.zh-TW.md) · **English**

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

If a report involves credentials, personal information or local paths, do not paste the sensitive values into public issues, pull requests or logs. Describe the scope with redacted evidence and coordinate remediation through the private channel.
