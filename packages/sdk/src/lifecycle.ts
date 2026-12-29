import type { GraphicsBackend, RendererLoss } from "./types.js";

/** Acquisition skipped this frame. The renderer can try again on the next tick. */
export class SurfaceUnavailableError extends Error {
  readonly retryable = true;
  constructor() {
    super("Surface acquisition skipped. Retry on the next frame.");
    this.name = "SurfaceUnavailableError";
  }
}

/** Browser adapter probes, WASM initialization and GPU creation are not abortable themselves. */
export function duringStartup<T>(task: Promise<T>, signal?: AbortSignal, release?: (late: T) => void): Promise<T> {
  if (!signal) return task;
  return new Promise<T>((resolve, reject) => {
    const abort = () => reject(signal.reason);
    const cleanup = () => signal.removeEventListener("abort", abort);
    signal.addEventListener("abort", abort, { once: true });
    if (signal.aborted) abort();
    task.then(value => {
      cleanup();
      if (signal.aborted) release?.(value);
      else resolve(value);
    }, err => {
      cleanup();
      reject(err);
    });
  });
}

type DeviceLost = Promise<{ reason?: string; message?: string }>;
interface GpuContext {
  getConfiguration?(): { device?: { lost?: DeviceLost } } | null;
  unconfigure?(): void;
}

/** Promise callbacks outlive removed DOM listeners. Clear their only reference to the root. */
function watchDevice(
  lost: DeviceLost,
  notify: ((reason: string) => void) | undefined
): () => void {
  void lost.then(
    info => notify?.(info.message || info.reason || "WebGPU device lost"),
    () => notify?.("WebGPU device disconnected")
  );
  return () => { notify = undefined; };
}

export function watchSurface(
  canvas: HTMLCanvasElement | null, backend: GraphicsBackend,
  report: (source: RendererLoss["source"], reason: string) => void
): () => void {
  if (!canvas || (backend !== "webgpu" && backend !== "webgl2")) return () => {};
  const name = backend === "webgl2" ? "webglcontextlost" : "contextlost";
  const onLoss = (event: Event) => {
    event.preventDefault();
    report("context-lost", (event as WebGLContextEvent).statusMessage || backend + " context lost");
  };
  canvas.addEventListener?.(name, onLoss);
  let detach: (() => void) | undefined;
  if (backend === "webgpu") {
    try {
      const surface = canvas.getContext?.("webgpu") as GpuContext | null;
      const lost = surface?.getConfiguration?.()?.device?.lost;
      if (lost) detach = watchDevice(lost, reason => report("device-lost", reason));
    } catch {
      // Some canvas adapters expose only DOM events.
    }
  }
  return () => {
    canvas.removeEventListener?.(name, onLoss);
    detach?.();
  };
}

// A cancelled loader may finish after the host has already retried on that element.
// Its bridge still needs freeing, but it must not explicitly lose the new context.
const owners = new WeakMap<HTMLCanvasElement, symbol>();

export function claimSurface(canvas: HTMLCanvasElement | null, backend: GraphicsBackend): () => void {
  if (!canvas || (backend !== "webgl2" && backend !== "webgpu")) return () => {};
  const owner = Symbol();
  owners.set(canvas, owner);
  return () => {
    if (owners.get(canvas) !== owner) return;
    owners.delete(canvas);
    releaseSurface(canvas, backend);
  };
}

function releaseSurface(canvas: HTMLCanvasElement, backend: GraphicsBackend): void {
  try {
    if (backend === "webgl2") canvas?.getContext?.("webgl2")?.getExtension("WEBGL_lose_context")?.loseContext();
    if (backend === "webgpu") (canvas?.getContext?.("webgpu") as GpuContext | null)?.unconfigure?.();
  } catch {
    // A previously lost or detached context may no longer be accessible.
  }
}

/** Small, opt-in readback for a non-uniform test scene. Never runs in the frame loop. */
export function diagnose(canvas: HTMLCanvasElement | null): "visible" | "blank" | "unavailable" {
  if (!canvas || typeof document === "undefined") return "unavailable";
  try {
    const copy = document.createElement("canvas");
    copy.width = copy.height = 32;
    const ctx = copy.getContext("2d");
    if (!ctx) return "unavailable";
    ctx.drawImage(canvas, 0, 0, 32, 32);
    const pixels = ctx.getImageData(0, 0, 32, 32).data;
    for (let i = 4; i < pixels.length; i++) {
      if ((i & 3) !== 3 && Math.abs(pixels[i]! - pixels[i & 3]!) > 4) return "visible";
    }
    return "blank";
  } catch {
    return "unavailable";
  }
}
