"use client";

import { useEffect, useRef, useState } from "react";
import type { FrameStats, MountedOgreSession } from "@ogre-wm/sdk";

/**
 * SSR-safe Next.js App Router client component that dynamically imports `@ogre-wm/sdk`
 * and its slim WebGPU / WebGL 2 WASM bundles strictly in the browser.
 */
export function OgreCanvas() {
  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const [hud, setHud] = useState("Loading OgreWM...");

  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    let session: MountedOgreSession | null = null;
    let cancelled = false;

    const report = (err: unknown) => {
      if (!cancelled) setHud(`Renderer error: ${String(err)}`);
    };
    void import("@ogre-wm/sdk")
      .then(({ mountOgreForReact }) => {
        if (cancelled) return;
        let update: (stats: FrameStats, dt: number) => void;
        session = mountOgreForReact(canvas, {
          orbit: { yaw: 0.55, pitch: 0.4, distance: 5.2 },
          onError: report,
          onFrame: (stats, dt) => update(stats, dt),
          preferredBackend: "auto",
          strictRendering: true,
          loadWebGpuWasm: () => import("@ogre-wm/sdk/wasm-webgpu"),
          loadWebGlWasm: () => import("@ogre-wm/sdk/wasm-webgl"),
          onCanvasReplaced: (fresh) => {
            canvasRef.current = fresh;
          },
          onReady: (root) => {
            if (cancelled) return;
            root.setCompositor({
              shadowsEnabled: true,
              toneMappingEnabled: true,
              exposure: 1.15,
              bloomIntensity: 0.25,
              fxaaEnabled: true,
              iblIntensity: 0.4,
              environment: "studio",
              skyboxEnabled: true,
              skyboxRoughness: 0.15,
              msaaSamples: 4,
            });
            root.setGpuProfilingEnabled(true);
            const hero = root.getSceneManager().getRootSceneNode().createChildSceneNode("NextHero");
            hero.attachNewEntity("HeroCube", 0, 0);

            let t = 0;
            let hudTimer = 0;
            update = (stats, dt) => {
              t += dt;
              hudTimer += dt;
              hero.setRotationEuler(0.15, t * 0.6, 0);
              if (hudTimer >= 0.2) {
                hudTimer = 0;
                const res = root.getResourceStats();
                const gpu = root.getGpuTimings();
                setHud(
                  gpu
                    ? `${stats.backend.toUpperCase()} | MSAA ${res.activeMsaaSamples}x | Scene ${gpu.sceneMs.toFixed(2)}ms`
                    : `${stats.backend.toUpperCase()} | MSAA ${res.activeMsaaSamples}x | DC ${stats.queuedDrawCalls}`
                );
              }
            };
          },
        });
      })
      .catch(report);

    return () => {
      cancelled = true;
      session?.dispose();
    };
  }, []);

  return (
    <div style={{ position: "relative", width: "100vw", height: "100vh" }}>
      <canvas ref={canvasRef} style={{ width: "100%", height: "100%", display: "block" }} />
      <div style={{ position: "fixed", top: 12, left: 12, padding: "6px 10px", background: "#0f172acc", color: "#e2e8f0", borderRadius: 6, fontFamily: "monospace", fontSize: 12 }}>
        {hud}
      </div>
    </div>
  );
}
