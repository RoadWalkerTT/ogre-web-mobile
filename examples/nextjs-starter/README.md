# OgreWM Next.js App Router Starter

Minimal Next.js 15 App Router template loading `@ogre-wm/sdk` v1.3.0 strictly on the client (`"use client"` + dynamic `import()`) so SSR never touches WebGPU, WebGL 2, or WebAssembly globals.

## Quick Start

```bash
npm install
npm run dev
```

See [components/OgreCanvas.tsx](components/OgreCanvas.tsx) and [app/page.tsx](app/page.tsx).
