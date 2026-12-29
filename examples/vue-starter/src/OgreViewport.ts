import { createOgreVueDirective, type SceneNode } from "@ogre-wm/sdk";
import type { ObjectDirective } from "vue";

const viewport = createOgreVueDirective();

// Each mounted canvas has its own animation state. The adapter owns the loop.
export const vOgreViewport: ObjectDirective<HTMLCanvasElement, (message: string) => void> = {
  mounted(canvas, { value: report }) {
    let hero: SceneNode | undefined;
    let elapsed = 0;
    viewport.mounted(canvas, {
      value: {
        preferredBackend: "auto",
        strictRendering: true,
        orbit: { yaw: 0.5, pitch: 0.35, distance: 5.2 },
        loadWebGpuWasm: () => import("@ogre-wm/sdk/wasm-webgpu"),
        loadWebGlWasm: () => import("@ogre-wm/sdk/wasm-webgl"),
        onReady(root) {
          root.setCompositor({
            shadowsEnabled: true,
            toneMappingEnabled: true,
            exposure: 1.15,
            bloomIntensity: 0.28,
            fxaaEnabled: true,
            iblIntensity: 0.4,
            environment: "sunset",
            skyboxEnabled: true,
            skyboxRoughness: 0.2,
            msaaSamples: 4,
          });
          root.setGpuProfilingEnabled(true);
          hero = root.getSceneManager().getRootSceneNode().createChildSceneNode("VueHero");
          hero.attachNewEntity("VueCube", 0, 0);
        },
        onFrame(stats, dt) {
          if (elapsed === 0) report?.(stats.backend.toUpperCase());
          elapsed += dt;
          hero?.setRotationEuler(0.1, elapsed * 0.65, 0);
        },
        onError: () => report?.("Unable to initialize WebGPU or WebGL 2."),
      },
    });
  },
  beforeUnmount: viewport.beforeUnmount,
};
