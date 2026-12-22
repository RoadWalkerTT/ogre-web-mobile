import type {
  CompositorOptions,
  WasmEngineBridge,
  WasmModuleExports,
} from "../types.js";
import type {
  OgreWorkerInboundMessage,
  OgreWorkerOutboundMessage,
} from "./ogre-worker.js";

export interface WorkerScopeLike {
  postMessage: (msg: OgreWorkerOutboundMessage) => void;
  addEventListener: (
    type: "message",
    listener: (ev: { data: OgreWorkerInboundMessage }) => void
  ) => void;
  requestAnimationFrame?: (cb: (time: number) => void) => number;
  cancelAnimationFrame?: (id: number) => void;
}

export interface OgreWorkerHostOptions {
  loadWebGpuWasm: () => Promise<WasmModuleExports>;
  loadWebGlWasm?: () => Promise<WasmModuleExports>;
  sceneName?: string;
}

/**
 * Attaches an OgreWM rendering engine inside a dedicated Web Worker, driving an `OffscreenCanvas`
 * via `WasmOgreEngine.create_with_offscreen_canvas` without blocking the main UI thread.
 */
export function attachOgreWorkerHost(
  scope: WorkerScopeLike,
  options: OgreWorkerHostOptions
): void {
  let engine: WasmEngineBridge | null = null;
  let running = false;
  let rafId = 0;
  let usingRaf = false;
  let yaw = 0.55;
  let pitch = 0.42;
  let distance = 6.0;
  let lastTime = 0;
  let smoothedFps = 60;
  let frameCounter = 0;

  const updateOrbitCamera = () => {
    if (!engine) return;
    const clampedPitch = Math.max(-1.45, Math.min(1.45, pitch));
    const clampedDist = Math.max(1.2, Math.min(50.0, distance));
    const x = clampedDist * Math.cos(clampedPitch) * Math.sin(yaw);
    const y = clampedDist * Math.sin(clampedPitch);
    const z = clampedDist * Math.cos(clampedPitch) * Math.cos(yaw);
    engine.set_camera_position(x, y, z);
    engine.set_camera_target(0, 0, 0);
  };

  const applyCompositor = (c: CompositorOptions) => {
    if (!engine) return;
    const envCode = c.environment === "sunset" ? 1 : c.environment === "night" ? 2 : 0;
    engine.set_compositor_params(
      c.shadowsEnabled,
      c.toneMappingEnabled,
      c.exposure,
      c.bloomIntensity,
      c.fxaaEnabled,
      c.iblIntensity,
      envCode
    );
  };

  const scheduleNext = (cb: (t: number) => void) => {
    if (typeof scope.requestAnimationFrame === "function") {
      usingRaf = true;
      rafId = scope.requestAnimationFrame(cb);
    } else {
      usingRaf = false;
      rafId = setTimeout(() => cb(Date.now()), 16) as unknown as number;
    }
  };

  const tick = (now: number) => {
    if (!running || !engine) return;
    try {
      const dt = lastTime > 0 ? Math.min(0.05, Math.max(0.001, (now - lastTime) / 1000)) : 0.016;
      lastTime = now;
      smoothedFps = smoothedFps * 0.9 + (1 / dt) * 0.1;
      engine.step_animation(dt);
      engine.step_particles(dt);
      const drawCalls = engine.step_frame();
      frameCounter += 1;
      if (frameCounter % 15 === 0) {
        scope.postMessage({
          type: "stats",
          fps: Math.round(smoothedFps),
          drawCalls,
          instances: engine.last_instance_count(),
        });
      }
      scheduleNext(tick);
    } catch (err) {
      running = false;
      scope.postMessage({
        type: "error",
        message: err instanceof Error ? err.message : String(err),
      });
    }
  };

  scope.addEventListener("message", (ev) => {
    const msg = ev.data;
    if (msg.type === "init") {
      void (async () => {
        try {
          const pref = msg.preferredBackend ?? "auto";
          const loader =
            pref === "webgl2" && options.loadWebGlWasm
              ? options.loadWebGlWasm
              : options.loadWebGpuWasm;
          const mod = await loader();
          await mod.default();
          const factory = mod.WasmOgreEngine.create_with_offscreen_canvas;
          if (typeof factory !== "function") {
            throw new Error("Compiled WASM module does not export create_with_offscreen_canvas");
          }
          msg.canvas.width = Math.max(1, msg.width);
          msg.canvas.height = Math.max(1, msg.height);
          engine = await factory(
            msg.canvas,
            options.sceneName ?? "WorkerOffscreenScene",
            pref
          );
          updateOrbitCamera();
          running = true;
          scope.postMessage({ type: "ready", backend: engine.backend_name() });
          scheduleNext(tick);
        } catch (err) {
          scope.postMessage({
            type: "error",
            message: err instanceof Error ? err.message : String(err),
          });
        }
      })();
      return;
    }

    if (!engine) return;

    switch (msg.type) {
      case "resize":
        engine.resize(Math.max(1, msg.width), Math.max(1, msg.height));
        break;
      case "orbit":
        yaw += msg.deltaYaw;
        pitch += msg.deltaPitch;
        distance += msg.zoomDelta;
        updateOrbitCamera();
        break;
      case "compositor":
        applyCompositor(msg.options);
        break;
      case "debug":
        engine.set_debug_draw_flags(msg.wireframeAabb, msg.lightGizmos);
        break;
      case "dispose":
        running = false;
        if (rafId) {
          if (usingRaf && typeof scope.cancelAnimationFrame === "function") {
            scope.cancelAnimationFrame(rafId);
          } else if (!usingRaf) {
            clearTimeout(rafId);
          }
          rafId = 0;
        }
        engine.free?.();
        engine = null;
        break;
    }
  });
}
