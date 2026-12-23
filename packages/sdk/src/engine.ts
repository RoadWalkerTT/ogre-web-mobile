import { SceneManager } from "./scene-manager.js";
import type {
  CompositorOptions,
  EngineOptions,
  FrameStats,
  GraphicsBackend,
  WasmEngineBridge,
} from "./types.js";
import {
  InMemoryEngineBridge,
  parseBackendKind,
  probeBrowserWebGpuAdapter,
  resolveWebBackendPlan,
} from "./wasm-bridge.js";

/**
 * Tracks `<canvas>` elements that were touched by a failed WebGPU attempt so a subsequent retry
 * (even after transactional DOM restoration) never tries to bind a different context mode
 * (`webgl2`) directly onto a WebGPU-tainted canvas without replacing it first.
 */
const webgpuTaintedCanvases = new WeakSet<HTMLCanvasElement>();

/**
 * Classic OGRE Root entry point for Web applications with dual-bundle WebGPU/WebGL 2 loading.
 */
export class OgreRoot {
  readonly backend: GraphicsBackend;
  /** True when running on the headless/in-memory bridge without an active GPU renderer. */
  readonly isSimulated: boolean;
  /** Active HTMLCanvasElement bound to this renderer (may differ from initial canvas after WebGL 2 fallback swap). */
  readonly canvas: HTMLCanvasElement | null;
  private readonly bridge: WasmEngineBridge;
  private readonly sceneManager: SceneManager;
  private frameIndex = 0;
  private rafId: number | null = null;
  private running = false;
  private disposed = false;

  constructor(options: EngineOptions = {}) {
    const sceneName = options.sceneName ?? "DefaultScene";
    const width = options.canvas?.width || options.canvas?.clientWidth || 1280;
    const height = options.canvas?.height || options.canvas?.clientHeight || 720;
    this.canvas = options.canvas ?? null;

    if (options.wasmEngine) {
      this.bridge = options.wasmEngine;
      this.isSimulated = false;
    } else {
      this.bridge = new InMemoryEngineBridge(sceneName, width, height);
      this.isSimulated = true;
    }

    // Always report the active bridge's actual graphics backend (never misreport GPU capability
    // as an active renderer when operating on the in-memory headless bridge).
    this.backend = parseBackendKind(this.bridge.backend_name());
    this.sceneManager = new SceneManager(this.bridge, sceneName, () => this.disposed);
  }

  /**
   * Asynchronously initializes the Rust `wgpu` WASM renderer bound to an HTML `<canvas>`.
   *
   * Dual-bundle policy:
   * - Probes for a real WebGPU adapter before touching the canvas context.
   * - Loads the slim `wasm-webgpu` bundle (~263 KB gzip) when WebGPU is available.
   * - Falls back to `wasm-webgl` only when `preferredBackend === "auto"` and WebGPU is unavailable
   *   or fails initialization; when a WebGPU attempt already touched the canvas, automatically swaps
   *   in a fresh untainted `<canvas>` via `createFallbackCanvas` (or DOM replacement) so WebGL 2
   *   context creation succeeds cleanly. Explicit `"webgpu"` requests fail fast without falling back.
   */
  static async create(options: EngineOptions): Promise<OgreRoot> {
    if (!options.canvas || (!options.loadWebGpuWasm && !options.loadWebGlWasm)) {
      return new OgreRoot(options);
    }

    const sceneName = options.sceneName ?? "DefaultScene";
    const preferred = options.preferredBackend ?? "auto";
    const hasWebGpuAdapter =
      preferred === "webgl2" ? false : await probeBrowserWebGpuAdapter();
    const plan = resolveWebBackendPlan(preferred, hasWebGpuAdapter, {
      loadWebGpuWasm: options.loadWebGpuWasm,
      loadWebGlWasm: options.loadWebGlWasm,
    });

    let activeCanvas = options.canvas;
    let webgpuStage: "none" | "pre_surface" | "unknown" | "post_surface" = "none";
    let lastError: unknown;

    for (const step of plan) {
      try {
        const mod = await step.load();
        await mod.default();

        if (step.backend === "webgpu") {
          try {
            const engine = await mod.WasmOgreEngine.create_with_canvas(
              activeCanvas,
              sceneName,
              "webgpu"
            );
            return new OgreRoot({ ...options, canvas: activeCanvas, wasmEngine: engine });
          } catch (err) {
            lastError = err;
            const msg = err instanceof Error ? err.message : String(err);
            if (msg.includes("[post_surface]")) {
              webgpuStage = "post_surface";
              webgpuTaintedCanvases.add(activeCanvas);
            } else if (msg.includes("[pre_surface]")) {
              webgpuStage = "pre_surface";
            } else {
              webgpuStage = "unknown";
            }
            continue;
          }
        }

        // step.backend === "webgl2"
        const mustReplaceCanvas =
          webgpuStage === "post_surface" || webgpuTaintedCanvases.has(activeCanvas);
        if (mustReplaceCanvas) {
          const swapped = replaceTaintedCanvas(activeCanvas, options.createFallbackCanvas);
          try {
            const engine = await mod.WasmOgreEngine.create_with_canvas(
              swapped.canvas,
              sceneName,
              "webgl2"
            );
            return new OgreRoot({ ...options, canvas: swapped.canvas, wasmEngine: engine });
          } catch (glErr) {
            swapped.restore();
            throw glErr;
          }
        }

        // Reuse the untouched canvas first when WebGPU failed before acquiring a surface (or with an
        // untagged error), so detached canvases and framework-owned DOM nodes fall back without
        // unnecessary replacement. Only swap to a fresh canvas if reusing the original fails after
        // an unknown WebGPU failure (e.g. an injected post-context acquisition failure).
        try {
          const engine = await mod.WasmOgreEngine.create_with_canvas(
            activeCanvas,
            sceneName,
            "webgl2"
          );
          return new OgreRoot({ ...options, canvas: activeCanvas, wasmEngine: engine });
        } catch (reuseErr) {
          if (webgpuStage === "unknown") {
            webgpuTaintedCanvases.add(activeCanvas);
            const swapped = replaceTaintedCanvas(activeCanvas, options.createFallbackCanvas);
            try {
              const engine = await mod.WasmOgreEngine.create_with_canvas(
                swapped.canvas,
                sceneName,
                "webgl2"
              );
              return new OgreRoot({ ...options, canvas: swapped.canvas, wasmEngine: engine });
            } catch (glErr) {
              swapped.restore();
              throw glErr;
            }
          }
          throw reuseErr;
        }
      } catch (err) {
        lastError = err;
      }
    }

    throw lastError instanceof Error
      ? lastError
      : new Error(`Failed to initialize OgreWM renderer: ${String(lastError)}`);
  }

  getSceneManager(): SceneManager {
    return this.sceneManager;
  }

  setCameraPosition(x: number, y: number, z: number): this {
    this.bridge.set_camera_position(x, y, z);
    return this;
  }

  setCameraTarget(x: number, y: number, z: number): this {
    this.bridge.set_camera_target(x, y, z);
    return this;
  }

  setClearColor(r: number, g: number, b: number, a = 1.0): this {
    this.bridge.set_clear_color(r, g, b, a);
    return this;
  }

  setCompositor(options: CompositorOptions): this {
    const envCode =
      options.environment === "sunset" ? 1 : options.environment === "night" ? 2 : 0;
    this.bridge.set_compositor_params(
      options.shadowsEnabled,
      options.toneMappingEnabled,
      options.exposure,
      options.bloomIntensity,
      options.fxaaEnabled,
      options.iblIntensity,
      envCode
    );
    return this;
  }

  loadHdrEnvironment(hdrBytes: Uint8Array): this {
    this.bridge.load_hdr_environment(hdrBytes);
    return this;
  }

  setDebugDraw(options: { wireframeAabb?: boolean; lightGizmos?: boolean }): this {
    this.bridge.set_debug_draw_flags(
      Boolean(options.wireframeAabb),
      Boolean(options.lightGizmos)
    );
    return this;
  }

  resize(width: number, height: number): void {
    this.bridge.resize(Math.max(1, Math.floor(width)), Math.max(1, Math.floor(height)));
  }

  renderOneFrame(): FrameStats {
    const queuedDrawCalls = this.bridge.step_frame();
    this.frameIndex += 1;
    return {
      frameIndex: this.frameIndex,
      queuedDrawCalls,
      instanceCount: this.bridge.last_instance_count(),
      culledEntities: this.bridge.last_culled_count(),
      activeNodes: this.bridge.active_node_count(),
      backend: this.backend,
    };
  }

  startRenderingLoop(onFrame?: (stats: FrameStats, deltaSec: number) => void): void {
    if (this.running || this.disposed || typeof requestAnimationFrame === "undefined") {
      return;
    }
    this.running = true;
    let lastTime = performance.now();
    const tick = (now: number) => {
      if (!this.running || this.disposed) {
        this.rafId = null;
        return;
      }
      const deltaSec = Math.max(0, Math.min((now - lastTime) / 1000, 0.1));
      lastTime = now;
      const stats = this.renderOneFrame();
      onFrame?.(stats, deltaSec);
      if (this.running && !this.disposed) {
        this.rafId = requestAnimationFrame(tick);
      } else {
        this.rafId = null;
      }
    };
    this.rafId = requestAnimationFrame(tick);
  }

  stopRenderingLoop(): void {
    this.running = false;
    if (this.rafId !== null && typeof cancelAnimationFrame !== "undefined") {
      cancelAnimationFrame(this.rafId);
      this.rafId = null;
    }
  }

  /**
   * Stops the active rendering loop and releases the underlying WASM/GPU engine instance.
   * Safe to call multiple times (idempotent).
   */
  dispose(): void {
    if (this.disposed) {
      return;
    }
    this.disposed = true;
    this.stopRenderingLoop();
    this.bridge.free?.();
  }
}

interface CanvasSwapTransaction {
  readonly canvas: HTMLCanvasElement;
  restore(): void;
}

function replaceTaintedCanvas(
  failedCanvas: HTMLCanvasElement,
  customFactory?: (failedCanvas: HTMLCanvasElement) => HTMLCanvasElement
): CanvasSwapTransaction {
  if (customFactory) {
    // Caller owns lifetime and rollback semantics of custom-factory canvases.
    return {
      canvas: customFactory(failedCanvas),
      restore() {},
    };
  }
  if (typeof document !== "undefined" && failedCanvas.parentNode) {
    const fresh = document.createElement("canvas");
    fresh.id = failedCanvas.id;
    fresh.className = failedCanvas.className;
    fresh.style.cssText = failedCanvas.style.cssText;
    fresh.width = failedCanvas.width;
    fresh.height = failedCanvas.height;
    failedCanvas.parentNode.replaceChild(fresh, failedCanvas);
    let restored = false;
    return {
      canvas: fresh,
      restore() {
        if (restored) return;
        restored = true;
        if (fresh.parentNode) {
          try {
            fresh.parentNode.replaceChild(failedCanvas, fresh);
          } catch {
            // Host may have already detached the parent container.
          }
        }
      },
    };
  }
  throw new Error(
    "WebGPU initialization failed after acquiring canvas context; supply createFallbackCanvas (or mount the canvas in DOM) to fall back to WebGL 2 on a fresh canvas."
  );
}
