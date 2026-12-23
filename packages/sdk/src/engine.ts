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
 * Classic OGRE Root entry point for Web applications with dual-bundle WebGPU/WebGL 2 loading.
 */
export class OgreRoot {
  readonly backend: GraphicsBackend;
  /** True when running on the headless/in-memory bridge without an active GPU renderer. */
  readonly isSimulated: boolean;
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
   * - Loads the slim `wasm-webgpu` bundle (~260 KB gzip) when WebGPU is available.
   * - Falls back to `wasm-webgl` only when `preferredBackend === "auto"` and WebGPU is unavailable
   *   or fails initialization; explicit `"webgpu"` requests fail fast without falling back.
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

    let lastError: unknown;
    for (const step of plan) {
      try {
        const mod = await step.load();
        await mod.default();
        const engine = await mod.WasmOgreEngine.create_with_canvas(
          options.canvas,
          sceneName,
          step.backend
        );
        return new OgreRoot({ ...options, wasmEngine: engine });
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
