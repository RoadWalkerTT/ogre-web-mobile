import { OgreRoot } from "../engine.js";
import { OrbitCameraController, type OrbitCameraOptions } from "../orbit-camera.js";
import type { EngineOptions, FrameStats, RayPickHit } from "../types.js";

export interface OgreMountOptions extends Omit<EngineOptions, "canvas"> {
  orbit?: OrbitCameraOptions | false;
  dprCap?: number;
  onReady?: (root: OgreRoot) => void;
  onFrame?: (stats: FrameStats, deltaSec: number) => void;
  onPick?: (hit: RayPickHit | null) => void;
  onError?: (err: unknown) => void;
}

export interface MountedOgreSession {
  readonly ready: Promise<OgreRoot | null>;
  dispose(): void;
}

/**
 * Framework-agnostic canvas mount controller designed for React `useEffect` (StrictMode-safe).
 *
 * Example in React 18/19:
 * ```tsx
 * useEffect(() => {
 *   if (!canvasRef.current) return;
 *   const session = mountOgreForReact(canvasRef.current, { onReady, onFrame });
 *   return () => session.dispose();
 * }, []);
 * ```
 */
export function mountOgreForReact(
  canvas: HTMLCanvasElement,
  options: OgreMountOptions = {}
): MountedOgreSession {
  let disposed = false;
  let root: OgreRoot | null = null;
  let orbit: OrbitCameraController | null = null;
  let resizeObserver: ResizeObserver | null = null;
  let downPos: [number, number] | null = null;

  const dprCap = Math.max(1, Math.min(options.dprCap ?? 2, 3));
  const syncSize = () => {
    const dpr = typeof window !== "undefined" ? Math.min(window.devicePixelRatio || 1, dprCap) : 1;
    const w = Math.max(1, Math.floor((canvas.clientWidth || canvas.width || 640) * dpr));
    const h = Math.max(1, Math.floor((canvas.clientHeight || canvas.height || 360) * dpr));
    canvas.width = w;
    canvas.height = h;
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
    const rect = canvas.getBoundingClientRect();
    const nx = (e.clientX - rect.left) / Math.max(rect.width, 1);
    const ny = (e.clientY - rect.top) / Math.max(rect.height, 1);
    options.onPick(root.getSceneManager().pickEntityAtScreen(nx, ny));
  };

  const ready = (async (): Promise<OgreRoot | null> => {
    try {
      syncSize();
      const created = await OgreRoot.create({ ...options, canvas });
      if (disposed) {
        created.stopRenderingLoop();
        return null;
      }
      root = created;
      if (options.orbit !== false && typeof canvas.addEventListener === "function") {
        orbit = new OrbitCameraController(created, canvas, options.orbit ?? {});
      }
      if (options.onPick && typeof canvas.addEventListener === "function") {
        canvas.addEventListener("pointerdown", onPointerDown);
        canvas.addEventListener("pointerup", onPointerUp);
      }
      if (typeof ResizeObserver !== "undefined") {
        resizeObserver = new ResizeObserver(syncSize);
        resizeObserver.observe(canvas);
      }
      options.onReady?.(created);
      created.startRenderingLoop((stats, dt) => {
        if (!disposed) {
          options.onFrame?.(stats, dt);
        }
      });
      return created;
    } catch (err) {
      if (!disposed) {
        options.onError?.(err);
      }
      return null;
    }
  })();

  return {
    ready,
    dispose() {
      disposed = true;
      resizeObserver?.disconnect();
      resizeObserver = null;
      if (typeof canvas.removeEventListener === "function") {
        canvas.removeEventListener("pointerdown", onPointerDown);
        canvas.removeEventListener("pointerup", onPointerUp);
      }
      orbit?.dispose();
      orbit = null;
      root?.stopRenderingLoop();
      root = null;
    },
  };
}
