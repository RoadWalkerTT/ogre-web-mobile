# Tutorial 04: React / Vue integration and mobile interactive HUD

[繁體中文](../../tutorials/04-react-vue-mobile-hud.md) · **English** · [Documentation](../README.md)

## 1. React 18/19 integration

`@ogre-wm/sdk/adapters/react` provides a lifecycle mounting helper designed for StrictMode, with `ResizeObserver`, DPR limiting, orbit camera and click ray picking:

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

> If WebGPU fails late and WebGL 2 requires a new canvas, the adapter rebinds the orbit camera, ray picking, `ResizeObserver`, and cleanup to `session.canvas`. Default DOM replacement is transactional: failure of both backends, a thrown `onReady`/`onCanvasReplaced`, or `dispose()` restores the original canvas and notifies the ref owner through `onCanvasReplaced`. A custom `createFallbackCanvas` remains responsible for its own DOM lifecycle and restoration.

## 2. Vue 3 integration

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

Run the following commands from the repository root to build the Android library containing `arm64-v8a` (16 KB page alignment) and `armeabi-v7a` (`apps/mobile-shell/android/ogre-sdk/build/outputs/aar/ogre-sdk-release.aar`):

```bash
./scripts/build-android.sh
(cd apps/mobile-shell/android && ./gradlew :ogre-sdk:assembleRelease --no-daemon)
```
