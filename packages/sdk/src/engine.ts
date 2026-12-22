import { SceneManager } from "./scene-manager.js";
import type {
  CompositorOptions,
  EngineOptions,
  FrameStats,
  GraphicsBackend,
  WasmEngineBridge,
} from "./types.js";
import {
  detectWebGraphicsBackend,
  hasBrowserWebGpu,
  InMemoryEngineBridge,
  parseBackendKind,
} from "./wasm-bridge.js";

/**
 * Classic OGRE Root entry point for Web applications with dual-bundle WebGPU/WebGL 2 loading.
 */
export class OgreRoot {
  readonly backend: GraphicsBackend;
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
      this.backend = parseBackendKind(options.wasmEngine.backend_name());
    } else {
      this.backend = detectWebGraphicsBackend(options.canvas, options.preferredBackend ?? "auto");
      this.bridge = new InMemoryEngineBridge(sceneName, width, height);
    }

    this.sceneManager = new SceneManager(this.bridge, sceneName);
  }

  /**
   * Asynchronously initializes the Rust `wgpu` WASM renderer bound to an HTML `<canvas>`.
   *
   * Dual-bundle policy:
   * - Loads the slim `wasm-webgpu` bundle (~252 KB gzip) when WebGPU is available.
   * - Falls back to loading `wasm-webgl` only when WebGPU is absent or explicitly bypassed.
   */
  static async create(options: EngineOptions): Promise<OgreRoot> {
    if (!options.canvas || (!options.loadWebGpuWasm && !options.loadWebGlWasm)) {
      return new OgreRoot(options);
    }

    const sceneName = options.sceneName ?? "DefaultScene";
    const preferred = options.preferredBackend ?? "auto";
    const tryWebGpuFirst =
      preferred !== "webgl2" && hasBrowserWebGpu() && Boolean(options.loadWebGpuWasm);

    if (tryWebGpuFirst && options.loadWebGpuWasm) {
      try {
        const mod = await options.loadWebGpuWasm();
        await mod.default();
        const engine = await mod.WasmOgreEngine.create_with_canvas(
          options.canvas,
          sceneName,
          "webgpu"
        );
        return new OgreRoot({ ...options, wasmEngine: engine });
      } catch (webgpuErr) {
        if (preferred === "webgpu" || !options.loadWebGlWasm) {
          throw webgpuErr;
        }
      }
    }

    if (options.loadWebGlWasm) {
      const mod = await options.loadWebGlWasm();
      await mod.default();
      const engine = await mod.WasmOgreEngine.create_with_canvas(
        options.canvas,
        sceneName,
        "webgl2"
      );
      return new OgreRoot({ ...options, wasmEngine: engine });
    }

    return new OgreRoot(options);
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
