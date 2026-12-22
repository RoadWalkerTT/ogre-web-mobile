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
  | { type: "error"; message: string };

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
  private disposed = false;

  constructor(
    worker: Worker,
    canvas: HTMLCanvasElement,
    options: { preferredBackend?: "auto" | "webgpu" | "webgl2" } = {}
  ) {
    if (typeof canvas.transferControlToOffscreen !== "function") {
      throw new Error("OffscreenCanvas transferControlToOffscreen is unsupported in this runtime");
    }
    this.worker = worker;
    const offscreen = canvas.transferControlToOffscreen();
    const msg: OgreWorkerInboundMessage = {
      type: "init",
      canvas: offscreen,
      width: Math.max(1, canvas.width),
      height: Math.max(1, canvas.height),
      preferredBackend: options.preferredBackend ?? "auto",
    };
    this.worker.postMessage(msg, [offscreen]);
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
    const msg: OgreWorkerInboundMessage = { type: "dispose" };
    this.worker.postMessage(msg);
    this.worker.terminate();
  }
}
