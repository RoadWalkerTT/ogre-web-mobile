import { FramePacer } from "./procedural/frame-pacer.js";
import { SceneManager } from "./scene-manager.js";
import type {
  CameraPerspective,
  CompositorOptions,
  EngineResourceStats,
  GpuPassTimings,
  SceneLight,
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
  private lightRows = new Float32Array(0);
  private frameIndex = 0;
  private rafId: number | null = null;
  private running = false;
  private loopGeneration = 0;
  private pacer: FramePacer | undefined;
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
      const explicit = options.preferredBackend && options.preferredBackend !== "auto";
      if (options.strictRendering || (options.canvas && explicit)) {
        throw new Error("Rendering requires a canvas and a matching WASM loader in OgreRoot.create(), or an initialized renderer.");
      }
      if (options.canvas) {
        console.warn("OgreWM is running headless. Use OgreRoot.create() with loadWebGpuWasm or loadWebGlWasm to render to a canvas.");
      }
      this.bridge = new InMemoryEngineBridge(sceneName, width, height);
      this.isSimulated = true;
    }

    // Always report the active bridge's actual graphics backend (never misreport GPU capability
    // as an active renderer when operating on the in-memory headless bridge).
    this.backend = parseBackendKind(this.bridge.backend_name());
    if (options.strictRendering && this.backend === "headless") {
      throw new Error("strictRendering requires an active renderer. The WASM bridge is headless.");
    }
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

    // A rejected loader-created bridge belongs to this factory. Caller-injected bridges
    // stay with their owner if the constructor fails.
    const adopt = (canvas: HTMLCanvasElement, wasmEngine: WasmEngineBridge) => {
      try {
        return new OgreRoot({ ...options, canvas, wasmEngine });
      } catch (err) {
        wasmEngine.free?.();
        throw err;
      }
    };
    const activeCanvas = options.canvas;
    let webgpuStage: "none" | "pre_surface" | "unknown" | "post_surface" = "none";
    let lastError: unknown;

    for (const step of plan) {
      try {
        const mod = await step.load();
        const bytes = options.wasmBytes?.[step.backend];
        if (bytes === undefined) await mod.default();
        else await mod.default({ module_or_path: bytes });

        if (step.backend === "webgpu") {
          try {
            const engine = await mod.WasmOgreEngine.create_with_canvas(
              activeCanvas,
              sceneName,
              "webgpu"
            );
            return adopt(activeCanvas, engine);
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
            return adopt(swapped.canvas, engine);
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
          return adopt(activeCanvas, engine);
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
              return adopt(swapped.canvas, engine);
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

  /** Set a perspective lens. Resizing preserves the shift and updates the aspect ratio. */
  setCameraPerspective({ fovYRadians, near, far, shiftX = 0, shiftY = 0 }: CameraPerspective): this {
    if (!this.bridge.set_camera_perspective) throw new Error("Camera lens updates require a newer bridge");
    if (!this.bridge.set_camera_perspective(fovYRadians, near, far, shiftX, shiftY)) {
      throw new RangeError("Expected a finite lens with 0 < fovYRadians < π and 0 < near < far");
    }
    return this;
  }

  /** Replace all direct lights atomically. An empty array clears the direct lights. */
  setLights(lights: readonly SceneLight[]): this {
    if (!this.bridge.set_lights_packed) throw new Error("Light updates require a newer bridge");
    if (lights.length > 4) throw new RangeError("Up to four direct lights are supported");
    if (this.lightRows.length !== lights.length * 8) {
      this.lightRows = new Float32Array(lights.length * 8);
    }
    const packed = this.lightRows;
    lights.forEach((light, i) => {
      const offset = i * 8;
      if (light.type === "point") {
        if (!(Math.fround(light.range) > 0)) throw new RangeError("Point lights need a positive range");
        packed.set(light.position, offset);
        packed[offset + 7] = light.range;
      } else {
        packed.set(light.direction, offset);
        packed[offset + 7] = 0;
      }
      packed.set(light.color, offset + 3);
      packed[offset + 6] = light.intensity;
    });
    if (!this.bridge.set_lights_packed(packed)) {
      throw new RangeError("Expected finite lights, nonnegative RGB and intensity, and valid directions");
    }
    return this;
  }

  setAmbientLight(r: number, g: number, b: number): this {
    if (!this.bridge.set_ambient_light) throw new Error("Light updates require a newer bridge");
    if (!this.bridge.set_ambient_light(r, g, b)) throw new RangeError("Expected nonnegative finite RGB");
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
    if (
      this.bridge.set_compositor_v2 &&
      (options.skyboxEnabled !== undefined ||
        options.skyboxRoughness !== undefined ||
        options.msaaSamples !== undefined)
    ) {
      this.bridge.set_compositor_v2(
        options.skyboxEnabled ?? false,
        options.skyboxRoughness ?? 0.15,
        options.msaaSamples ?? 1
      );
    }
    return this;
  }

  /** Enables or disables GPU `TIMESTAMP_QUERY` pass profiling when supported by the backend. */
  setGpuProfilingEnabled(enabled: boolean): boolean {
    return this.bridge.set_gpu_profiling_enabled?.(enabled) ?? false;
  }

  /** Returns the latest completed GPU pass timing sample in milliseconds, or `null` if unavailable. */
  getGpuTimings(): GpuPassTimings | null {
    const sample = this.bridge.gpu_timings?.();
    if (!sample || sample.length < 5) {
      return null;
    }
    return {
      frame: sample[0]!,
      preSkinMs: sample[1]!,
      shadowMs: sample[2]!,
      sceneMs: sample[3]!,
      postMs: sample[4]!,
    };
  }

  /** Returns resident CPU/GPU asset counts, byte usage, and active MSAA sample count. */
  getResourceStats(): EngineResourceStats {
    return {
      activeMeshes: this.bridge.active_mesh_count?.() ?? 0,
      activeMaterials: this.bridge.active_material_count?.() ?? 0,
      activeTextures: this.bridge.active_texture_count?.() ?? 0,
      residentAssetBytes: this.bridge.resident_asset_bytes?.() ?? 0,
      residentDecodedTextureBytes: this.bridge.resident_decoded_texture_bytes?.() ?? 0,
      activeMsaaSamples: this.bridge.active_msaa_samples?.() ?? 1,
    };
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
    if (this.backend === "webgpu" && this.canvas?.getContext) {
      this.pacer ??= FramePacer.forCanvas(this.canvas);
    }
    this.running = true;
    const generation = ++this.loopGeneration;
    const active = () => this.running && !this.disposed && generation === this.loopGeneration;
    let lastTime = performance.now();
    const schedule = () => {
      if (this.pacer) this.pacer.requestFrame(tick);
      else this.rafId = requestAnimationFrame(tick);
    };
    const tick = (now: number) => {
      // A queue completion may arrive after stop, restart or disposal. Never let
      // an old completion submit to a new loop or clear its animation handle.
      if (!active()) return;
      this.rafId = null;
      const deltaSec = Math.max(0, Math.min((now - lastTime) / 1000, 0.1));
      lastTime = now;
      const stats = this.renderOneFrame();
      this.pacer?.submitted();
      onFrame?.(stats, deltaSec);
      if (active()) schedule();
    };
    schedule();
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
