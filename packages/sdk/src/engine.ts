import { gpuDetails } from "./frame-profiler.js";
import { FrameBudget } from "./frame-budget.js";
import { claimSurface, diagnose, duringStartup, SurfaceUnavailableError, watchSurface } from "./lifecycle.js";
import { FramePacer } from "./procedural/frame-pacer.js";
import { FrameProjection } from "./frame-projection.js";
import type { Vec3Tuple } from "./types.js";
import { SceneManager } from "./scene-manager.js";
import type {
  CameraPerspective,
  CompositorOptions,
  EngineResourceStats,
  RendererLoss,
  GpuPassTimings,
  GpuProfile,
  SceneLight,
  EngineOptions,
  FrameStats,
  GraphicsBackend,
  WasmEngineBridge,
  WasmModuleExports,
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
  /** In a host-owned loop call beginFrame before the simulation and finishFrame after drawing. */
  readonly frameBudget = new FrameBudget();
  readonly backend: GraphicsBackend;
  /** True when running on the headless/in-memory bridge without an active GPU renderer. */
  readonly isSimulated: boolean;
  /** Active HTMLCanvasElement bound to this renderer (may differ from initial canvas after WebGL 2 fallback swap). */
  readonly canvas: HTMLCanvasElement | null;
  private readonly bridge: WasmEngineBridge;
  private readonly sceneManager: SceneManager;
  private lightRows = new Float32Array(0);
  private frameIndex = 0;
  private frameProjection: FrameProjection | null = null;
  private frameCssWidth: number | undefined;
  private frameCssHeight: number | undefined;
  private rafId: number | null = null;
  private running = false;
  private loopGeneration = 0;
  private pacer: FramePacer | undefined;
  private disposed = false;
  private suspended = false;
  private loss?: RendererLoss;
  private readonly detachSurface: () => void;
  private readonly releaseSurface: () => void;
  private readonly options: EngineOptions;
  private recreation: AbortController | undefined;
  private loopCallback: ((stats: FrameStats, deltaSec: number) => void) | undefined;
  private restartLoop = false;

  constructor(options: EngineOptions = {}) {
    options.signal?.throwIfAborted();
    // A freed bridge and a previous startup signal must never be reused on retry.
    const { wasmEngine: _bridge, signal: _signal, ...restart } = options;
    this.options = restart;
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
    this.sceneManager = new SceneManager(
      this.bridge, sceneName, () => this.disposed, () => this.getFrameProjection()
    );
    this.detachSurface = watchSurface(this.canvas, this.backend, (source, reason) => this.reportLoss(source, reason));
    try {
      if (this.backend !== "headless") this.notifyReady("surface");
    } catch (error) {
      this.frameBudget.stopProfiling();
      this.detachSurface();
      throw error;
    }
    this.releaseSurface = claimSurface(this.canvas, this.backend);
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
    const { signal } = options;
    signal?.throwIfAborted();
    if (!options.canvas || (!options.loadWebGpuWasm && !options.loadWebGlWasm)) {
      return new OgreRoot(options);
    }

    const sceneName = options.sceneName ?? "DefaultScene";
    const preferred = options.preferredBackend ?? "auto";
    const hasWebGpuAdapter =
      preferred === "webgl2" ? false : await duringStartup(probeBrowserWebGpuAdapter(), signal);
    signal?.throwIfAborted();
    const plan = resolveWebBackendPlan(preferred, hasWebGpuAdapter, {
      loadWebGpuWasm: options.loadWebGpuWasm,
      loadWebGlWasm: options.loadWebGlWasm,
    });

    // A rejected loader-created bridge belongs to this factory. Caller-injected bridges
    // stay with their owner if the constructor fails.
    const createOn = async (canvas: HTMLCanvasElement, backend: "webgl2" | "webgpu",
      module: WasmModuleExports) => {
      signal?.throwIfAborted();
      const releaseSurface = claimSurface(canvas, backend);
      const release = (bridge: WasmEngineBridge) => {
        try {
          bridge.free?.();
        } finally {
          if (options.releaseContextOnDispose) releaseSurface();
        }
      };
      const wasmEngine = await duringStartup(
        module.WasmOgreEngine.create_with_canvas(canvas, sceneName, backend), signal, release
      );
      try {
        return new OgreRoot({ ...options, canvas, wasmEngine });
      } catch (err) {
        release(wasmEngine);
        throw err;
      }
    };
    const createOnFreshCanvas = async (module: WasmModuleExports) => {
      const swapped = replaceTaintedCanvas(activeCanvas, options.createFallbackCanvas);
      try {
        return await createOn(swapped.canvas, "webgl2", module);
      } catch (err) {
        swapped.restore();
        throw err;
      }
    };
    const activeCanvas = options.canvas;
    let webgpuStage: "none" | "pre_surface" | "unknown" | "post_surface" = "none";
    let lastError: unknown;

    for (const step of plan) {
      try {
        const mod = await duringStartup(step.load(), signal);
        signal?.throwIfAborted();
        const bytes = options.wasmBytes?.[step.backend];
        await duringStartup(bytes === undefined ? mod.default() : mod.default({ module_or_path: bytes }), signal);
        signal?.throwIfAborted();

        if (step.backend === "webgpu") {
          try {
            return await createOn(activeCanvas, "webgpu", mod);
          } catch (err) {
            signal?.throwIfAborted();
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
        if (mustReplaceCanvas) return await createOnFreshCanvas(mod);

        // Reuse the untouched canvas first when WebGPU failed before acquiring a surface (or with an
        // untagged error), so detached canvases and framework-owned DOM nodes fall back without
        // unnecessary replacement. Only swap to a fresh canvas if reusing the original fails after
        // an unknown WebGPU failure (e.g. an injected post-context acquisition failure).
        try {
          return await createOn(activeCanvas, "webgl2", mod);
        } catch (reuseErr) {
          signal?.throwIfAborted();
          if (webgpuStage === "unknown") {
            webgpuTaintedCanvases.add(activeCanvas);
            return await createOnFreshCanvas(mod);
          }
          throw reuseErr;
        }
      } catch (err) {
        signal?.throwIfAborted();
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

  /** Set a centered map view with a vertical span in world units. */
  setCameraOrthographic({ height, near, far }: {height: number; near: number; far: number}): this {
    if (!this.bridge.set_camera_orthographic) throw new Error("Orthographic views require a newer bridge");
    if (!this.bridge.set_camera_orthographic(height, near, far)) {
      throw new RangeError("Expected a finite lens with height > 0 and 0 ≤ near < far");
    }
    return this;
  }

  /** Last completed frame. Pass CSS dimensions to override the canvas layout size. */
  getFrameProjection(cssWidth?: number, cssHeight?: number): FrameProjection | null {
    if (!this.frameIndex || this.disposed || !this.bridge.frame_projection) return null;
    if (!this.frameProjection) {
      const data = this.bridge.frame_projection();
      if (data.length !== 50) return null;
      this.frameProjection = new FrameProjection(
        data, this.frameIndex, this.frameCssWidth, this.frameCssHeight
      );
    }
    const frame = this.frameProjection;
    return frame.withViewport(cssWidth ?? frame.viewport.cssWidth, cssHeight ?? frame.viewport.cssHeight);
  }

  worldToScreen(point: Vec3Tuple) {
    return this.getFrameProjection()?.worldToScreen(point) ?? null;
  }

  screenToRay(x: number, y: number) {
    return this.getFrameProjection()?.screenToRay(x, y) ?? null;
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

  /** Omit an unsampled near shadow cascade on eligible rigid scenes. Enabled by default. */
  setShadowReceiverCulling(enabled: boolean): boolean {
    if (this.disposed || this.loss) return false;
    return this.bridge.set_shadow_receiver_culling?.(enabled) ?? false;
  }

  /** Reuse HDR and bloom between identical rigid frames. Presentation still runs. */
  setSceneReuse(enabled: boolean): boolean {
    return this.bridge.set_scene_reuse?.(enabled) ?? false;
  }

  /** A reused frame has zero scene draw calls and a real final composite. */
  lastSceneReused(): boolean {
    return this.bridge.last_scene_reused?.() ?? false;
  }

  /** Set eligible WebGPU rigid draws to adaptive reuse or a diagnostic override. */
  setBundlePolicy(mode: "adaptive" | "direct" | "shadows" | "full"): boolean {
    const id = ["adaptive", "direct", "shadows", "full"].indexOf(mode);
    if (id < 0) throw new RangeError("Unknown WebGPU bundle policy");
    return this.bridge.set_bundle_policy?.(id) ?? false;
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

  /** Latest detailed sample, or null until supported and ready. Passes can overlap. */
  getGpuProfile(): GpuProfile | null {
    const sample = this.bridge.gpu_profile?.();
    if (!sample) return null;
    const details = gpuDetails(sample);
    if (!details) return null;
    return {
      frame: sample[0]!,
      preSkinMs: sample[1]!,
      shadowMs: sample[2]!,
      sceneMs: sample[3]!,
      postMs: sample[4]!,
      ...details,
    };
  }

  /** Returns resident CPU/GPU asset counts, byte usage, and active MSAA sample count. */
  getResourceStats(): EngineResourceStats {
    return {
      ...(this.bridge.gpu_mesh_bytes ? { gpuMeshBytes: this.bridge.gpu_mesh_bytes() } : {}),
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
    if (this.disposed) throw new Error("Renderer disposed");
    if (this.loss) throw new Error(this.loss.reason);
    if (this.suspended) throw new Error("Renderer suspended");
    const profile = this.frameBudget.profiler;
    profile?.mark("prepare");
    let queuedDrawCalls: number;
    try {
      queuedDrawCalls = this.bridge.step_frame();
    } catch (error) {
      this.reportLoss("submission", error instanceof Error ? error.message : String(error));
      throw error;
    }
    if (this.bridge.last_frame_presented?.() === false) throw new SurfaceUnavailableError();
    this.frameIndex += 1;
    this.frameProjection = null;
    // A late pointer event may arrive after layout changed but before another draw.
    this.frameCssWidth = this.canvas?.clientWidth || undefined;
    this.frameCssHeight = this.canvas?.clientHeight || undefined;
    const stats = {
      frameIndex: this.frameIndex,
      queuedDrawCalls,
      instanceCount: this.bridge.last_instance_count(),
      culledEntities: this.bridge.last_culled_count(),
      activeNodes: this.bridge.active_node_count(),
      backend: this.backend,
    };
    if (this.frameIndex === 1 && this.backend !== "headless") this.notifyReady("first-frame");
    profile?.mark("submit");
    return stats;
  }

  private notifyReady(stage: "surface" | "first-frame"): void {
    this.options.onReady?.({ stage, sceneName: this.sceneManager.name, backend: this.backend, frameIndex: this.frameIndex });
  }

  private reportLoss(source: RendererLoss["source"], reason: string): void {
    if (this.disposed || this.loss) return;
    this.stopRenderingLoop();
    this.loss = {
      backend: this.backend, source, reason, sceneName: this.sceneManager.name,
      retryable: Boolean(this.options.loadWebGlWasm || this.options.loadWebGpuWasm),
    };
    this.options.onDeviceLost?.(this.loss);
  }

  /** Sample immediately after rendering a known non-uniform scene. A solid clear looks blank. */
  diagnoseFrame(): "visible" | "blank" | "unavailable" {
    return this.disposed || !this.frameIndex || this.loss ? "unavailable" : diagnose(this.canvas);
  }

  /** Pause only this root and optionally evict unreferenced GPU buffers. */
  suspend({ releaseUnused = false } = {}): EngineResourceStats | null {
    if (this.disposed || this.loss) return null;
    if (!this.suspended) {
      this.suspended = true;
      this.restartLoop = this.running;
      this.pauseLoop();
    }
    if (releaseUnused) this.sceneManager.gcUnusedGpuResources();
    return this.getResourceStats();
  }

  resume(): "ready" | "recreate" | "disposed" {
    if (this.disposed) return "disposed";
    if (this.loss) return "recreate";
    this.suspended = false;
    if (this.restartLoop) this.startRenderingLoop(this.loopCallback);
    return "ready";
  }

  /** Create a new, empty scene on a fresh surface. The application rebuilds its scene on success. */
  async recreate(overrides: EngineOptions = {}): Promise<OgreRoot> {
    if (this.disposed || this.recreation) throw new Error("Renderer disposed or already recreating");
    const options = { ...this.options, ...overrides };
    const caller = options.signal;
    caller?.throwIfAborted();
    if (!options.loadWebGpuWasm && !options.loadWebGlWasm && !overrides.wasmEngine) {
      throw new Error("Recreation requires a WASM loader or a fresh renderer");
    }
    if (overrides.wasmEngine === this.bridge) throw new Error("Cannot reuse a failed renderer");
    if (overrides.wasmEngine) {
      delete options.loadWebGpuWasm;
      delete options.loadWebGlWasm;
    }
    // Both the caller and the current owner can cancel this startup only.
    const startup = new AbortController();
    const cancel = () => startup.abort(caller?.reason);
    caller?.addEventListener("abort", cancel, { once: true });
    options.signal = startup.signal;
    this.recreation = startup;
    let swap: CanvasSwapTransaction | undefined;
    let next: OgreRoot | undefined;
    try {
      if (this.canvas && options.canvas === this.canvas) {
        swap = replaceTaintedCanvas(this.canvas, options.createFallbackCanvas);
        if (swap.canvas === this.canvas) throw new Error("Recreation requires a fresh canvas");
        options.canvas = swap.canvas;
      }
      next = await OgreRoot.create(options);
      if (startup.signal.aborted) {
        next.dispose();
        throw startup.signal.reason;
      }
      this.recreation = undefined;
      this.dispose();
      return next;
    } catch (error) {
      // A successful WebGL fallback may have replaced the first fresh canvas again.
      swap?.restore(next?.canvas ?? undefined);
      throw error;
    } finally {
      this.recreation = undefined;
      caller?.removeEventListener("abort", cancel);
    }
  }

  startRenderingLoop(onFrame?: (stats: FrameStats, deltaSec: number) => void): void {
    if (this.running || this.disposed || this.loss || this.suspended || typeof requestAnimationFrame === "undefined") {
      return;
    }
    if (this.backend === "webgpu" && this.canvas?.getContext) {
      this.pacer ??= FramePacer.forCanvas(this.canvas);
    }
    this.restartLoop = false;
    this.loopCallback = onFrame;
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
      this.frameBudget.beginFrame();
      let stats: FrameStats;
      try {
        stats = this.renderOneFrame();
      } catch (error) {
        if (!(error instanceof SurfaceUnavailableError)) throw error;
        if (active()) schedule();
        return;
      }
      // A first-frame readiness callback may have stopped or replaced this loop.
      if (!active()) return;
      this.pacer?.submitted();
      onFrame?.(stats, deltaSec);
      this.frameBudget.profiler?.mark("overlay");
      if (active()) this.frameBudget.finishFrame();
      if (active()) schedule();
    };
    schedule();
  }

  stopRenderingLoop(): void {
    this.restartLoop = false;
    this.loopCallback = undefined;
    this.pauseLoop();
  }

  private pauseLoop(): void {
    this.frameBudget.reset();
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
    this.recreation?.abort(new Error("Renderer disposed during recreation"));
    this.stopRenderingLoop();
    this.frameBudget.stopProfiling();
    this.detachSurface();
    this.pacer = undefined;
    const root = this.sceneManager.getRootSceneNode();
    root.invalidateSubtree(root.handle);
    try {
      this.bridge.free?.();
    } finally {
      if (this.options.releaseContextOnDispose) this.releaseSurface();
    }
  }
}

interface CanvasSwapTransaction {
  readonly canvas: HTMLCanvasElement;
  restore(replacement?: HTMLCanvasElement): void;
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
      restore(replacement = fresh) {
        if (restored) return;
        restored = true;
        if (replacement.parentNode) {
          try {
            replacement.parentNode.replaceChild(failedCanvas, replacement);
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
