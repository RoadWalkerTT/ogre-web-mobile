# OgreWM React 19 Starter

Minimal React 19 + Vite template using `@ogre-wm/sdk` v1.3.0 (`mountOgreForReact`) with WebGPU / WebGL 2 dual-bundle auto-fallback, HDRI Skybox, Multi-Stage Kawase Bloom, MSAA 4x, and GPU `TIMESTAMP_QUERY` pass profiling.

## Quick Start

First [build and verify the local SDK](../../README.en.md#1-web-ogre-wmsdk) from a fresh `main` checkout. In this starter directory, replace `FILE.tgz` with the filename printed by `npm run pack:web`. The local archive supplies `@ogre-wm/sdk` while releases are paused.

```bash
npm install --no-save ../../target/web-sdk/FILE.tgz
npm run dev
```

See [src/App.tsx](src/App.tsx) for the complete canvas lifecycle, fallback canvas rebinding (`onCanvasReplaced`), and HUD integration.
