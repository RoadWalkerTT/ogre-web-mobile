# OgreWM Vue 3 Starter

Minimal Vue 3 + Vite template registering the `vOgreViewport` directive (`createOgreVueDirective`) from `@ogre-wm/sdk` v1.3.0 with HDRI Skybox, Multi-Stage Kawase Bloom, MSAA 4x, and GPU profiling.

## Quick Start

First [build and verify the local SDK](../../README.en.md#1-web-ogre-wmsdk) from a fresh `main` checkout. In this starter directory, replace `FILE.tgz` with the filename printed by `npm run pack:web`. The local archive supplies `@ogre-wm/sdk` while releases are paused.

```bash
npm install --no-save ../../target/web-sdk/FILE.tgz
npm run dev
```

Register `vOgreViewport` from [src/OgreViewport.ts](src/OgreViewport.ts) on any `<canvas v-ogre-viewport />` element.
