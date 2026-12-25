import { createOgreVueDirective } from "@ogre-wm/sdk";

/**
 * Reusable Vue 3 `v-ogre` directive mounting an OgreWM v1.3.0 WebGPU/WebGL 2 viewport
 * with HDRI Skybox, Multi-Stage Kawase Bloom, MSAA 4x, and live GPU pass profiling.
 */
export const vOgreViewport = createOgreVueDirective({
  preferredBackend: "auto",
  strictRendering: true,
  loadWebGpuWasm: () => import("@ogre-wm/sdk/wasm-webgpu"),
  loadWebGlWasm: () => import("@ogre-wm/sdk/wasm-webgl"),
  onReady: (root, orbit) => {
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
    const sm = root.getSceneManager();
    const hero = sm.getRootSceneNode().createChildSceneNode("VueHero");
    hero.attachNewEntity("VueCube", 0, 0);
    orbit.reset(0.5, 0.35, 5.2);

    let elapsed = 0;
    root.startRenderingLoop((_stats, dt) => {
      elapsed += dt;
      hero.setRotationEuler(0.1, elapsed * 0.65, 0);
    });
  },
});
