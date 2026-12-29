import type {
  CompositorOptions,
  EngineOptions,
  WasmEngineBridge,
  WasmModuleExports,
} from "../types.js";
import {
  probeBrowserWebGpuAdapter,
  resolveWebBackendPlan,
} from "../wasm-bridge.js";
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

export interface OgreWorkerHostOptions extends Pick<EngineOptions, "wasmBytes"> {
  loadWebGpuWasm?: () => Promise<WasmModuleExports>;
  loadWebGlWasm?: () => Promise<WasmModuleExports>;
  /** Optional adapter probe override for deterministic tests; defaults to `probeBrowserWebGpuAdapter`. */
  probeWebGpuAdapter?: () => Promise<boolean>;
  sceneName?: string;
}

type WorkerHostState = "idle" | "initializing" | "ready" | "disposed";

/**
 * Attaches an OgreWM rendering engine inside a dedicated Web Worker, driving an `OffscreenCanvas`
 * via `WasmOgreEngine.create_with_offscreen_canvas` without blocking the main UI thread.
 *
 * Lifecycle guarantees:
 * - Explicit `idle -> initializing -> ready -> disposed` state machine; duplicate `init` is rejected.
 * - `dispose` wins every race: if received mid-initialization, any late-created WASM engine is
 *   immediately freed and neither `"ready"` nor the frame loop will start.
 * - Pre-ready `resize`, `orbit`, `compositor`, and `debug` messages are buffered and flushed on ready.
 * - Shares `resolveWebBackendPlan` with `OgreRoot.create` so `auto` selects `loadWebGlWasm` cleanly
 *   when WebGPU is absent or fails initialization.
 */
export function attachOgreWorkerHost(
  scope: WorkerScopeLike,
  options: OgreWorkerHostOptions
): void {
  let state: WorkerHostState = "idle";
  let initGeneration = 0;
  let engine: WasmEngineBridge | null = null;
  let running = false;
  let rafId: number | null = null;
  let usingRaf = false;
  const initialOrbit = { yaw: 0.55, pitch: 0.42, distance: 6.0 };
  let { yaw, pitch, distance } = initialOrbit;
  let lastTime = 0;
  let smoothedFps = 60;
  let frameCounter = 0;

  let pendingResize: { width: number; height: number } | null = null;
  let pendingCompositor: CompositorOptions | null = null;
  let pendingDebug: { wireframeAabb: boolean; lightGizmos: boolean } | null = null;

  const cancelLoop = () => {
    running = false;
    if (rafId !== null) {
      if (usingRaf && typeof scope.cancelAnimationFrame === "function") {
        scope.cancelAnimationFrame(rafId);
      } else if (!usingRaf) {
        clearTimeout(rafId);
      }
      rafId = null;
    }
  };

  const updateOrbitCameraOn = (target: WasmEngineBridge) => {
    const clampedPitch = Math.max(-1.45, Math.min(1.45, pitch));
    const clampedDist = Math.max(1.2, Math.min(50.0, distance));
    const x = clampedDist * Math.cos(clampedPitch) * Math.sin(yaw);
    const y = clampedDist * Math.sin(clampedPitch);
    const z = clampedDist * Math.cos(clampedPitch) * Math.cos(yaw);
    target.set_camera_position(x, y, z);
    target.set_camera_target(0, 0, 0);
  };

  const applyCompositorOn = (target: WasmEngineBridge, c: CompositorOptions) => {
    const envCode = c.environment === "sunset" ? 1 : c.environment === "night" ? 2 : 0;
    target.set_compositor_params(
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
    if (state !== "ready" || !running || !engine) return;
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
      if (state === "ready" && running) {
        scheduleNext(tick);
      }
    } catch (err) {
      cancelLoop();
      scope.postMessage({
        type: "error",
        message: err instanceof Error ? err.message : String(err),
      });
    }
  };

  scope.addEventListener("message", (ev) => {
    const msg = ev.data;

    if (msg.type === "dispose") {
      initGeneration += 1;
      state = "disposed";
      pendingResize = null;
      pendingCompositor = null;
      pendingDebug = null;
      cancelLoop();
      if (engine) {
        engine.free?.();
        engine = null;
      }
      return;
    }

    if (msg.type === "init") {
      if (state !== "idle") {
        scope.postMessage({
          type: "error",
          message: `Worker host cannot accept init while in state '${state}'`,
        });
        return;
      }

      state = "initializing";
      const myGen = ++initGeneration;

      void (async () => {
        let candidate: WasmEngineBridge | null = null;
        try {
          const pref = msg.preferredBackend ?? "auto";
          const probe = options.probeWebGpuAdapter ?? probeBrowserWebGpuAdapter;
          const hasWebGpuAdapter = pref === "webgl2" ? false : await probe();
          if (state !== "initializing" || myGen !== initGeneration) {
            return;
          }

          const plan = resolveWebBackendPlan(pref, hasWebGpuAdapter, {
            loadWebGpuWasm: options.loadWebGpuWasm,
            loadWebGlWasm: options.loadWebGlWasm,
          });

          msg.canvas.width = Math.max(1, msg.width);
          msg.canvas.height = Math.max(1, msg.height);

          let webgpuStage: "none" | "pre_surface" | "unknown" | "post_surface" = "none";
          let lastErr: unknown;

          for (const step of plan) {
            if (state !== "initializing" || myGen !== initGeneration) {
              return;
            }
            if (step.backend === "webgl2" && webgpuStage === "post_surface") {
              // OffscreenCanvas context mode cannot switch from WebGPU to WebGL 2 in place;
              // reset to idle and request a fresh transferred OffscreenCanvas from main thread.
              state = "idle";
              scope.postMessage({
                type: "fallback_required",
                backend: "webgl2",
                reason: lastErr instanceof Error ? lastErr.message : String(lastErr),
              });
              return;
            }
            try {
              const mod = await step.load();
              if (state !== "initializing" || myGen !== initGeneration) {
                return;
              }
              const bytes = options.wasmBytes?.[step.backend];
              if (bytes === undefined) await mod.default();
              else await mod.default({ module_or_path: bytes });
              if (state !== "initializing" || myGen !== initGeneration) {
                return;
              }
              const factory = mod.WasmOgreEngine.create_with_offscreen_canvas;
              if (typeof factory !== "function") {
                throw new Error(
                  "Compiled WASM module does not export create_with_offscreen_canvas"
                );
              }
              const created = await factory(
                msg.canvas,
                options.sceneName ?? "WorkerOffscreenScene",
                step.backend
              );
              if (state !== "initializing" || myGen !== initGeneration) {
                created.free?.();
                return;
              }
              candidate = created;
              break;
            } catch (err) {
              lastErr = err;
              if (step.backend === "webgpu") {
                const errMsg = err instanceof Error ? err.message : String(err);
                if (errMsg.includes("[post_surface]")) {
                  webgpuStage = "post_surface";
                } else if (errMsg.includes("[pre_surface]")) {
                  webgpuStage = "pre_surface";
                } else {
                  webgpuStage = "unknown";
                }
              } else if (step.backend === "webgl2" && webgpuStage === "unknown") {
                // Reusing the original OffscreenCanvas for WebGL 2 failed after an untagged WebGPU
                // failure (e.g. context already locked in WebGPU mode); request a fresh canvas.
                if (state === "initializing" && myGen === initGeneration) {
                  state = "idle";
                  scope.postMessage({
                    type: "fallback_required",
                    backend: "webgl2",
                    reason: err instanceof Error ? err.message : String(err),
                  });
                }
                return;
              }
            }
          }

          if (!candidate) {
            throw lastErr instanceof Error
              ? lastErr
              : new Error(`Worker initialization failed: ${String(lastErr)}`);
          }

          // Transactional commit: apply all buffered operations BEFORE transitioning to `ready`.
          // If any buffered operation throws, `catch` frees `candidate` exactly once, resets to
          // `idle`, and emits a single `error` event so the host never gets stuck.
          if (pendingResize) {
            candidate.resize(Math.max(1, pendingResize.width), Math.max(1, pendingResize.height));
          }
          if (pendingCompositor) {
            applyCompositorOn(candidate, pendingCompositor);
          }
          if (pendingDebug) {
            candidate.set_debug_draw_flags(
              pendingDebug.wireframeAabb,
              pendingDebug.lightGizmos
            );
          }
          updateOrbitCameraOn(candidate);

          if (state !== "initializing" || myGen !== initGeneration) {
            candidate.free?.();
            candidate = null;
            return;
          }

          const backendName = candidate.backend_name();
          pendingResize = null;
          pendingCompositor = null;
          pendingDebug = null;

          engine = candidate;
          candidate = null;
          state = "ready";
          running = true;

          try {
            scheduleNext(tick);
          } catch (schedErr) {
            cancelLoop();
            engine.free?.();
            engine = null;
            state = "idle";
            throw schedErr;
          }

          scope.postMessage({ type: "ready", backend: backendName });
        } catch (err) {
          if (candidate) {
            candidate.free?.();
            candidate = null;
          }
          pendingResize = null;
          pendingCompositor = null;
          pendingDebug = null;
          // Orbit deltas accumulate during initialization just like buffered
          // settings. Only a canvas fallback continues the same attempt.
          ({ yaw, pitch, distance } = initialOrbit);
          if ((state as WorkerHostState) !== "disposed" && myGen === initGeneration) {
            state = "idle";
            scope.postMessage({
              type: "error",
              message: err instanceof Error ? err.message : String(err),
            });
          }
        }
      })();
      return;
    }

    if (state === "disposed") return;

    if (state === "initializing") {
      switch (msg.type) {
        case "resize":
          pendingResize = { width: Math.max(1, msg.width), height: Math.max(1, msg.height) };
          break;
        case "orbit":
          yaw += msg.deltaYaw;
          pitch += msg.deltaPitch;
          distance += msg.zoomDelta;
          break;
        case "compositor":
          pendingCompositor = msg.options;
          break;
        case "debug":
          pendingDebug = { wireframeAabb: msg.wireframeAabb, lightGizmos: msg.lightGizmos };
          break;
      }
      return;
    }

    if (state !== "ready" || !engine) return;

    switch (msg.type) {
      case "resize":
        engine.resize(Math.max(1, msg.width), Math.max(1, msg.height));
        break;
      case "orbit":
        yaw += msg.deltaYaw;
        pitch += msg.deltaPitch;
        distance += msg.zoomDelta;
        updateOrbitCameraOn(engine);
        break;
      case "compositor":
        applyCompositorOn(engine, msg.options);
        break;
      case "debug":
        engine.set_debug_draw_flags(msg.wireframeAabb, msg.lightGizmos);
        break;
    }
  });
}
