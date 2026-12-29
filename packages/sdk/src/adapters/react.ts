import { OgreRoot } from "../engine.js";
import { OrbitCameraController, type OrbitCameraOptions } from "../orbit-camera.js";
import type { EngineOptions, FrameStats, RayPickHit } from "../types.js";

export interface OgreMountOptions extends Omit<EngineOptions, "canvas" | "onReady"> {
  /** Low-level surface and first presented frame events. onReady still receives the mounted root. */
  onRendererReady?: EngineOptions["onReady"];
  orbit?: OrbitCameraOptions | false;
  dprCap?: number;
  /**
   * Invoked when `"auto"` late WebGPU fallback replaces the initial `<canvas>` with a fresh element.
   * Frameworks should sync refs/state here or pass `createFallbackCanvas` for framework-owned replacement.
   */
  onCanvasReplaced?: (newCanvas: HTMLCanvasElement, oldCanvas: HTMLCanvasElement) => void;
  onReady?: (root: OgreRoot) => void;
  onFrame?: (stats: FrameStats, deltaSec: number) => void;
  onPick?: (hit: RayPickHit | null) => void;
  onError?: (err: unknown) => void;
}

export interface MountedOgreSession {
  readonly ready: Promise<OgreRoot | null>;
  /** Currently active `<canvas>` element (updated automatically when fallback replaces the initial canvas). */
  readonly canvas: HTMLCanvasElement;
  dispose(): void;
}

/**
 * Framework-agnostic canvas mount controller designed for React `useEffect` (StrictMode-safe).
 *
 * When `"auto"` WebGPU fallback swaps in a fresh `<canvas>`, all sizing, orbit controls,
 * pointer ray-picking, `ResizeObserver`, and teardown automatically bind to the active canvas.
 * If the default DOM replacement was used (no custom `createFallbackCanvas`), `dispose()` restores
 * the original `<canvas>` node so React / Vue unmount reconciliation never throws `NotFoundError`.
 *
 * Example in React 18/19:
 * ```tsx
 * useEffect(() => {
 *   if (!canvasRef.current) return;
 *   const session = mountOgreForReact(canvasRef.current, {
 *     onCanvasReplaced: (fresh) => { canvasRef.current = fresh; },
 *     onReady,
 *     onFrame,
 *   });
 *   return () => session.dispose();
 * }, []);
 * ```
 */
export function mountOgreForReact(
  canvas: HTMLCanvasElement,
  options: OgreMountOptions = {}
): MountedOgreSession {
  let disposed = false;
  let activeCanvas = canvas;
  let replacedByDefaultDomSwap = false;
  let notifiedCanvasReplacement = false;
  let root: OgreRoot | null = null;
  let orbit: OrbitCameraController | null = null;
  let resizeObserver: ResizeObserver | null = null;
  let downPos: [number, number] | null = null;

  const dprCap = Math.max(1, Math.min(options.dprCap ?? 2, 3));
  const syncSize = () => {
    const dpr = typeof window !== "undefined" ? Math.min(window.devicePixelRatio || 1, dprCap) : 1;
    const w = Math.max(
      1,
      Math.floor((activeCanvas.clientWidth || activeCanvas.width || 640) * dpr)
    );
    const h = Math.max(
      1,
      Math.floor((activeCanvas.clientHeight || activeCanvas.height || 360) * dpr)
    );
    activeCanvas.width = w;
    activeCanvas.height = h;
    root?.resize(w, h);
  };

  const onPointerDown = (e: PointerEvent) => {
    downPos = [e.clientX, e.clientY];
  };
  const onPointerUp = (e: PointerEvent) => {
    if (!downPos || !root || !options.onPick) return;
    const dist = Math.hypot(e.clientX - downPos[0], e.clientY - downPos[1]);
    downPos = null;
    if (dist > 5) return;
    const rect = activeCanvas.getBoundingClientRect();
    const nx = (e.clientX - rect.left) / Math.max(rect.width, 1);
    const ny = (e.clientY - rect.top) / Math.max(rect.height, 1);
    options.onPick(root.getSceneManager().pickEntityAtScreen(nx, ny));
  };

  const restoreDefaultDomReplacementIfNeeded = () => {
    if (replacedByDefaultDomSwap && activeCanvas !== canvas) {
      const previous = activeCanvas;
      if (previous.parentNode) {
        try {
          previous.parentNode.replaceChild(canvas, previous);
        } catch {
          // Parent may already have been detached by host teardown.
        }
      }
      activeCanvas = canvas;
      replacedByDefaultDomSwap = false;
      if (notifiedCanvasReplacement) {
        notifiedCanvasReplacement = false;
        try {
          options.onCanvasReplaced?.(canvas, previous);
        } catch {
          // Ignore host ref-sync callback exceptions during teardown/restoration.
        }
      }
    }
  };

  const cleanupResources = (createdCandidate?: OgreRoot | null) => {
    resizeObserver?.disconnect();
    resizeObserver = null;
    if (typeof activeCanvas.removeEventListener === "function") {
      activeCanvas.removeEventListener("pointerdown", onPointerDown);
      activeCanvas.removeEventListener("pointerup", onPointerUp);
    }
    if (activeCanvas !== canvas && typeof canvas.removeEventListener === "function") {
      canvas.removeEventListener("pointerdown", onPointerDown);
      canvas.removeEventListener("pointerup", onPointerUp);
    }
    orbit?.dispose();
    orbit = null;
    const targetRoot = root ?? createdCandidate ?? null;
    root = null;
    targetRoot?.dispose();
    restoreDefaultDomReplacementIfNeeded();
  };

  // A StrictMode remount may already own the canvas when an old loader
  // completes. Abort before it can adopt that bridge or emit a ready event.
  const startup = new AbortController();
  const signal = options.signal;
  const cancelStartup = () => startup.abort(signal?.reason);
  if (signal?.aborted) cancelStartup();
  else signal?.addEventListener("abort", cancelStartup, { once: true });

  const ready = (async (): Promise<OgreRoot | null> => {
    let created: OgreRoot | null = null;
    try {
      syncSize();
      const { onReady, onRendererReady, ...engineOptions } = options;
      created = await OgreRoot.create({
        ...engineOptions, canvas, signal: startup.signal,
        ...(onRendererReady ? { onReady: onRendererReady } : {}),
      });
      const resolvedCanvas = created.canvas ?? canvas;
      if (resolvedCanvas !== activeCanvas) {
        activeCanvas = resolvedCanvas;
        replacedByDefaultDomSwap = !options.createFallbackCanvas;
      }
      if (disposed) {
        cleanupResources(created);
        return null;
      }
      if (activeCanvas !== canvas) {
        notifiedCanvasReplacement = true;
        options.onCanvasReplaced?.(activeCanvas, canvas);
        if (disposed) {
          cleanupResources(created);
          return null;
        }
      }
      root = created;
      syncSize();
      if (options.orbit !== false && typeof activeCanvas.addEventListener === "function") {
        orbit = new OrbitCameraController(created, activeCanvas, options.orbit ?? {});
      }
      if (options.onPick && typeof activeCanvas.addEventListener === "function") {
        activeCanvas.addEventListener("pointerdown", onPointerDown);
        activeCanvas.addEventListener("pointerup", onPointerUp);
      }
      if (typeof ResizeObserver !== "undefined") {
        resizeObserver = new ResizeObserver(syncSize);
        resizeObserver.observe(activeCanvas);
      }
      onReady?.(created);
      if (disposed) {
        cleanupResources(created);
        return null;
      }
      created.startRenderingLoop((stats, dt) => {
        if (!disposed) {
          options.onFrame?.(stats, dt);
        }
      });
      return created;
    } catch (err) {
      cleanupResources(created);
      if (!disposed) {
        options.onError?.(err);
      }
      return null;
    } finally {
      signal?.removeEventListener("abort", cancelStartup);
    }
  })();

  return {
    ready,
    get canvas() {
      return activeCanvas;
    },
    dispose() {
      disposed = true;
      startup.abort();
      cleanupResources();
    },
  };
}
