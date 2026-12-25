import {
  OgreRoot,
  OrbitCameraController,
  type CompositorOptions,
  type EnvironmentPresetName,
} from "@ogre-wm/sdk";

const canvas = document.getElementById("ogre-canvas") as HTMLCanvasElement | null;
const hudMetrics = document.getElementById("hud-metrics");
const statusMsg = document.getElementById("status-msg");
const sceneTreeEl = document.getElementById("scene-tree");
const inspectorEl = document.getElementById("scene-inspector");
const toggleInspectorBtn = document.getElementById("btn-toggle-inspector");
const closeInspectorBtn = document.getElementById("btn-close-inspector");
const errorOverlay = document.getElementById("error-overlay");
const errorMessageEl = document.getElementById("error-message");
const retryInitBtn = document.getElementById("btn-retry-init");
const switchWebgl2Btn = document.getElementById("btn-switch-webgl2");

const MAX_UPLOAD_BYTES = 64 * 1024 * 1024;

if (!canvas) {
  throw new Error("Missing #ogre-canvas element");
}

const setInspectorOpen = (open: boolean) => {
  inspectorEl?.classList.toggle("open", open);
  toggleInspectorBtn?.setAttribute("aria-expanded", String(open));
  if (toggleInspectorBtn) {
    toggleInspectorBtn.textContent = open ? "Hide" : "Inspector";
  }
};
toggleInspectorBtn?.addEventListener("click", () => {
  setInspectorOpen(!inspectorEl?.classList.contains("open"));
});
closeInspectorBtn?.addEventListener("click", () => setInspectorOpen(false));

let activeCanvas: HTMLCanvasElement = canvas;
const syncCanvasBackingSize = () => {
  const dpr = Math.min(window.devicePixelRatio || 1, 2);
  activeCanvas.width = Math.max(1, Math.floor(window.innerWidth * dpr));
  activeCanvas.height = Math.max(1, Math.floor(window.innerHeight * dpr));
};

syncCanvasBackingSize();

async function bootstrap() {
  const urlBackend = new URLSearchParams(window.location.search).get("backend");
  const preferredBackend: "auto" | "webgpu" | "webgl2" =
    urlBackend === "webgpu" || urlBackend === "webgl2" ? urlBackend : "auto";

  const navigateWithBackend = (next: string) => {
    const url = new URL(window.location.href);
    if (next === "auto") {
      url.searchParams.delete("backend");
    } else {
      url.searchParams.set("backend", next);
    }
    window.location.href = url.toString();
  };

  const backendEl = document.getElementById("opt-backend") as HTMLSelectElement | null;
  if (backendEl) {
    backendEl.value = preferredBackend;
    backendEl.addEventListener("change", () => navigateWithBackend(backendEl.value));
  }

  retryInitBtn?.addEventListener("click", () => window.location.reload());
  switchWebgl2Btn?.addEventListener("click", () => navigateWithBackend("webgl2"));

  let root: OgreRoot;
  const modeLabel = "WASM Dual-Bundle";

  try {
    root = await OgreRoot.create({
      canvas: activeCanvas,
      sceneName: "OgreWMPlayground",
      strictRendering: true,
      preferredBackend,
      loadWebGpuWasm: () =>
        import("@ogre-wm/sdk/wasm-webgpu"),
      loadWebGlWasm: () =>
        import("@ogre-wm/sdk/wasm-webgl"),
      createFallbackCanvas: (failed) => {
        const fresh = document.createElement("canvas");
        fresh.id = failed.id;
        fresh.className = failed.className;
        fresh.style.cssText = failed.style.cssText;
        fresh.width = failed.width;
        fresh.height = failed.height;
        failed.parentNode?.replaceChild(fresh, failed);
        activeCanvas = fresh;
        return fresh;
      },
    });
    if (root.canvas) {
      activeCanvas = root.canvas;
    }
  } catch (err) {
    const detail = err instanceof Error ? err.message : String(err);
    if (hudMetrics) {
      hudMetrics.textContent = `Renderer:   Inactive\nRequested:  ${preferredBackend}`;
    }
    if (statusMsg) {
      statusMsg.textContent = `Initialization failed: ${detail}`;
    }
    if (errorMessageEl) {
      errorMessageEl.textContent = detail;
    }
    if (switchWebgl2Btn) {
      (switchWebgl2Btn as HTMLButtonElement).style.display =
        preferredBackend === "webgl2" ? "none" : "inline-block";
    }
    errorOverlay?.classList.add("visible");
    return;
  }

  root.setClearColor(0.012, 0.02, 0.042, 1.0);

  const orbit = new OrbitCameraController(root, activeCanvas, {
    yaw: 0.55,
    pitch: 0.42,
    distance: 6.2,
  });

  const sceneManager = root.getSceneManager();
  const parsedCount = sceneManager.loadOgreMaterialScript(`
    material Demo/AnodizedCobalt {
      technique {
        pass {
          diffuse 0.22 0.56 0.94 1.0
          specular 1.0 1.0 1.0 96.0
          texture_unit {
            texture checker_albedo.png
          }
        }
      }
    }
    material Demo/WarmCopper {
      technique {
        pass {
          diffuse 0.92 0.48 0.24 1.0
          specular 1.0 0.8 0.6 64.0
        }
      }
    }
    material Demo/FloorSlate {
      technique {
        pass {
          diffuse 0.24 0.28 0.36 1.0
          specular 0.4 0.4 0.4 24.0
        }
      }
    }
  `);

  const rootNode = sceneManager.getRootSceneNode();

  // Floor plane to receive directional shadows
  const floorNode = rootNode
    .createChildSceneNode("ShadowReceiverFloor")
    .setPosition(0, -1.65, 0)
    .setScale(14, 0.2, 14);
  const floorEnt = floorNode.attachNewEntity("FloorEntity", 0, parsedCount >= 3 ? 3 : 0);
  sceneManager.setEntityCastShadows(floorEnt.handle, false);

  // Rotating hero hierarchy
  const pivotNode = rootNode.createChildSceneNode("PivotNode").setPosition(0, 0.1, 0);
  const heroCube = pivotNode
    .createChildSceneNode("HeroCubeNode")
    .setPosition(0, 0.2, 0)
    .setScale(1.4, 1.4, 1.4);
  const heroEntity = heroCube.attachNewEntity("HeroCube", 0, parsedCount >= 1 ? 1 : 0);

  const satelliteCube = pivotNode
    .createChildSceneNode("SatelliteCubeNode")
    .setPosition(2.15, 0.45, 0)
    .setScale(0.55, 0.55, 0.55);
  satelliteCube.attachNewEntity("SatelliteCube", 0, parsedCount >= 2 ? 2 : 0);

  // GPU hardware-skinned articulated beam with real-time Wave / Twist animation
  sceneManager.spawnSkinnedBeam(-2.15, -1.55, -0.35, parsedCount >= 2 ? 2 : 0);

  const updateInspectorTree = () => {
    if (sceneTreeEl) {
      sceneTreeEl.textContent = sceneManager.getSceneTreeText(28);
    }
  };
  updateInspectorTree();

  // Wire Compositor controls
  const shadowsEl = document.getElementById("opt-shadows") as HTMLInputElement | null;
  const tonemapEl = document.getElementById("opt-tonemap") as HTMLInputElement | null;
  const fxaaEl = document.getElementById("opt-fxaa") as HTMLInputElement | null;
  const skyboxEl = document.getElementById("opt-skybox") as HTMLInputElement | null;
  const skyboxRoughEl = document.getElementById("opt-skybox-rough") as HTMLInputElement | null;
  const msaaEl = document.getElementById("opt-msaa") as HTMLInputElement | null;
  const gpuProfileEl = document.getElementById("opt-gpu-profile") as HTMLInputElement | null;
  const exposureEl = document.getElementById("opt-exposure") as HTMLInputElement | null;
  const bloomEl = document.getElementById("opt-bloom") as HTMLInputElement | null;
  const envEl = document.getElementById("opt-env") as HTMLSelectElement | null;
  const debugEl = document.getElementById("opt-debug") as HTMLInputElement | null;

  let gpuProfilingActive = false;
  gpuProfileEl?.addEventListener("input", () => {
    const requested = Boolean(gpuProfileEl.checked);
    gpuProfilingActive = root.setGpuProfilingEnabled(requested);
    if (statusMsg) {
      statusMsg.textContent = requested
        ? gpuProfilingActive
          ? "GPU TIMESTAMP_QUERY profiler active."
          : "GPU TIMESTAMP_QUERY unavailable on this adapter."
        : "GPU profiler OFF.";
    }
  });

  debugEl?.addEventListener("input", () => {
    const on = Boolean(debugEl.checked);
    root.setDebugDraw({ wireframeAabb: on, lightGizmos: on });
    if (statusMsg) statusMsg.textContent = on ? "Debug AABB & light gizmos ON." : "Debug overlay OFF.";
  });

  const syncCompositor = () => {
    const env = (envEl?.value ?? "studio") as EnvironmentPresetName;
    const opts: CompositorOptions = {
      shadowsEnabled: shadowsEl?.checked ?? true,
      toneMappingEnabled: tonemapEl?.checked ?? true,
      exposure: Number(exposureEl?.value ?? 1.15),
      bloomIntensity: Number(bloomEl?.value ?? 0.22),
      fxaaEnabled: fxaaEl?.checked ?? true,
      iblIntensity: 0.35,
      environment: env,
      skyboxEnabled: skyboxEl?.checked ?? true,
      skyboxRoughness: Number(skyboxRoughEl?.value ?? 0.15),
      msaaSamples: msaaEl?.checked ? 4 : 1,
    };
    root.setCompositor(opts);
  };
  [shadowsEl, tonemapEl, fxaaEl, skyboxEl, skyboxRoughEl, msaaEl, exposureEl, bloomEl, envEl].forEach((el) =>
    el?.addEventListener("input", syncCompositor)
  );
  syncCompositor();

  // Instancing stress test buttons
  document.getElementById("btn-grid-100")?.addEventListener("click", () => {
    const spawned = sceneManager.spawnInstancedGrid(10, 0.72, 2);
    updateInspectorTree();
    if (statusMsg) statusMsg.textContent = `Spawned ${spawned} instanced cubes (batched).`;
  });

  document.getElementById("btn-grid-400")?.addEventListener("click", () => {
    const spawned = sceneManager.spawnInstancedGrid(20, 0.52, 1);
    updateInspectorTree();
    if (statusMsg) statusMsg.textContent = `Spawned ${spawned} instanced cubes (batched).`;
  });

  document.getElementById("btn-dotscene")?.addEventListener("click", () => {
    const count = sceneManager.loadOgreDotSceneXml(`
      <scene formatVersion="1.0">
        <nodes>
          <node name="DotSceneTower">
            <position x="-2.4" y="-0.6" z="-1.2" />
            <scale x="0.8" y="1.8" z="0.8" />
            <entity name="TowerBase" meshFile="cube.mesh" materialName="Demo/WarmCopper" />
            <node name="DotSceneCrown">
              <position x="0" y="0.62" z="0" />
              <scale x="1.25" y="0.35" z="1.25" />
              <entity name="TowerCrown" meshFile="cube.mesh" materialName="Demo/AnodizedCobalt" />
            </node>
          </node>
        </nodes>
      </scene>
    `);
    updateInspectorTree();
    if (statusMsg) statusMsg.textContent = `Loaded OGRE DotScene (${count} nodes).`;
  });

  let particlesActive = false;
  document.getElementById("btn-particles")?.addEventListener("click", () => {
    const count = sceneManager.loadOgreParticleScript(
      `particle_system Playground/Fountain {
        quota 96
        particle_width 0.14
        emitter Point {
          angle 25
          emission_rate 32
          time_to_live 2.0
          velocity 3.2
          direction 0 1 0
        }
        affector LinearForce {
          force_vector 0 -3.5 0
        }
      }`,
      0,
      1.1,
      0,
      parsedCount >= 2 ? 2 : 0
    );
    particlesActive = true;
    if (statusMsg) statusMsg.textContent = `Spawned ${count} OGRE .particle emitter (instanced).`;
  });

  let activeClip = 0;
  const animBtn = document.getElementById("btn-anim-blend");
  animBtn?.addEventListener("click", () => {
    activeClip = activeClip === 0 ? 1 : 0;
    sceneManager.playAnimation(activeClip, 0.4);
    const clipName = activeClip === 0 ? "Wave" : "Twist";
    const nextName = activeClip === 0 ? "Twist" : "Wave";
    animBtn.textContent = `Blend Anim (${nextName})`;
    if (statusMsg) statusMsg.textContent = `Cross-fading GPU skeleton to ${clipName}.`;
  });

  // Click-to-pick 3D world raycasting (ignores drags > 5px)
  let downPos: [number, number] | null = null;
  activeCanvas.addEventListener("pointerdown", (e) => {
    downPos = [e.clientX, e.clientY];
  });
  activeCanvas.addEventListener("pointerup", (e) => {
    if (!downPos) return;
    const dist = Math.hypot(e.clientX - downPos[0], e.clientY - downPos[1]);
    downPos = null;
    if (dist > 5) return;
    const rect = activeCanvas.getBoundingClientRect();
    const nx = (e.clientX - rect.left) / Math.max(rect.width, 1);
    const ny = (e.clientY - rect.top) / Math.max(rect.height, 1);
    const hit = sceneManager.pickEntityAtScreen(nx, ny);
    if (statusMsg) {
      statusMsg.textContent = hit
        ? `Picked ${hit.name} (${hit.distance.toFixed(2)} m)`
        : "Raycast miss (background).";
    }
  });

  document.getElementById("btn-reset-cam")?.addEventListener("click", () => {
    orbit.reset(0.55, 0.42, 6.2);
  });

  // Live OGRE .material editor
  const matEditor = document.getElementById("ogre-mat-editor") as HTMLTextAreaElement | null;
  document.getElementById("btn-apply-mat")?.addEventListener("click", () => {
    if (!matEditor) return;
    try {
      const added = sceneManager.loadOgreMaterialScript(matEditor.value);
      if (added > 0) {
        const latestId = sceneManager.getMaterialCount() - 1;
        sceneManager.setEntityMaterial(heroEntity.handle, latestId);
        if (statusMsg) statusMsg.textContent = `Applied OGRE .material (ID #${latestId}).`;
      }
    } catch (e) {
      if (statusMsg) statusMsg.textContent = `Parse error: ${String(e)}`;
    }
  });

  // glTF / GLB / Radiance .hdr file picker (enforces 64 MiB upload budget before buffer copy)
  const glbInput = document.getElementById("file-glb") as HTMLInputElement | null;
  glbInput?.addEventListener("change", async () => {
    const file = glbInput.files?.[0];
    if (!file) return;
    if (file.size > MAX_UPLOAD_BYTES) {
      if (statusMsg) {
        statusMsg.textContent = `Asset rejected: ${file.name} exceeds 64 MiB upload limit.`;
      }
      return;
    }
    try {
      const bytes = new Uint8Array(await file.arrayBuffer());
      if (file.name.toLowerCase().endsWith(".hdr")) {
        root.loadHdrEnvironment(bytes);
        if (statusMsg) statusMsg.textContent = `Uploaded custom HDRI (${file.name}).`;
      } else {
        const texWarnings: number[] = [];
        const meshCount = await sceneManager.loadGltfWithTextures(bytes, undefined, {
          onTextureError: (texId) => texWarnings.push(texId),
        });
        updateInspectorTree();
        if (statusMsg) {
          statusMsg.textContent =
            texWarnings.length > 0
              ? `Loaded ${file.name} (${meshCount} meshes; failed textures: ${texWarnings.join(", ")}).`
              : `Loaded ${file.name} (${meshCount} meshes + textures).`;
        }
      }
    } catch (e) {
      if (statusMsg) statusMsg.textContent = `Asset load error: ${String(e)}`;
    }
  });

  window.addEventListener("resize", () => {
    syncCanvasBackingSize();
    root.resize(activeCanvas.width, activeCanvas.height);
  });

  let elapsed = 0;
  let smoothedFps = 60;
  root.startRenderingLoop((stats, dt) => {
    elapsed += dt;
    pivotNode.setRotationEuler(0.18, elapsed * 0.65, 0);
    satelliteCube.setRotationEuler(elapsed * 1.4, elapsed * 1.1, 0);
    sceneManager.stepAnimation(dt);
    if (particlesActive) {
      sceneManager.stepParticles(dt);
    }

    if (hudMetrics) {
      const instantFps = dt > 0.0001 ? 1 / dt : 60;
      smoothedFps = smoothedFps * 0.9 + instantFps * 0.1;
      const res = root.getResourceStats();
      const timings = gpuProfilingActive ? root.getGpuTimings() : null;
      const isCompact = window.innerWidth <= 768;
      const lines = isCompact
        ? [`${stats.backend.toUpperCase()} | ${Math.round(smoothedFps)} FPS | DC ${stats.queuedDrawCalls} | MSAA ${res.activeMsaaSamples}x`]
        : [
            `Mode:       ${modeLabel}`,
            `Backend:    ${stats.backend} (MSAA ${res.activeMsaaSamples}x)`,
            `FPS:        ${Math.round(smoothedFps)}`,
            `Draw Calls: ${stats.queuedDrawCalls} (instanced)`,
            `Instances:  ${stats.instanceCount}`,
            `Culled:     ${stats.culledEntities}`,
            `Nodes:      ${stats.activeNodes}`,
            `Assets:     ${(res.residentAssetBytes / 1024).toFixed(1)} KB`,
            `Frame:      ${stats.frameIndex}`,
          ];
      if (timings) {
        lines.push(
          `GPU Pass:   Shad ${timings.shadowMs.toFixed(2)} | Scene ${timings.sceneMs.toFixed(2)} | Post ${timings.postMs.toFixed(2)} ms`
        );
      }
      hudMetrics.textContent = lines.join("\n");
    }
  });
}

void bootstrap();
