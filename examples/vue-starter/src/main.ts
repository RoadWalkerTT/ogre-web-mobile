import { createApp, h, ref, withDirectives } from "vue";
import { vOgreViewport } from "./OgreViewport";

createApp({
  setup() {
    const status = ref("Initializing WebGPU / WebGL 2...");
    const report = (message: string) => { status.value = message; };
    return () => h("main", [
      withDirectives(h("canvas", { "aria-label": "Rotating 3D cube" }), [[vOgreViewport, report]]),
      h("aside", {
        style: "position:fixed;top:12px;left:12px;padding:8px 12px;background:#0f172acc;color:#e2e8f0;border-radius:8px;font:12px monospace",
      }, status.value),
    ]);
  },
}).mount("#app");
