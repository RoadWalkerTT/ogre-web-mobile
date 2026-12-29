import { defineConfig } from "vite";

export default defineConfig({
  // Keep each WASM loader beside its own ogre_wasm_bg.wasm in development.
  optimizeDeps: { exclude: ["@ogre-wm/sdk/wasm-webgpu", "@ogre-wm/sdk/wasm-webgl"] },
});
