# 教程 04：React / Vue 集成与移动端交互 HUD（v0.3.0）

[English](04-react-vue-mobile-hud.en.md) · [繁體中文](04-react-vue-mobile-hud.md) · **简体中文**　|　[文档目录](../README.zh-Hans.md)

## 一、 React 18 / 19 集成

`@ogre-wm/sdk/adapters/react` 提供 StrictMode 安全的生命周期挂载器，自动处理 `ResizeObserver`、DPR 限幅、轨道相机与点击射线拾取：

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

> 若 WebGPU 于后期降级为 WebGL 2 并替换新画布，适配器会自动将轨道相机、射线拾取、`ResizeObserver` 与清除进程全数改绑至 `session.canvas`；默认 DOM 替换具交易性，当双重后端皆失败、`onReady` / `onCanvasReplaced` 抛错或运行 `dispose()` 时皆会还原原画布并通过 `onCanvasReplaced` 通知 ref 同步，避免孤儿节点或框架卸载冲突。若传入自定义 `createFallbackCanvas`，其 DOM 生命周期与还原由框架端负责。

## 二、 Vue 3 集成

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

运行以下指令即可产出内含 `arm64-v8a`（16 KB 分页对齐）与 `armeabi-v7a` 的可发布 Android Library（`apps/mobile-shell/android/ogre-sdk/build/outputs/aar/ogre-sdk-release.aar`）：

```bash
./scripts/build-android.sh
(cd apps/mobile-shell/android && ./gradlew :ogre-sdk:assembleRelease --no-daemon)
```

---

[← 教程 03](03-migrating-ogre-assets.zh-Hans.md)
