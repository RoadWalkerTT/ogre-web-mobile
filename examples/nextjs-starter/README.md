# OgreWM Next.js App Router Starter

Minimal Next.js 15 App Router template loading `@ogre-wm/sdk` v1.3.0 strictly on the client (`"use client"` + dynamic `import()`) so SSR never touches WebGPU, WebGL 2, or WebAssembly globals.

## Quick Start

First [build and verify the local SDK](../../README.en.md#1-web-ogre-wmsdk) from a fresh `main` checkout. In this starter directory, replace `FILE.tgz` with the filename printed by `npm run pack:web`. The local archive supplies `@ogre-wm/sdk` while releases are paused.

```bash
npm install --no-save ../../target/web-sdk/FILE.tgz
npm run dev
```

See [components/OgreCanvas.tsx](components/OgreCanvas.tsx) and [app/page.tsx](app/page.tsx).
