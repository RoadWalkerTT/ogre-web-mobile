import assert from "node:assert/strict";
import { existsSync, readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { describe, it } from "node:test";
import { fileURLToPath, pathToFileURL } from "node:url";
import { OgreRoot } from "./engine.js";
import type { WasmEngineBridge } from "./types.js";

const currentDir = dirname(fileURLToPath(import.meta.url));
const wasmDir = resolve(currentDir, "../wasm-webgpu");
const wasmBinaryPath = resolve(wasmDir, "ogre_wasm_bg.wasm");
const wasmJsPath = resolve(wasmDir, "ogre_wasm.js");

interface NodeWasmExports {
  initSync: (opts: { module: BufferSource }) => unknown;
  WasmOgreEngine: new (sceneName: string, width: number, height: number) => WasmEngineBridge;
}

describe("@ogre-wm/sdk real compiled WASM runtime integration", () => {
  it("loads ogre_wasm_bg.wasm, runs DOD instancing, and parses OGRE assets in Rust", async (t) => {
    if (!existsSync(wasmBinaryPath) || !existsSync(wasmJsPath)) {
      t.skip("WASM artifact not built yet; run ./scripts/build-wasm.sh");
      return;
    }

    const wasmBytes = readFileSync(wasmBinaryPath);
    const mod = (await import(pathToFileURL(wasmJsPath).href)) as unknown as NodeWasmExports;
    mod.initSync({ module: wasmBytes });

    const wasmEngine = new mod.WasmOgreEngine("RealWasmScene", 1280, 720);
    const root = new OgreRoot({ wasmEngine });
    assert.equal(root.backend, "headless");

    const sm = root.getSceneManager();
    const matAdded = sm.loadOgreMaterialScript(`
      material Runtime/Alloy {
        technique {
          pass {
            diffuse 0.2 0.8 0.6 1.0
            specular 1.0 1.0 1.0 96.0
            texture_unit {
              texture checker.png
            }
          }
        }
      }
    `);
    assert.equal(matAdded, 1);

    const meshAdded = sm.loadOgreMeshXml(`
      <mesh><submeshes><submesh material="Runtime/Alloy">
        <faces count="1"><face v1="0" v2="1" v3="2" /></faces>
        <geometry vertexcount="3"><vertexbuffer>
          <vertex><position x="0" y="1" z="0" /><normal x="0" y="0" z="1" /><texcoord u="0.5" v="0" /></vertex>
          <vertex><position x="-1" y="-1" z="0" /><normal x="0" y="0" z="1" /><texcoord u="0" v="1" /></vertex>
          <vertex><position x="1" y="-1" z="0" /><normal x="0" y="0" z="1" /><texcoord u="1" v="1" /></vertex>
        </vertexbuffer></geometry>
      </submesh></submeshes></mesh>
    `);
    assert.equal(meshAdded, 1);

    const dotNodes = sm.loadOgreDotSceneXml(`
      <scene formatVersion="1.0"><nodes>
        <node name="DotRoot"><position x="0" y="0" z="0" />
          <entity name="DotEnt" meshFile="cube.mesh" materialName="Runtime/Alloy" />
        </node>
      </nodes></scene>
    `);
    assert.equal(dotNodes, 1);

    // Spawn 100 instanced cubes sharing material #1 -> batched into 1 draw call with DotEnt!
    const spawned = sm.spawnInstancedGrid(10, 0.7, 1);
    assert.equal(spawned, 100);

    const stats = root.renderOneFrame();
    assert.equal(stats.activeNodes, 102); // Root + DotRoot + 100 grid cubes
    assert.equal(stats.queuedDrawCalls, 1);
    assert.ok(stats.instanceCount > 0 && stats.instanceCount <= 101);

    // Phase 2 + v0.6.0: Multi-skeleton GPU skinning (independent slots), animation cross-fade, raycast
    const beamNode1 = sm.spawnSkinnedBeam(-1.5, -1.0, 0, 1);
    const beamNode2 = sm.spawnSkinnedBeam(1.5, -1.0, 0, 1);
    assert.ok(beamNode1.handle > 0n && beamNode2.handle > 0n);
    assert.equal(sm.playAnimation(1, 0.25), true);
    assert.equal(sm.stepAnimation(0.016), 6); // 2 independent 3-joint skeletons

    const hit = sm.pickEntityAtScreen(0.5, 0.5);
    assert.ok(hit !== null, "expected screen-center raycast to hit an entity in WASM");
    assert.ok(hit.distance > 0);
    assert.equal(sm.setEntityCastShadows(hit.entityHandle, false), true);

    // Phase 3 (v0.5.0): OGRE .compositor, .particle, .skeleton.xml, physics, and debug draw
    const compName = sm.loadOgreCompositorScript(`
      compositor NightCinematic {
        technique {
          shadows on
          exposure 1.3
          bloom_intensity 0.35
          environment night
        }
      }
    `);
    assert.equal(compName, "NightCinematic");

    const emitters = sm.loadOgreParticleScript(
      `particle_system Sparks {
        quota 32
        emitter Point {
          emission_rate 40
          time_to_live 1.0
          velocity 2.5
        }
      }`,
      0,
      0,
      0,
      1
    );
    assert.equal(emitters, 1);
    assert.ok(sm.stepParticles(0.1) >= 4);

    root.setDebugDraw({ wireframeAabb: true, lightGizmos: true });
    assert.equal(sm.gcUnusedGpuResources(), 0);
  });
});
