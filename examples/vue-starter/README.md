# OgreWM Vue 3 Starter

Minimal Vue 3 + Vite template registering the `vOgreViewport` directive (`createOgreVueDirective`) from `@ogre-wm/sdk` v1.3.0 with HDRI Skybox, Multi-Stage Kawase Bloom, MSAA 4x, and GPU profiling.

## Quick Start

```bash
npm install
npm run dev
```

Register `vOgreViewport` from [src/OgreViewport.ts](src/OgreViewport.ts) on any `<canvas v-ogre-viewport />` element.
