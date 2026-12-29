import type { CompositorOptions } from "../types.js";

export type OgreWorkerInboundMessage =
  | {
      type: "init";
      canvas: OffscreenCanvas;
      width: number;
      height: number;
      preferredBackend?: "auto" | "webgpu" | "webgl2";
    }
  | { type: "resize"; width: number; height: number }
  | { type: "orbit"; deltaYaw: number; deltaPitch: number; zoomDelta: number }
  | { type: "compositor"; options: CompositorOptions }
  | { type: "debug"; wireframeAabb: boolean; lightGizmos: boolean }
  | { type: "dispose" };

export type OgreWorkerOutboundMessage =
  | { type: "ready"; backend: string }
  | { type: "stats"; fps: number; drawCalls: number; instances: number }
  | { type: "fallback_required"; backend: "webgl2"; reason: string }
  | { type: "error"; message: string };

export interface OgreWorkerClientOptions {
  preferredBackend?: "auto" | "webgpu" | "webgl2";
  /**
   * Optional factory invoked when WebGPU fails after touching the transferred `OffscreenCanvas`,
   * returning a fresh `<canvas>` so the client automatically retransfers and initializes WebGL 2.
   */
  recreateCanvas?: (failedCanvas: HTMLCanvasElement) => HTMLCanvasElement;
  /** Invoked whenever the client swaps to a fresh `<canvas>` for fallback rendering. */
  onCanvasReplaced?: (newCanvas: HTMLCanvasElement) => void;
}

/**
 * Checks whether the current browser supports transferring a `<canvas>` to a Web Worker.
 */
export function supportsOffscreenCanvas(): boolean {
  return (
    typeof HTMLCanvasElement !== "undefined" &&
    typeof HTMLCanvasElement.prototype.transferControlToOffscreen === "function" &&
    typeof Worker !== "undefined"
  );
}

/**
 * Main-thread client driving an OgreWM renderer hosted inside a dedicated Web Worker
 * via `OffscreenCanvas`, isolating scene graph / GPU command encoding from UI thread jank.
 */
export class OgreOffscreenWorkerClient {
  private readonly worker: Worker;
  private canvas: HTMLCanvasElement;
  private readonly recreateCanvas?: ((failedCanvas: HTMLCanvasElement) => HTMLCanvasElement) | undefined;
  private readonly onCanvasReplaced?: ((newCanvas: HTMLCanvasElement) => void) | undefined;
  private readonly internalMessageListener: (ev: MessageEvent<OgreWorkerOutboundMessage>) => void;
  private disposed = false;

  constructor(
    worker: Worker,
    canvas: HTMLCanvasElement,
    options: OgreWorkerClientOptions = {}
  ) {
    if (typeof canvas.transferControlToOffscreen !== "function") {
      throw new Error("OffscreenCanvas transferControlToOffscreen is unsupported in this runtime");
    }
    this.worker = worker;
    this.canvas = canvas;
    this.recreateCanvas = options.recreateCanvas;
    this.onCanvasReplaced = options.onCanvasReplaced;

    this.internalMessageListener = (ev: MessageEvent<OgreWorkerOutboundMessage>) => {
      if (this.disposed) return;
      if (ev.data.type === "fallback_required" && ev.data.backend === "webgl2") {
        const fresh = this.tryCreateFreshCanvas();
        if (fresh) {
          this.reinitWithCanvas(fresh, "webgl2");
        }
      }
    };
    this.worker.addEventListener("message", this.internalMessageListener);

    this.transferAndInit(canvas, options.preferredBackend ?? "auto");
  }

  /** Returns the currently active `<canvas>` (updated if a fallback canvas replacement occurred). */
  getCanvas(): HTMLCanvasElement {
    return this.canvas;
  }

  /** Transfers a fresh `<canvas>` to the worker and re-initializes with `preferredBackend`. */
  reinitWithCanvas(
    newCanvas: HTMLCanvasElement,
    preferredBackend: "auto" | "webgpu" | "webgl2" = "webgl2"
  ): void {
    if (this.disposed) return;
    if (typeof newCanvas.transferControlToOffscreen !== "function") {
      throw new Error("OffscreenCanvas transferControlToOffscreen is unsupported on replacement canvas");
    }
    this.canvas = newCanvas;
    this.onCanvasReplaced?.(newCanvas);
    // A host callback can unmount or select a different canvas synchronously.
    if (this.disposed || this.canvas !== newCanvas) return;
    this.transferAndInit(newCanvas, preferredBackend);
  }

  private transferAndInit(
    targetCanvas: HTMLCanvasElement,
    preferredBackend: "auto" | "webgpu" | "webgl2"
  ): void {
    const offscreen = targetCanvas.transferControlToOffscreen();
    const msg: OgreWorkerInboundMessage = {
      type: "init",
      canvas: offscreen,
      width: Math.max(1, targetCanvas.width),
      height: Math.max(1, targetCanvas.height),
      preferredBackend,
    };
    this.worker.postMessage(msg, [offscreen]);
  }

  private tryCreateFreshCanvas(): HTMLCanvasElement | null {
    if (this.recreateCanvas) {
      return this.recreateCanvas(this.canvas);
    }
    if (typeof document !== "undefined" && this.canvas.parentNode) {
      const fresh = document.createElement("canvas");
      fresh.id = this.canvas.id;
      fresh.className = this.canvas.className;
      fresh.style.cssText = this.canvas.style.cssText;
      fresh.width = this.canvas.width;
      fresh.height = this.canvas.height;
      this.canvas.parentNode.replaceChild(fresh, this.canvas);
      return fresh;
    }
    return null;
  }

  resize(width: number, height: number): void {
    if (this.disposed) return;
    const msg: OgreWorkerInboundMessage = {
      type: "resize",
      width: Math.max(1, Math.floor(width)),
      height: Math.max(1, Math.floor(height)),
    };
    this.worker.postMessage(msg);
  }

  orbit(deltaYaw: number, deltaPitch: number, zoomDelta = 0): void {
    if (this.disposed) return;
    const msg: OgreWorkerInboundMessage = {
      type: "orbit",
      deltaYaw,
      deltaPitch,
      zoomDelta,
    };
    this.worker.postMessage(msg);
  }

  onMessage(handler: (msg: OgreWorkerOutboundMessage) => void): () => void {
    const wrapped = (ev: MessageEvent<OgreWorkerOutboundMessage>) => handler(ev.data);
    this.worker.addEventListener("message", wrapped);
    return () => this.worker.removeEventListener("message", wrapped);
  }

  setCompositor(options: CompositorOptions): void {
    if (this.disposed) return;
    const msg: OgreWorkerInboundMessage = { type: "compositor", options };
    this.worker.postMessage(msg);
  }

  setDebugFlags(wireframeAabb: boolean, lightGizmos: boolean): void {
    if (this.disposed) return;
    const msg: OgreWorkerInboundMessage = { type: "debug", wireframeAabb, lightGizmos };
    this.worker.postMessage(msg);
  }

  dispose(): void {
    if (this.disposed) return;
    this.disposed = true;
    this.worker.removeEventListener("message", this.internalMessageListener);
    const msg: OgreWorkerInboundMessage = { type: "dispose" };
    this.worker.postMessage(msg);
    this.worker.terminate();
  }
}
