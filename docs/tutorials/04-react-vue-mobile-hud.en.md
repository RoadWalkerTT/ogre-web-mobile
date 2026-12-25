# Tutorial 04 · React, Vue and mobile HUDs (v0.3.0)

**English** · [繁體中文](04-react-vue-mobile-hud.md) · [简体中文](04-react-vue-mobile-hud.zh-Hans.md)　|　[Documentation](../README.en.md)

## 1. React 18 and 19

`@ogre-wm/sdk/adapters/react` handles StrictMode lifecycles, `ResizeObserver`, device pixel ratio limits, orbit controls and ray picking.

```tsx
import { useEffect, useRef } from "react";
import { mountOgreForReact } from "@ogre-wm/sdk/adapters/react";

export function OgreViewport() {
  const canvasRef = useRef<HTMLCanvasElement | null>(null);

  useEffect(() => {
    if (!canvasRef.current) return;
    const session = mountOgreForReact(canvasRef.current, {
      loadWebGpuWasm: () => import("@ogre-wm/sdk/wasm-webgpu"),
      loadWebGlWasm: () => import("@ogre-wm/sdk/wasm-webgl"),
      onCanvasReplaced: (fresh) => {
        canvasRef.current = fresh;
      },
      onPick: (hit) => console.log("Picked:", hit?.name),
    });
    return () => session.dispose();
  }, []);

  return <canvas ref={canvasRef} style={{ width: "100%", height: "100%" }} />;
}
```

> If WebGPU falls back to WebGL 2 on a fresh canvas, orbit controls, picking, `ResizeObserver` and cleanup follow `session.canvas`. The default integration restores the original canvas if both backends fail, `onReady` or `onCanvasReplaced` throws, or the app calls `dispose()`. It calls `onCanvasReplaced` to keep the framework ref in sync. When you supply `createFallbackCanvas`, your component owns DOM cleanup and restoration.

## 2. Vue 3

```ts
import { onBeforeUnmount, onMounted, ref } from "vue";
import { mountOgreForVue, type MountedOgreSession } from "@ogre-wm/sdk/adapters/vue";

const canvasEl = ref<HTMLCanvasElement | null>(null);
let session: MountedOgreSession | null = null;

onMounted(() => {
  if (canvasEl.value) {
    session = mountOgreForVue(canvasEl.value, {
      loadWebGpuWasm: () => import("@ogre-wm/sdk/wasm-webgpu"),
      loadWebGlWasm: () => import("@ogre-wm/sdk/wasm-webgl"),
      onCanvasReplaced: (fresh) => {
        canvasEl.value = fresh;
      },
    });
  }
});
onBeforeUnmount(() => session?.dispose());
```

## 3. Package a multi-ABI Android `.aar`

These commands package `arm64-v8a` (16 KB page alignment) and `armeabi-v7a` in the Android library at `apps/mobile-shell/android/ogre-sdk/build/outputs/aar/ogre-sdk-release.aar`.

```bash
./scripts/build-android.sh
(cd apps/mobile-shell/android && ./gradlew :ogre-sdk:assembleRelease --no-daemon)
```

---

[← Tutorial 03](03-migrating-ogre-assets.en.md)
