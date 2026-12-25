import { useEffect, useRef, useState } from "react";
import { mountOgreForReact, type GpuPassTimings, type MountedOgreSession } from "@ogre-wm/sdk";

export function App() {
  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const [status, setStatus] = useState("Initializing WebGPU / WebGL 2...");
  const [timings, setTimings] = useState<GpuPassTimings | null>(null);

  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    let session: MountedOgreSession | null = null;
    let cancelled = false;

    void mountOgreForReact(canvas, {
      preferredBackend: "auto",
      strictRendering: true,
      loadWebGpuWasm: () => import("@ogre-wm/sdk/wasm-webgpu"),
      loadWebGlWasm: () => import("@ogre-wm/sdk/wasm-webgl"),
      onCanvasReplaced: (fresh) => {
        canvasRef.current = fresh;
      },
      onReady: (root, orbit) => {
        if (cancelled) return;
        root.setCompositor({
          shadowsEnabled: true,
          toneMappingEnabled: true,
          exposure: 1.15,
          bloomIntensity: 0.28,
          fxaaEnabled: true,
          iblIntensity: 0.4,
          environment: "studio",
          skyboxEnabled: true,
          skyboxRoughness: 0.15,
          msaaSamples: 4,
        });
        const profiling = root.setGpuProfilingEnabled(true);
        const sm = root.getSceneManager();
        const hero = sm.getRootSceneNode().createChildSceneNode("Hero");
        hero.attachNewEntity("HeroCube", 0, 0);
        orbit.reset(0.6, 0.35, 5.0);

        let angle = 0;
        let hudTimer = 0;
        root.startRenderingLoop((stats, dt) => {
          angle += dt * 0.7;
          hudTimer += dt;
          hero.setRotationEuler(0.15, angle, 0);
          if (hudTimer >= 0.2) {
            hudTimer = 0;
            const res = root.getResourceStats();
            setStatus(`${stats.backend.toUpperCase()} | MSAA ${res.activeMsaaSamples}x | DC ${stats.queuedDrawCalls}`);
            if (profiling) {
              setTimings(root.getGpuTimings());
            }
          }
        });
      },
    })
      .then((mounted) => {
        if (cancelled) {
          mounted.dispose();
        } else {
          session = mounted;
        }
      })
      .catch((err) => setStatus(`Init failed: ${String(err)}`));

    return () => {
      cancelled = true;
      session?.dispose();
    };
  }, []);

  return (
    <main style={{ position: "relative", width: "100vw", height: "100vh", margin: 0 }}>
      <canvas ref={canvasRef} style={{ width: "100%", height: "100%", display: "block" }} />
      <aside style={{ position: "fixed", top: 12, left: 12, color: "#e2e8f0", background: "#0f172acc", padding: "8px 12px", borderRadius: 8, fontFamily: "monospace", fontSize: 12 }}>
        <div>{status}</div>
        {timings && (
          <div>
            Shadow {timings.shadowMs.toFixed(2)}ms | Scene {timings.sceneMs.toFixed(2)}ms | Post {timings.postMs.toFixed(2)}ms
          </div>
        )}
      </aside>
    </main>
  );
}
