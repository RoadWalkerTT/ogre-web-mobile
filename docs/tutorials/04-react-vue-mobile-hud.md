# 教學 04：React / Vue 整合與行動端互動 HUD（v0.3.0）

[English](04-react-vue-mobile-hud.en.md) · **繁體中文** · [简体中文](04-react-vue-mobile-hud.zh-Hans.md)　|　[文件目錄](../README.md)

## 一、 React 18 / 19 整合

`@ogre-wm/sdk/adapters/react` 提供 StrictMode 安全的生命週期掛載器，自動處理 `ResizeObserver`、DPR 限幅、軌道相機與點擊射線拾取：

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

> 若 WebGPU 於後期降級為 WebGL 2 並替換新畫布，轉接器會自動將軌道相機、射線拾取、`ResizeObserver` 與清除程序全數改綁至 `session.canvas`；預設 DOM 替換具交易性，當雙重後端皆失敗、`onReady` / `onCanvasReplaced` 拋錯或執行 `dispose()` 時皆會還原原畫布並透過 `onCanvasReplaced` 通知 ref 同步，避免孤兒節點或框架卸載衝突。若傳入自訂 `createFallbackCanvas`，其 DOM 生命週期與還原由框架端負責。

## 二、 Vue 3 整合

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

## 三、 Android Multi-ABI `.aar` 打包

執行以下指令即可產出內含 `arm64-v8a`（16 KB 分頁對齊）與 `armeabi-v7a` 的可發佈 Android Library（`apps/mobile-shell/android/ogre-sdk/build/outputs/aar/ogre-sdk-release.aar`）：

```bash
./scripts/build-android.sh
(cd apps/mobile-shell/android && ./gradlew :ogre-sdk:assembleRelease --no-daemon)
```

---

[← 教學 03](03-migrating-ogre-assets.md)
