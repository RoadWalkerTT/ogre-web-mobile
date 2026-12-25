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
  it("applies a transform batch atomically across node generations", async (t) => {
    if (!existsSync(wasmBinaryPath) || !existsSync(wasmJsPath)) {
      t.skip("Build the WASM package first");
      return;
    }
    const mod = (await import(pathToFileURL(wasmJsPath).href)) as unknown as NodeWasmExports;
    mod.initSync({ module: readFileSync(wasmBinaryPath) });
    const root = new OgreRoot({ wasmEngine: new mod.WasmOgreEngine("Batch", 1280, 720) });
    try {
      const sm = root.getSceneManager();
      const scene = sm.getRootSceneNode();
      const cube = scene.createChildSceneNode("Moving");
      cube.attachNewEntity("Moving cube");
      const stale = scene.createChildSceneNode("Stale");
      assert.equal(sm.destroyNodeSubtree(stale.handle), 1);
      const fresh = scene.createChildSceneNode("Fresh");
      assert.notEqual(fresh.handle, stale.handle);

      const handles = new BigUint64Array([cube.handle, stale.handle]);
      const rows = new Float32Array([
        500, 0, 0, 0, 0, 0, 1, 1, 1, 1,
        0, 0, 0, 0, 0, 0, 1, 1, 1, 1,
      ]);
      assert.throws(() => sm.setNodeTransforms(handles, rows), /invalid or expired/);
      assert.equal(root.renderOneFrame().instanceCount, 1);
      handles[1] = fresh.handle;
      sm.setNodeTransforms(handles, rows);
      assert.equal(root.renderOneFrame().instanceCount, 0);
    } finally {
      root.dispose();
    }
  });

  it("preserves shifted edge picks on resize and rejects invalid camera and light updates", async (t) => {
    if (!existsSync(wasmBinaryPath) || !existsSync(wasmJsPath)) {
      t.skip("Build the WASM package first");
      return;
    }
    const mod = (await import(pathToFileURL(wasmJsPath).href)) as unknown as NodeWasmExports;
    mod.initSync({ module: readFileSync(wasmBinaryPath) });
    const root = new OgreRoot({ wasmEngine: new mod.WasmOgreEngine("Camera", 1280, 720) });
    try {
      const sm = root.getSceneManager();
      const target = sm.getRootSceneNode().createChildSceneNode("Edge").setScale(0.1, 0.1, 0.1);
      target.attachNewEntity("EdgeCube");
      const lens = { fovYRadians: Math.PI / 2, near: 0.01, far: 5.5, shiftX: -0.3, shiftY: 0.2 };
      root.setCameraPosition(0, 0, 0).setCameraTarget(0, 0, -1).setCameraPerspective(lens);
      assert.throws(() => root.setCameraPerspective({ ...lens, near: 10 }), RangeError);
      for (const [w, h] of [[1280, 720], [720, 1280]] as const) {
        root.resize(w, h);
        target.setPosition(6.3 * w / h, 3.3, -5);
        assert.equal(root.renderOneFrame().instanceCount, 1);
        assert.equal(sm.pickEntityAtScreen(0.98, 0.07)?.name, "EdgeCube");
      }
      root.setCameraPerspective({ ...lens, far: 4 });
      assert.equal(root.renderOneFrame().instanceCount, 0);
      assert.equal(sm.pickEntityAtScreen(0.98, 0.07), null);
      root.setAmbientLight(0.1, 0.1, 0.2)
        .setLights([{ type: "point", position: [1, 2, 3], range: 4, intensity: 2, color: [1, 1, 1] }])
        .setLights([{ type: "directional", direction: [0, -1, 0], intensity: 1, color: [1, 1, 1] }]);
      assert.throws(() => root.setAmbientLight(NaN, 1, 1), RangeError);
      assert.throws(() => root.setLights([
        { type: "directional", direction: [0, 0, 0], intensity: 1, color: [1, 1, 1] },
      ]), RangeError);
      root.setLights([]);
    } finally {
      root.dispose();
    }
  });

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

    // Phase 3 (v0.5.0 + v0.7.0): Unified brace-aware OGRE lexer (single-line & multi-line)
    const compName = sm.loadOgreCompositorScript(
      "compositor NightCinematic { technique { shadows on exposure 1.3 bloom_intensity 0.35 environment night } }"
    );
    assert.equal(compName, "NightCinematic");

    const emitters = sm.loadOgreParticleScript(
      "particle_system Sparks { quota 32 emitter Point { emission_rate 40 time_to_live 1.0 velocity 2.5 } }",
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

  it("enforces HDR budget with zero WASM memory growth, preserves child-before-parent glTF, isolates parallel texture batches, and picks pipe entity names in real WASM", async (t) => {
    if (!existsSync(wasmBinaryPath) || !existsSync(wasmJsPath)) {
      t.skip("WASM artifact not built yet; run ./scripts/build-wasm.sh");
      return;
    }

    const wasmBytes = readFileSync(wasmBinaryPath);
    const mod = (await import(pathToFileURL(wasmJsPath).href)) as unknown as {
      initSync: (opts: { module: BufferSource }) => { memory?: WebAssembly.Memory };
      WasmOgreEngine: new (sceneName: string, width: number, height: number) => WasmEngineBridge;
    };
    const instance = mod.initSync({ module: wasmBytes });
    const wasmEngine = new mod.WasmOgreEngine("HardeningWasmScene", 1280, 720);
    const root = new OgreRoot({ wasmEngine });
    const sm = root.getSceneManager();

    // 1) P1-1: Truncated 51-byte 2048x1024 HDR header must fail with zero WASM linear memory growth.
    const memBefore = instance.memory?.buffer.byteLength ?? 0;
    const truncatedHdr = new TextEncoder().encode(
      "#?RADIANCE\nFORMAT=32-bit_rle_rgbe\n\n-Y 1024 +X 2048\n"
    );
    assert.throws(() => root.loadHdrEnvironment(truncatedHdr));
    const memAfter = instance.memory?.buffer.byteLength ?? 0;
    assert.equal(
      memAfter - memBefore,
      0,
      `expected 0 bytes WASM memory growth on truncated HDR, grew by ${memAfter - memBefore} bytes`
    );

    // 2) P1-2: Valid glTF storing Child at index 0 and Parent at index 1 (Parent.children = [0])
    const packGlb = (jsonObj: unknown, bin: Uint8Array): Uint8Array => {
      const jsonBytes = new TextEncoder().encode(JSON.stringify(jsonObj));
      const jsonPadLen = (jsonBytes.length + 3) & ~3;
      const binPadLen = (bin.length + 3) & ~3;
      const total = 12 + 8 + jsonPadLen + 8 + binPadLen;
      const out = new Uint8Array(total);
      const dv = new DataView(out.buffer);
      out.set([0x67, 0x6c, 0x54, 0x46], 0); // "glTF"
      dv.setUint32(4, 2, true);
      dv.setUint32(8, total, true);
      dv.setUint32(12, jsonPadLen, true);
      dv.setUint32(16, 0x4e4f534a, true);
      out.set(jsonBytes, 20);
      out.fill(0x20, 20 + jsonBytes.length, 20 + jsonPadLen);
      const binChunkOff = 20 + jsonPadLen;
      dv.setUint32(binChunkOff, binPadLen, true);
      dv.setUint32(binChunkOff + 4, 0x004e4942, true);
      out.set(bin, binChunkOff + 8);
      return out;
    };

    const triPos = new Float32Array([0, 0.5, 0, -0.5, -0.5, 0, 0.5, -0.5, 0]);
    const triBin = new Uint8Array(triPos.buffer.slice(0));
    const reorderedGlb = packGlb(
      {
        asset: { version: "2.0" },
        scene: 0,
        scenes: [{ nodes: [1] }],
        nodes: [
          { name: "Child", translation: [0, 2, 0], mesh: 0 },
          { name: "Parent", translation: [10, 0, 0], children: [0] },
        ],
        meshes: [{ primitives: [{ attributes: { POSITION: 0 } }] }],
        buffers: [{ byteLength: triBin.length }],
        bufferViews: [{ buffer: 0, byteOffset: 0, byteLength: triBin.length }],
        accessors: [
          {
            bufferView: 0,
            componentType: 5126,
            count: 3,
            type: "VEC3",
            min: [-0.5, -0.5, 0],
            max: [0.5, 0.5, 0],
          },
        ],
      },
      triBin
    );
    assert.equal(sm.loadGltf(reorderedGlb), 1);
    const tree = sm.getSceneTreeText(20);
    const parentLine = tree.split("\n").find((l) => l.includes("Parent"));
    const childLine = tree.split("\n").find((l) => l.includes("Child"));
    assert.ok(parentLine && childLine, `missing Parent/Child in scene tree:\n${tree}`);
    assert.ok(
      childLine.indexOf("Child") > parentLine.indexOf("Parent"),
      `expected Child nested under Parent, got:\n${tree}`
    );

    // 3) P2-3: Entity names containing `|` and Unicode must ray-pick cleanly in real WASM.
    const pipeNode = sm.getRootSceneNode().createChildSceneNode("PipeHost");
    pipeNode.attachNewEntity('Door|Left"A"|門', 0, 0);
    root.renderOneFrame();
    const pipeHit = sm.pickEntityAtScreen(0.5, 0.5);
    assert.ok(pipeHit !== null, "expected ray pick hit on pipe-named entity");
    assert.equal(pipeHit.name, 'Door|Left"A"|門');
    assert.equal(typeof pipeHit.entityHandle, "bigint");

    // 4) P1-3: Parallel loadGltfWithTextures must isolate pending embedded images across awaits.
    const makeValidPngHeader = (w: number, h: number, tagByte: number): Uint8Array => {
      const buf = new Uint8Array(25);
      buf.set([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a], 0);
      buf.set([0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52], 8);
      const dv = new DataView(buf.buffer);
      dv.setUint32(16, w, false);
      dv.setUint32(20, h, false);
      buf[24] = tagByte;
      return buf;
    };
    const makeTexturedGlb = (tagByte: number): Uint8Array => {
      const imgBytes = makeValidPngHeader(1, 1, tagByte);
      const combined = new Uint8Array(triBin.length + imgBytes.length);
      combined.set(triBin, 0);
      combined.set(imgBytes, triBin.length);
      return packGlb(
        {
          asset: { version: "2.0" },
          scene: 0,
          scenes: [{ nodes: [0] }],
          nodes: [{ name: `TexNode_${tagByte}`, mesh: 0 }],
          images: [{ mimeType: "image/png", bufferView: 1 }],
          textures: [{ source: 0 }],
          materials: [{ pbrMetallicRoughness: { baseColorTexture: { index: 0 } } }],
          meshes: [{ primitives: [{ attributes: { POSITION: 0 }, material: 0 }] }],
          buffers: [{ byteLength: combined.length }],
          bufferViews: [
            { buffer: 0, byteOffset: 0, byteLength: triBin.length },
            { buffer: 0, byteOffset: triBin.length, byteLength: imgBytes.length },
          ],
          accessors: [
            {
              bufferView: 0,
              componentType: 5126,
              count: 3,
              type: "VEC3",
              min: [-0.5, -0.5, 0],
              max: [0.5, 0.5, 0],
            },
          ],
        },
        combined
      );
    };

    const uploadedTexIds: number[] = [];
    assert.ok(wasmEngine.replace_gltf_import_texture_rgba, "compiled WASM must include import ownership guard");
    const origReplace = wasmEngine.replace_gltf_import_texture_rgba.bind(wasmEngine);
    wasmEngine.replace_gltf_import_texture_rgba = (importId, id, w, h, rgba, srgb) => {
      uploadedTexIds.push(id);
      origReplace(importId, id, w, h, rgba, srgb);
    };

    const origCreateBitmap = (globalThis as Record<string, unknown>).createImageBitmap;
    const origOffscreen = (globalThis as Record<string, unknown>).OffscreenCanvas;
    try {
      (globalThis as Record<string, unknown>).createImageBitmap = async () => {
        await new Promise((r) => setTimeout(r, 10));
        return { width: 1, height: 1, close: () => {} };
      };
      (globalThis as Record<string, unknown>).OffscreenCanvas = class FakeOffscreenCanvas {
        width: number;
        height: number;
        constructor(w: number, h: number) {
          this.width = w;
          this.height = h;
        }
        getContext() {
          return {
            drawImage: () => {},
            getImageData: () => ({ data: new Uint8ClampedArray([255, 128, 64, 255]) }),
          };
        }
      };

      await Promise.all([
        sm.loadGltfWithTextures(makeTexturedGlb(0xaa)),
        sm.loadGltfWithTextures(makeTexturedGlb(0xbb)),
      ]);
      assert.equal(uploadedTexIds.length, 2, `expected 2 uploaded textures, got ${uploadedTexIds}`);
      assert.notEqual(
        uploadedTexIds[0],
        uploadedTexIds[1],
        `parallel glTF loads collided on duplicate texture IDs: ${uploadedTexIds}`
      );

      // Verify decode error reporting & automatic subtree rollback on strictTextures failure
      // so caller retries do not duplicate scene geometry while keeping prior nodes intact.
      const nodesBeforeStrictFail = sm.getActiveNodeCount();
      (globalThis as Record<string, unknown>).createImageBitmap = async () => {
        throw new Error("corrupt PNG decode");
      };
      const reported: number[] = [];
      await assert.rejects(
        () =>
          sm.loadGltfWithTextures(makeTexturedGlb(0xcc), undefined, {
            strictTextures: true,
            onTextureError: (id) => reported.push(id),
          }),
        /Failed to decode embedded glTF textures/
      );
      assert.equal(reported.length, 1);
      assert.equal(
        sm.getActiveNodeCount(),
        nodesBeforeStrictFail,
        "strictTextures failure must roll back newly spawned glTF nodes"
      );

      // Retrying with a working decoder must add exactly 1 node (zero duplicates from failed attempt).
      (globalThis as Record<string, unknown>).createImageBitmap = async () => ({
        width: 1,
        height: 1,
        close: () => {},
      });
      await sm.loadGltfWithTextures(makeTexturedGlb(0xcd), undefined, {
        strictTextures: true,
      });
      assert.equal(sm.getActiveNodeCount(), nodesBeforeStrictFail + 1);

      // Verify dispose mid-decode aborts explicitly (rejects cancellation) without touching freed WASM bridge.
      let releaseBitmap!: () => void;
      (globalThis as Record<string, unknown>).createImageBitmap = () =>
        new Promise((resolve) => {
          releaseBitmap = () => resolve({ width: 1, height: 1, close: () => {} });
        });
      const countBeforeDispose = uploadedTexIds.length;
      const inFlight = sm.loadGltfWithTextures(makeTexturedGlb(0xdd));
      root.dispose();
      releaseBitmap();
      await assert.rejects(() => inFlight, /disposed/);
      assert.equal(uploadedTexIds.length, countBeforeDispose);
    } finally {
      if (origCreateBitmap === undefined) {
        delete (globalThis as Record<string, unknown>).createImageBitmap;
      } else {
        (globalThis as Record<string, unknown>).createImageBitmap = origCreateBitmap;
      }
      if (origOffscreen === undefined) {
        delete (globalThis as Record<string, unknown>).OffscreenCanvas;
      } else {
        (globalThis as Record<string, unknown>).OffscreenCanvas = origOffscreen;
      }
    }
  });

  it("imports 8,192-deep valid glTF iteratively, rejects oversized sparse accessor before allocation, rejects strictTextures without decoder, and aligns disjoint multi-skin clips in real WASM", async (t) => {
    if (!existsSync(wasmBinaryPath) || !existsSync(wasmJsPath)) {
      t.skip("WASM artifact not built yet; run ./scripts/build-wasm.sh");
      return;
    }

    const wasmBytes = readFileSync(wasmBinaryPath);
    const mod = (await import(pathToFileURL(wasmJsPath).href)) as unknown as {
      initSync: (opts: { module: BufferSource }) => { memory?: WebAssembly.Memory };
      WasmOgreEngine: new (sceneName: string, width: number, height: number) => WasmEngineBridge;
    };
    const instance = mod.initSync({ module: wasmBytes });

    const packGlb = (jsonObj: unknown, bin: Uint8Array): Uint8Array => {
      const jsonBytes = new TextEncoder().encode(JSON.stringify(jsonObj));
      const jsonPadLen = (jsonBytes.length + 3) & ~3;
      const binPadLen = (bin.length + 3) & ~3;
      const total = 12 + 8 + jsonPadLen + 8 + binPadLen;
      const out = new Uint8Array(total);
      const dv = new DataView(out.buffer);
      out.set([0x67, 0x6c, 0x54, 0x46], 0);
      dv.setUint32(4, 2, true);
      dv.setUint32(8, total, true);
      dv.setUint32(12, jsonPadLen, true);
      dv.setUint32(16, 0x4e4f534a, true);
      out.set(jsonBytes, 20);
      out.fill(0x20, 20 + jsonBytes.length, 20 + jsonPadLen);
      const binChunkOff = 20 + jsonPadLen;
      dv.setUint32(binChunkOff, binPadLen, true);
      dv.setUint32(binChunkOff + 4, 0x004e4942, true);
      out.set(bin, binChunkOff + 8);
      return out;
    };

    // 1) P1-2: Oversized sparse accessor (2,000,001 vertices in <600 B GLB) must reject preflight
    // with zero/negligible WASM linear memory growth (never ~23 MiB).
    const sparseEngine = new mod.WasmOgreEngine("SparseBudgetScene", 640, 360);
    const sparseRoot = new OgreRoot({ wasmEngine: sparseEngine });
    const sparseSm = sparseRoot.getSceneManager();

    const sparseBin = new Uint8Array(16);
    const sparseGlb = packGlb(
      {
        asset: { version: "2.0" },
        scene: 0,
        scenes: [{ nodes: [0] }],
        nodes: [{ name: "SparseBomb", mesh: 0 }],
        meshes: [{ primitives: [{ attributes: { POSITION: 0 } }] }],
        buffers: [{ byteLength: 16 }],
        bufferViews: [
          { buffer: 0, byteOffset: 0, byteLength: 4 },
          { buffer: 0, byteOffset: 4, byteLength: 12 },
        ],
        accessors: [
          {
            componentType: 5126,
            count: 2_000_001,
            type: "VEC3",
            min: [0, 0, 0],
            max: [0, 0, 0],
            sparse: {
              count: 1,
              indices: { bufferView: 0, componentType: 5125 },
              values: { bufferView: 1 },
            },
          },
        ],
      },
      sparseBin
    );

    const memBefore = instance.memory?.buffer.byteLength ?? 0;
    assert.throws(() => sparseSm.loadGltf(sparseGlb), /exceeds import budget/);
    const memAfter = instance.memory?.buffer.byteLength ?? 0;
    assert.ok(
      memAfter - memBefore <= 65_536,
      `expected negligible WASM memory growth on rejected sparse accessor, grew by ${memAfter - memBefore} bytes`
    );

    // 2) P1-1: 8,192-deep valid chain must import AND render in real WASM without stack overflow.
    const depth = 8_192;
    const chainNodes = Array.from({ length: depth }, (_, i) =>
      i + 1 < depth ? { name: `D${i}`, children: [i + 1] } : { name: `D${i}` }
    );
    const deepGlb = packGlb(
      {
        asset: { version: "2.0" },
        scene: 0,
        scenes: [{ nodes: [0] }],
        nodes: chainNodes,
      },
      new Uint8Array(0)
    );
    assert.equal(sparseSm.loadGltf(deepGlb), 0);
    const stats = sparseRoot.renderOneFrame();
    assert.equal(stats.activeNodes, depth + 1);
    const summary = sparseSm.getSceneTreeText(12);
    assert.ok(summary.includes("D0"));
    sparseRoot.dispose();

    // 3) P2-2: Embedded PNG + strictTextures: true in Node (no createImageBitmap) MUST reject.
    const triPos = new Float32Array([0, 0.5, 0, -0.5, -0.5, 0, 0.5, -0.5, 0]);
    const triBin = new Uint8Array(triPos.buffer.slice(0));
    const pngBytes = new Uint8Array([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]);
    const texCombined = new Uint8Array(triBin.length + pngBytes.length);
    texCombined.set(triBin, 0);
    texCombined.set(pngBytes, triBin.length);
    const texGlb = packGlb(
      {
        asset: { version: "2.0" },
        scene: 0,
        scenes: [{ nodes: [0] }],
        nodes: [{ name: "StrictPngNode", mesh: 0 }],
        images: [{ mimeType: "image/png", bufferView: 1 }],
        textures: [{ source: 0 }],
        materials: [{ pbrMetallicRoughness: { baseColorTexture: { index: 0 } } }],
        meshes: [{ primitives: [{ attributes: { POSITION: 0 }, material: 0 }] }],
        buffers: [{ byteLength: texCombined.length }],
        bufferViews: [
          { buffer: 0, byteOffset: 0, byteLength: triBin.length },
          { buffer: 0, byteOffset: triBin.length, byteLength: pngBytes.length },
        ],
        accessors: [
          {
            bufferView: 0,
            componentType: 5126,
            count: 3,
            type: "VEC3",
            min: [-0.5, -0.5, 0],
            max: [0.5, 0.5, 0],
          },
        ],
      },
      texCombined
    );
    const strictEngine = new mod.WasmOgreEngine("StrictWasmScene", 640, 360);
    const strictRoot = new OgreRoot({ wasmEngine: strictEngine });
    const strictSm = strictRoot.getSceneManager();
    const reportedIds: number[] = [];
    await assert.rejects(
      () =>
        strictSm.loadGltfWithTextures(texGlb, undefined, {
          strictTextures: true,
          onTextureError: (id) => reportedIds.push(id),
        }),
      /unavailable/
    );
    assert.equal(reportedIds.length, 1);

    // 4) S2-2: Multi-skin disjoint clips keep 1-to-1 slot indices & support per-skeleton playback.
    const times = new Float32Array([0.0, 1.0]);
    const tA = new Float32Array([0, 0, 0, 5, 0, 0]);
    const tB = new Float32Array([0, 0, 0, 0, 8, 0]);
    const skinBin = new Uint8Array(triBin.length + 8 + 24 + 24);
    skinBin.set(triBin, 0);
    skinBin.set(new Uint8Array(times.buffer), 36);
    skinBin.set(new Uint8Array(tA.buffer), 44);
    skinBin.set(new Uint8Array(tB.buffer), 68);
    const multiSkinGlb = packGlb(
      {
        asset: { version: "2.0" },
        scene: 0,
        scenes: [{ nodes: [0, 1, 2, 3] }],
        nodes: [
          { name: "Skin0J0" },
          { name: "Skin1J0" },
          { name: "Mesh0", mesh: 0, skin: 0 },
          { name: "Mesh1", mesh: 0, skin: 1 },
        ],
        skins: [
          { name: "S0", joints: [0] },
          { name: "S1", joints: [1] },
        ],
        animations: [
          {
            name: "OnlySkin0",
            samplers: [{ input: 1, output: 2, interpolation: "LINEAR" }],
            channels: [{ sampler: 0, target: { node: 0, path: "translation" } }],
          },
          {
            name: "OnlySkin1",
            samplers: [{ input: 1, output: 3, interpolation: "LINEAR" }],
            channels: [{ sampler: 0, target: { node: 1, path: "translation" } }],
          },
        ],
        meshes: [{ primitives: [{ attributes: { POSITION: 0 } }] }],
        buffers: [{ byteLength: skinBin.length }],
        bufferViews: [
          { buffer: 0, byteOffset: 0, byteLength: 36 },
          { buffer: 0, byteOffset: 36, byteLength: 8 },
          { buffer: 0, byteOffset: 44, byteLength: 24 },
          { buffer: 0, byteOffset: 68, byteLength: 24 },
        ],
        accessors: [
          {
            bufferView: 0,
            componentType: 5126,
            count: 3,
            type: "VEC3",
            min: [-0.5, -0.5, 0],
            max: [0.5, 0.5, 0],
          },
          { bufferView: 1, componentType: 5126, count: 2, type: "SCALAR", min: [0], max: [1] },
          { bufferView: 2, componentType: 5126, count: 2, type: "VEC3" },
          { bufferView: 3, componentType: 5126, count: 2, type: "VEC3" },
        ],
      },
      skinBin
    );
    assert.equal(strictSm.loadGltf(multiSkinGlb), 1);
    assert.equal(strictSm.getSkeletonCount(), 2);
    assert.equal(strictSm.playAnimation(0, 0), true);
    assert.equal(strictSm.playAnimation(1, 0), true);
    assert.equal(strictSm.playSkeletonAnimation(1, 0, 0), true);
    assert.equal(strictSm.playSkeletonAnimation(2, 1, 0), true);
    assert.equal(strictSm.playSkeletonAnimation(3, 0, 0), false);
    assert.equal(strictSm.stepAnimation(0.5), 2);
    // Two independently animated glTF skins. Seeking one must leave the other untouched.
    assert.equal(strictSm.seekAnimation(0.25), 2);
    const poseA = strictSm.getSkinMatrices(1);
    const other = strictSm.getSkinMatrices(2);
    assert.equal(poseA.length, 16);
    assert.equal(poseA[12], 1.25);
    assert.equal(other[13], 2);
    assert.equal(strictSm.seekAnimation(0.75, 1), 1);
    assert.equal(strictSm.getSkinMatrices(1)[12], 3.75);
    assert.deepEqual(strictSm.getSkinMatrices(2), other);
    assert.equal(strictSm.seekAnimation(0.25, 1), 1);
    assert.deepEqual(strictSm.getSkinMatrices(1), poseA);
    assert.equal(strictSm.seekAnimation(0.75, 3), 0);
    assert.throws(() => strictSm.seekAnimation(-1), RangeError);
    assert.throws(() => strictSm.seekAnimation(NaN), RangeError);
    assert.throws(() => strictSm.seekAnimation(1, 0), RangeError);
    assert.throws(() => strictSm.seekAnimation(1, 2 ** 32 + 1), RangeError);
    strictRoot.dispose();
  });

  it("verifies wasm-webgl bundle rejects oversized sparse accessor preflight and imports 8,192-deep glTF chain iteratively", async (t) => {
    const webglDir = resolve(currentDir, "../wasm-webgl");
    const webglBinaryPath = resolve(webglDir, "ogre_wasm_bg.wasm");
    const webglJsPath = resolve(webglDir, "ogre_wasm.js");
    if (!existsSync(webglBinaryPath) || !existsSync(webglJsPath)) {
      t.skip("WebGL WASM artifact not built yet; run ./scripts/build-wasm.sh");
      return;
    }

    const wasmBytes = readFileSync(webglBinaryPath);
    const mod = (await import(pathToFileURL(webglJsPath).href)) as unknown as {
      initSync: (opts: { module: BufferSource }) => { memory?: WebAssembly.Memory };
      WasmOgreEngine: new (sceneName: string, width: number, height: number) => WasmEngineBridge;
    };
    const instance = mod.initSync({ module: wasmBytes });
    const engine = new mod.WasmOgreEngine("WebGlBudgetScene", 640, 360);
    const root = new OgreRoot({ wasmEngine: engine });
    const sm = root.getSceneManager();

    const packGlb = (jsonObj: unknown, bin: Uint8Array): Uint8Array => {
      const jsonBytes = new TextEncoder().encode(JSON.stringify(jsonObj));
      const jsonPadLen = (jsonBytes.length + 3) & ~3;
      const binPadLen = (bin.length + 3) & ~3;
      const total = 12 + 8 + jsonPadLen + 8 + binPadLen;
      const out = new Uint8Array(total);
      const dv = new DataView(out.buffer);
      out.set([0x67, 0x6c, 0x54, 0x46], 0);
      dv.setUint32(4, 2, true);
      dv.setUint32(8, total, true);
      dv.setUint32(12, jsonPadLen, true);
      dv.setUint32(16, 0x4e4f534a, true);
      out.set(jsonBytes, 20);
      out.fill(0x20, 20 + jsonBytes.length, 20 + jsonPadLen);
      const binChunkOff = 20 + jsonPadLen;
      dv.setUint32(binChunkOff, binPadLen, true);
      dv.setUint32(binChunkOff + 4, 0x004e4942, true);
      out.set(bin, binChunkOff + 8);
      return out;
    };

    const sparseGlb = packGlb(
      {
        asset: { version: "2.0" },
        scene: 0,
        scenes: [{ nodes: [0] }],
        nodes: [{ name: "SparseBombWebGl", mesh: 0 }],
        meshes: [{ primitives: [{ attributes: { POSITION: 0 } }] }],
        buffers: [{ byteLength: 16 }],
        bufferViews: [
          { buffer: 0, byteOffset: 0, byteLength: 4 },
          { buffer: 0, byteOffset: 4, byteLength: 12 },
        ],
        accessors: [
          {
            componentType: 5126,
            count: 2_000_001,
            type: "VEC3",
            min: [0, 0, 0],
            max: [0, 0, 0],
            sparse: {
              count: 1,
              indices: { bufferView: 0, componentType: 5125 },
              values: { bufferView: 1 },
            },
          },
        ],
      },
      new Uint8Array(16)
    );
    const memBefore = instance.memory?.buffer.byteLength ?? 0;
    assert.throws(() => sm.loadGltf(sparseGlb), /exceeds import budget/);
    const memAfter = instance.memory?.buffer.byteLength ?? 0;
    assert.ok(
      memAfter - memBefore <= 65_536,
      `expected negligible wasm-webgl memory growth on rejected sparse accessor, grew by ${memAfter - memBefore} bytes`
    );

    const depth = 8_192;
    const deepGlb = packGlb(
      {
        asset: { version: "2.0" },
        scene: 0,
        scenes: [{ nodes: [0] }],
        nodes: Array.from({ length: depth }, (_, i) =>
          i + 1 < depth ? { name: `W${i}`, children: [i + 1] } : { name: `W${i}` }
        ),
      },
      new Uint8Array(0)
    );
    assert.equal(sm.loadGltf(deepGlb), 0);
    const stats = root.renderOneFrame();
    assert.equal(stats.activeNodes, depth + 1);
    root.dispose();
  });

  it("verifies sparse 256x256 multi-skin memory growth, 64-joint GPU limit, and engine residency cap on BOTH wasm-webgpu and wasm-webgl", async (t) => {
    const variants = [
      { label: "wasm-webgpu", dir: resolve(currentDir, "../wasm-webgpu") },
      { label: "wasm-webgl", dir: resolve(currentDir, "../wasm-webgl") },
    ];

    const packGlb = (jsonObj: unknown, bin: Uint8Array): Uint8Array => {
      const jsonBytes = new TextEncoder().encode(JSON.stringify(jsonObj));
      const jsonPadLen = (jsonBytes.length + 3) & ~3;
      const binPadLen = (bin.length + 3) & ~3;
      const total = 12 + 8 + jsonPadLen + 8 + binPadLen;
      const out = new Uint8Array(total);
      const dv = new DataView(out.buffer);
      out.set([0x67, 0x6c, 0x54, 0x46], 0);
      dv.setUint32(4, 2, true);
      dv.setUint32(8, total, true);
      dv.setUint32(12, jsonPadLen, true);
      dv.setUint32(16, 0x4e4f534a, true);
      out.set(jsonBytes, 20);
      out.fill(0x20, 20 + jsonBytes.length, 20 + jsonPadLen);
      const binChunkOff = 20 + jsonPadLen;
      dv.setUint32(binChunkOff, binPadLen, true);
      dv.setUint32(binChunkOff + 4, 0x004e4942, true);
      out.set(bin, binChunkOff + 8);
      return out;
    };

    // 1) 256 skins x 256 1-key animations (each targeting joint 0) -> sparse O(skins + clips) growth.
    const triPos = new Float32Array([0, 0.5, 0, -0.5, -0.5, 0, 0.5, -0.5, 0]);
    const times = new Float32Array([0.0]);
    const trans = new Float32Array([1, 0, 0]);
    const sparse256Bin = new Uint8Array(36 + 4 + 12);
    sparse256Bin.set(new Uint8Array(triPos.buffer), 0);
    sparse256Bin.set(new Uint8Array(times.buffer), 36);
    sparse256Bin.set(new Uint8Array(trans.buffer), 40);
    const n = 256;
    const sparse256Glb = packGlb(
      {
        asset: { version: "2.0" },
        scene: 0,
        scenes: [{ nodes: Array.from({ length: n }, (_, i) => i) }],
        nodes: Array.from({ length: n }, (_, i) => ({ name: `J${i}` })),
        skins: Array.from({ length: n }, (_, i) => ({ name: `S${i}`, joints: [i] })),
        animations: Array.from({ length: n }, (_, i) => ({
          name: `A${i}`,
          samplers: [{ input: 1, output: 2, interpolation: "LINEAR" }],
          channels: [{ sampler: 0, target: { node: 0, path: "translation" } }],
        })),
        buffers: [{ byteLength: sparse256Bin.length }],
        bufferViews: [
          { buffer: 0, byteOffset: 0, byteLength: 36 },
          { buffer: 0, byteOffset: 36, byteLength: 4 },
          { buffer: 0, byteOffset: 40, byteLength: 12 },
        ],
        accessors: [
          {
            bufferView: 0,
            componentType: 5126,
            count: 3,
            type: "VEC3",
            min: [-0.5, -0.5, 0],
            max: [0.5, 0.5, 0],
          },
          { bufferView: 1, componentType: 5126, count: 1, type: "SCALAR", min: [0], max: [0] },
          { bufferView: 2, componentType: 5126, count: 1, type: "VEC3" },
        ],
      },
      sparse256Bin
    );

    // 2) Skin joint limit fixtures: 64 joints (valid) vs 65 joints (rejected) vs OOB weighted joint.
    const makeSkinGlb = (jointCount: number, weightedJoint: number): Uint8Array => {
      const joints = new Uint16Array([weightedJoint, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
      const weights = new Float32Array([1, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0]);
      const bin = new Uint8Array(36 + 24 + 48);
      bin.set(new Uint8Array(triPos.buffer), 0);
      bin.set(new Uint8Array(joints.buffer), 36);
      bin.set(new Uint8Array(weights.buffer), 60);
      const nodes: Record<string, unknown>[] = Array.from({ length: jointCount }, (_, i) => ({
        name: `J${i}`,
      }));
      nodes.push({ name: "Mesh", mesh: 0, skin: 0 });
      return packGlb(
        {
          asset: { version: "2.0" },
          scene: 0,
          scenes: [{ nodes: Array.from({ length: jointCount + 1 }, (_, i) => i) }],
          nodes,
          skins: [{ name: "Rig", joints: Array.from({ length: jointCount }, (_, i) => i) }],
          meshes: [{ primitives: [{ attributes: { POSITION: 0, JOINTS_0: 1, WEIGHTS_0: 2 } }] }],
          buffers: [{ byteLength: bin.length }],
          bufferViews: [
            { buffer: 0, byteOffset: 0, byteLength: 36 },
            { buffer: 0, byteOffset: 36, byteLength: 24 },
            { buffer: 0, byteOffset: 60, byteLength: 48 },
          ],
          accessors: [
            {
              bufferView: 0,
              componentType: 5126,
              count: 3,
              type: "VEC3",
              min: [-0.5, -0.5, 0],
              max: [0.5, 0.5, 0],
            },
            { bufferView: 1, componentType: 5123, count: 3, type: "VEC4" },
            { bufferView: 2, componentType: 5126, count: 3, type: "VEC4" },
          ],
        },
        bin
      );
    };
    const glb64 = makeSkinGlb(64, 63);
    const glb65 = makeSkinGlb(65, 64);
    const glbOob = makeSkinGlb(2, 4);

    for (const v of variants) {
      const binPath = resolve(v.dir, "ogre_wasm_bg.wasm");
      const jsPath = resolve(v.dir, "ogre_wasm.js");
      if (!existsSync(binPath) || !existsSync(jsPath)) {
        t.skip(`${v.label} artifact not built yet`);
        return;
      }
      const mod = (await import(pathToFileURL(jsPath).href)) as unknown as {
        initSync: (opts: { module: BufferSource }) => { memory?: WebAssembly.Memory };
        WasmOgreEngine: new (sceneName: string, width: number, height: number) => WasmEngineBridge;
      };
      const inst = mod.initSync({ module: readFileSync(binPath) });

      const engine = new mod.WasmOgreEngine(`Sparse256_${v.label}`, 640, 360);
      const root = new OgreRoot({ wasmEngine: engine });
      const sm = root.getSceneManager();

      const memBefore = inst.memory?.buffer.byteLength ?? 0;
      assert.equal(sm.loadGltf(sparse256Glb), 0);
      const memAfter = inst.memory?.buffer.byteLength ?? 0;
      const growth = memAfter - memBefore;
      assert.ok(
        growth <= 1_048_576,
        `${v.label}: 256x256 sparse animations grew WASM memory by ${growth} bytes (expected <= 1 MiB, down from 3.34 MiB)`
      );
      assert.equal(sm.getSkeletonCount(), 256);
      assert.equal(sm.playSkeletonAnimation(1, 255, 0), true);
      assert.equal(sm.playSkeletonAnimation(256, 0, 0), true);
      assert.equal(sm.stepAnimation(0.016), 256);
      root.dispose();

      // Verify 64 vs 65 joints and OOB weighted joint index
      const skinEngine = new mod.WasmOgreEngine(`SkinCap_${v.label}`, 640, 360);
      const skinRoot = new OgreRoot({ wasmEngine: skinEngine });
      const skinSm = skinRoot.getSceneManager();
      assert.equal(skinSm.loadGltf(glb64), 1);
      assert.throws(() => skinSm.loadGltf(glb65), /GPU skin palette limit/);
      assert.throws(() => skinSm.loadGltf(glbOob), /out of bounds for skin/);

      // Verify engine-wide cumulative residency budget blocks repeated imports before scene mutation.
      const usedNow = skinSm.getResidentAssetBytes();
      assert.ok(usedNow > 0);
      skinSm.setResidentAssetBudgetBytes(usedNow + 64);
      const nodesBefore = skinSm.getActiveNodeCount();
      assert.throws(
        () => skinSm.loadGltf(glb64),
        /exceeds import budget|resident asset budget exceeded/
      );
      assert.equal(skinSm.getActiveNodeCount(), nodesBefore);
      skinRoot.dispose();
    }
  });

  it("reclaims skeletons, CPU pools, and exact residency bytes on rollback, ancestor deletion, 0-root imports, partial texture failure, and node-only caps on BOTH WASM bundles", async (t) => {
    const variants = [
      { label: "wasm-webgpu", dir: resolve(currentDir, "../wasm-webgpu") },
      { label: "wasm-webgl", dir: resolve(currentDir, "../wasm-webgl") },
    ];

    const packGlb = (jsonObj: unknown, bin: Uint8Array): Uint8Array => {
      const jsonBytes = new TextEncoder().encode(JSON.stringify(jsonObj));
      const jsonPadLen = (jsonBytes.length + 3) & ~3;
      const binPadLen = (bin.length + 3) & ~3;
      const total = 12 + 8 + jsonPadLen + 8 + binPadLen;
      const out = new Uint8Array(total);
      const dv = new DataView(out.buffer);
      out.set([0x67, 0x6c, 0x54, 0x46], 0);
      dv.setUint32(4, 2, true);
      dv.setUint32(8, total, true);
      dv.setUint32(12, jsonPadLen, true);
      dv.setUint32(16, 0x4e4f534a, true);
      out.set(jsonBytes, 20);
      out.fill(0x20, 20 + jsonBytes.length, 20 + jsonPadLen);
      const binChunkOff = 20 + jsonPadLen;
      dv.setUint32(binChunkOff, binPadLen, true);
      dv.setUint32(binChunkOff + 4, 0x004e4942, true);
      out.set(bin, binChunkOff + 8);
      return out;
    };

    const makePngHeader = (w: number, h: number, tag: number): Uint8Array => {
      const buf = new Uint8Array(25);
      buf.set([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a], 0);
      buf.set([0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52], 8);
      const dv = new DataView(buf.buffer);
      dv.setUint32(16, w, false);
      dv.setUint32(20, h, false);
      buf[24] = tag;
      return buf;
    };

    const triPos = new Float32Array([0, 0.5, 0, -0.5, -0.5, 0, 0.5, -0.5, 0]);
    const triBin = new Uint8Array(triPos.buffer.slice(0));
    const png1px = makePngHeader(1, 1, 0x11);

    // Fixture A: 1 root joint + 1 skin + 1 embedded 1px PNG (exact review repro fixture).
    const jointSkinPngGlb = packGlb(
      {
        asset: { version: "2.0" },
        scene: 0,
        scenes: [{ nodes: [0] }],
        nodes: [{ name: "RootJoint" }],
        skins: [{ name: "Skin0", joints: [0] }],
        images: [{ mimeType: "image/png", bufferView: 0 }],
        textures: [{ source: 0 }],
        materials: [{ pbrMetallicRoughness: { baseColorTexture: { index: 0 } } }],
        buffers: [{ byteLength: png1px.length }],
        bufferViews: [{ buffer: 0, byteOffset: 0, byteLength: png1px.length }],
      },
      png1px
    );

    // Fixture B: Node-only glTF with 100-char name (no geometry).
    const nodeOnly100Glb = packGlb(
      {
        asset: { version: "2.0" },
        scene: 0,
        scenes: [{ nodes: [0] }],
        nodes: [{ name: "X".repeat(100) }],
      },
      new Uint8Array(0)
    );

    // Fixture C: 0-root glTF containing a mesh + skin + embedded PNG (no scene root nodes!).
    const zeroRootBin = new Uint8Array(triBin.length + png1px.length);
    zeroRootBin.set(triBin, 0);
    zeroRootBin.set(png1px, triBin.length);
    const zeroRootGlb = packGlb(
      {
        asset: { version: "2.0" },
        scene: 0,
        scenes: [{ nodes: [] }],
        nodes: [{ name: "UnreferencedJoint" }],
        skins: [{ name: "ZeroRootSkin", joints: [0] }],
        images: [{ mimeType: "image/png", bufferView: 1 }],
        textures: [{ source: 0 }],
        materials: [{ pbrMetallicRoughness: { baseColorTexture: { index: 0 } } }],
        meshes: [{ primitives: [{ attributes: { POSITION: 0 }, material: 0 }] }],
        buffers: [{ byteLength: zeroRootBin.length }],
        bufferViews: [
          { buffer: 0, byteOffset: 0, byteLength: triBin.length },
          { buffer: 0, byteOffset: triBin.length, byteLength: png1px.length },
        ],
        accessors: [
          {
            bufferView: 0,
            componentType: 5126,
            count: 3,
            type: "VEC3",
            min: [-0.5, -0.5, 0],
            max: [0.5, 0.5, 0],
          },
        ],
      },
      zeroRootBin
    );

    // Fixture D: Neighbor glTF with mesh + 1-joint skin (no embedded textures, succeeds cleanly).
    const neighborGlb = packGlb(
      {
        asset: { version: "2.0" },
        scene: 0,
        scenes: [{ nodes: [0, 1] }],
        nodes: [{ name: "NeighborJoint" }, { name: "NeighborMesh", mesh: 0, skin: 0 }],
        skins: [{ name: "NeighborSkin", joints: [0] }],
        meshes: [{ primitives: [{ attributes: { POSITION: 0 } }] }],
        buffers: [{ byteLength: triBin.length }],
        bufferViews: [{ buffer: 0, byteOffset: 0, byteLength: triBin.length }],
        accessors: [
          {
            bufferView: 0,
            componentType: 5126,
            count: 3,
            type: "VEC3",
            min: [-0.5, -0.5, 0],
            max: [0.5, 0.5, 0],
          },
        ],
      },
      triBin
    );

    // Fixture E: 2-texture glTF (1st PNG valid 4x4, 2nd PNG corrupt/oversized so partial rollback runs).
    const pngOk4x4 = makePngHeader(4, 4, 0x22);
    const pngBad = new Uint8Array([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a]); // truncated PNG
    const twoTexBin = new Uint8Array(triBin.length + pngOk4x4.length + pngBad.length);
    twoTexBin.set(triBin, 0);
    twoTexBin.set(pngOk4x4, triBin.length);
    twoTexBin.set(pngBad, triBin.length + pngOk4x4.length);
    const twoTexGlb = packGlb(
      {
        asset: { version: "2.0" },
        scene: 0,
        scenes: [{ nodes: [0, 1] }],
        nodes: [{ name: "PartialJoint" }, { name: "PartialMesh", mesh: 0, skin: 0 }],
        skins: [{ name: "PartialSkin", joints: [0] }],
        images: [
          { mimeType: "image/png", bufferView: 1 },
          { mimeType: "image/png", bufferView: 2 },
        ],
        textures: [{ source: 0 }, { source: 1 }],
        materials: [
          {
            pbrMetallicRoughness: { baseColorTexture: { index: 0 } },
            normalTexture: { index: 1 },
          },
        ],
        meshes: [{ primitives: [{ attributes: { POSITION: 0 }, material: 0 }] }],
        buffers: [{ byteLength: twoTexBin.length }],
        bufferViews: [
          { buffer: 0, byteOffset: 0, byteLength: triBin.length },
          { buffer: 0, byteOffset: triBin.length, byteLength: pngOk4x4.length },
          {
            buffer: 0,
            byteOffset: triBin.length + pngOk4x4.length,
            byteLength: pngBad.length,
          },
        ],
        accessors: [
          {
            bufferView: 0,
            componentType: 5126,
            count: 3,
            type: "VEC3",
            min: [-0.5, -0.5, 0],
            max: [0.5, 0.5, 0],
          },
        ],
      },
      twoTexBin
    );

    for (const v of variants) {
      const binPath = resolve(v.dir, "ogre_wasm_bg.wasm");
      const jsPath = resolve(v.dir, "ogre_wasm.js");
      if (!existsSync(binPath) || !existsSync(jsPath)) {
        t.skip(`${v.label} artifact not built yet`);
        return;
      }
      const mod = (await import(pathToFileURL(jsPath).href)) as unknown as {
        initSync: (opts: { module: BufferSource }) => unknown;
        WasmOgreEngine: new (sceneName: string, width: number, height: number) => WasmEngineBridge;
      };
      mod.initSync({ module: readFileSync(binPath) });

      // 1) 10 repeated failed strict imports under 1024-byte budget -> ZERO leaked skeletons/pools/bytes!
      const eng = new mod.WasmOgreEngine(`Rollback10_${v.label}`, 640, 360);
      const root = new OgreRoot({ wasmEngine: eng });
      const sm = root.getSceneManager();
      sm.setResidentAssetBudgetBytes(1024);

      for (let i = 0; i < 10; i++) {
        await assert.rejects(
          () => sm.loadGltfWithTextures(jointSkinPngGlb, undefined, { strictTextures: true }),
          /unavailable/
        );
      }
      assert.equal(sm.getActiveNodeCount(), 1, `${v.label}: active nodes after 10 failures`);
      assert.equal(sm.getSkeletonCount(), 0, `${v.label}: skeletons after 10 failures`);
      assert.equal(sm.stepAnimation(0), 0, `${v.label}: evaluated joints after 10 failures`);
      assert.equal(sm.getActiveMeshCount(), 1, `${v.label}: active meshes after 10 failures`);
      assert.equal(sm.getMaterialCount(), 1, `${v.label}: active materials after 10 failures`);
      assert.equal(sm.getActiveTextureCount(), 2, `${v.label}: active textures after 10 failures`);
      assert.equal(sm.getResidentAssetBytes(), 0, `${v.label}: resident bytes after 10 failures`);
      assert.equal(sm.getResidentDecodedTextureBytes(), 0);

      // A host error callback may throw; rollback must have completed before that callback.
      for (let i = 0; i < 10; i++) {
        await assert.rejects(
          () => sm.loadGltfWithTextures(jointSkinPngGlb, undefined, {
            strictTextures: true,
            onTextureError() {
              assert.equal(sm.getResidentAssetBytes(), 0);
              throw new Error("host callback failed");
            },
          }),
          /host callback failed/
        );
      }
      assert.equal(sm.getActiveNodeCount(), 1);
      assert.equal(sm.getSkeletonCount(), 0);
      assert.equal(sm.getActiveTextureCount(), 2);
      assert.equal(sm.getResidentAssetBytes(), 0);

      // 2) 0-root glTF strict failure rolls back mesh/material/texture/skeleton/bytes completely!
      sm.setResidentAssetBudgetBytes(64 * 1024);
      await assert.rejects(
        () => sm.loadGltfWithTextures(zeroRootGlb, undefined, { strictTextures: true }),
        /unavailable/
      );
      assert.equal(sm.getActiveNodeCount(), 1, `${v.label}: 0-root rollback nodes`);
      assert.equal(sm.getSkeletonCount(), 0, `${v.label}: 0-root rollback skeletons`);
      assert.equal(sm.stepAnimation(0), 0, `${v.label}: 0-root rollback evaluated joints`);
      assert.equal(sm.getActiveMeshCount(), 1, `${v.label}: 0-root rollback meshes`);
      assert.equal(sm.getMaterialCount(), 1, `${v.label}: 0-root rollback materials`);
      assert.equal(sm.getActiveTextureCount(), 2, `${v.label}: 0-root rollback textures`);
      assert.equal(sm.getResidentAssetBytes(), 0, `${v.label}: 0-root rollback bytes`);

      // 3) 1-byte budget rejects node-only 100-char glTF during parse (0 nodes added, 0 bytes).
      sm.setResidentAssetBudgetBytes(1);
      for (let i = 0; i < 10; i++) {
        assert.throws(() => sm.loadGltf(nodeOnly100Glb), /exceeds import budget/);
      }
      assert.equal(sm.getActiveNodeCount(), 1, `${v.label}: node-only 1B cap nodes`);
      assert.equal(sm.getResidentAssetBytes(), 0, `${v.label}: node-only 1B cap bytes`);

      // 4) Neighboring successful import stays untouched while adjacent failed import rolls back;
      //    then deleting ancestor of nested import reclaims all nested resources cleanly!
      sm.setResidentAssetBudgetBytes(64 * 1024);
      const container = sm.getRootSceneNode().createChildSceneNode("ContainerAncestor");
      assert.equal(sm.loadGltf(neighborGlb, container), 1);
      const baseNodes = sm.getActiveNodeCount();
      const baseMeshes = sm.getActiveMeshCount();
      const baseMats = sm.getMaterialCount();
      const baseTexs = sm.getActiveTextureCount();
      const baseSkels = sm.getSkeletonCount();
      const baseBytes = sm.getResidentAssetBytes();
      assert.equal(baseSkels, 1);
      assert.equal(sm.stepAnimation(0), 1);

      await assert.rejects(
        () => sm.loadGltfWithTextures(jointSkinPngGlb, undefined, { strictTextures: true }),
        /unavailable/
      );
      assert.equal(sm.getActiveNodeCount(), baseNodes);
      assert.equal(sm.getActiveMeshCount(), baseMeshes);
      assert.equal(sm.getMaterialCount(), baseMats);
      assert.equal(sm.getActiveTextureCount(), baseTexs);
      assert.equal(sm.getSkeletonCount(), baseSkels);
      assert.equal(sm.stepAnimation(0), 1);
      assert.equal(sm.getResidentAssetBytes(), baseBytes);
      assert.equal(root.renderOneFrame().queuedDrawCalls, 1);

      // Deleting ancestor node destroys nested Neighbor import AND reclaims all Neighbor CPU pools/skeleton!
      assert.ok(sm.destroyNodeSubtree(container.handle) >= 3);
      assert.equal(sm.getActiveNodeCount(), 1);
      assert.equal(sm.getActiveMeshCount(), 1);
      assert.equal(sm.getMaterialCount(), 1);
      assert.equal(sm.getActiveTextureCount(), 2);
      assert.equal(sm.getSkeletonCount(), 0);
      assert.equal(sm.stepAnimation(0), 0);
      assert.equal(sm.getResidentAssetBytes(), 0);

      // 5) Partial 1st-texture-success + 2nd-texture-failure + concurrent successful import:
      //    verify decoded RGBA bytes from 1st texture are reclaimed on rollback while concurrent B stays live!
      const origCreateBitmap = (globalThis as Record<string, unknown>).createImageBitmap;
      const origOffscreen = (globalThis as Record<string, unknown>).OffscreenCanvas;
      try {
        (globalThis as Record<string, unknown>).createImageBitmap = async () => {
          await new Promise((r) => setTimeout(r, 8));
          return { width: 4, height: 4, close: () => {} };
        };
        (globalThis as Record<string, unknown>).OffscreenCanvas = class FakeCanvas {
          width: number;
          height: number;
          constructor(w: number, h: number) {
            this.width = w;
            this.height = h;
          }
          getContext() {
            return {
              drawImage: () => {},
              getImageData: () => ({ data: new Uint8ClampedArray(4 * 4 * 4) }),
            };
          }
        };

        // Import A starts async (1st PNG ok 4x4 = 64B RGBA, 2nd PNG truncated -> fails & rolls back),
        // concurrently with Import B (succeeds with 1x1 PNG and stays live with stable IDs!).
        const [resA, resB] = await Promise.allSettled([
          sm.loadGltfWithTexturesDetailed(twoTexGlb, undefined, {
            strictTextures: true,
            maxTotalDecodedTextureBytes: 128,
          }),
          sm.loadGltfWithTexturesDetailed(jointSkinPngGlb, undefined, {
            strictTextures: true,
            maxTotalDecodedTextureBytes: 128,
          }),
        ]);
        assert.equal(resA.status, "rejected", `${v.label}: partial 2nd-texture failure must reject`);
        assert.equal(resB.status, "fulfilled", `${v.label}: concurrent healthy import B must succeed`);

        // Import A's mesh, material, 2 textures (including hydrated 4x4 RGBA!), and skeleton are ALL freed!
        // Only Import B remains (1 root node + Root = 2 nodes, 0 extra meshes -> 1 builtin, 1 mat -> 2,
        // 1 texture -> 3, 1 skeleton -> 1, 4x4 = 64B decoded RGBA for B's 1x1 stubbed to 4x4).
        assert.equal(sm.getActiveNodeCount(), 2, `${v.label}: only Import B root node survives`);
        assert.equal(sm.getActiveMeshCount(), 1, `${v.label}: Import A mesh reclaimed`);
        assert.equal(sm.getMaterialCount(), 2, `${v.label}: Import A material reclaimed, Import B alive`);
        assert.equal(sm.getActiveTextureCount(), 3, `${v.label}: Import A textures reclaimed, Import B alive`);
        assert.equal(sm.getSkeletonCount(), 1, `${v.label}: Import A skeleton reclaimed, Import B alive`);
        assert.equal(sm.stepAnimation(0), 1, `${v.label}: only Import B skeleton evaluates`);
        assert.equal(
          sm.getResidentDecodedTextureBytes(),
          64,
          `${v.label}: Import A 64B decoded RGBA released on rollback; only Import B 64B remains`
        );


        // A callback throwing after one successful and one failed texture must
        // not strand the already decoded resource or the other import.
        assert.equal(resB.status, "fulfilled");
        const survivor = resB.value.spawnedRootNodes[0]!;
        sm.destroyNodeSubtree(survivor);
        assert.equal(sm.getResidentAssetBytes(), 0);
        await assert.rejects(
          () => sm.loadGltfWithTexturesDetailed(twoTexGlb, undefined, {
            strictTextures: true,
            onTextureError() {
              assert.equal(sm.getResidentAssetBytes(), 0);
              assert.equal(sm.getResidentDecodedTextureBytes(), 0);
              throw new Error("host callback after decode");
            },
          }),
          /host callback after decode/
        );
        assert.equal(sm.getActiveNodeCount(), 1);
        assert.equal(sm.getSkeletonCount(), 0);
        assert.equal(sm.getActiveTextureCount(), 2);

        // A's delayed browser decode must not overwrite B's recycled texture ID.
        // Check the actual compiled Rust guard, not merely the JS error path.
        assert.ok(eng.replace_gltf_import_texture_rgba);
        const replaceOwned = eng.replace_gltf_import_texture_rgba.bind(eng);
        const attempts: { importId: bigint; textureId: number }[] = [];
        eng.replace_gltf_import_texture_rgba = (importId, textureId, w, h, rgba, srgb) => {
          attempts.push({ importId, textureId });
          replaceOwned(importId, textureId, w, h, rgba, srgb);
        };
        type FakeBitmap = { width: number; height: number; close: () => void };
        const resolvers: ((bitmap: FakeBitmap) => void)[] = [];
        (globalThis as Record<string, unknown>).createImageBitmap = () =>
          new Promise<FakeBitmap>((resolve) => resolvers.push(resolve));

        const doomedParent = sm.getRootSceneNode().createChildSceneNode("DoomedParent");
        const late = sm.loadGltfWithTexturesDetailed(jointSkinPngGlb, doomedParent, {
          strictTextures: true,
        });
        const rejected = assert.rejects(late, /import no longer owns texture_id/);
        assert.equal(resolvers.length, 1);
        assert.ok(sm.destroyNodeSubtree(doomedParent.handle) >= 2);
        const healthy = sm.loadGltfWithTexturesDetailed(jointSkinPngGlb, undefined, {
          strictTextures: true,
        });
        assert.equal(resolvers.length, 2);
        resolvers[1]!({ width: 1, height: 1, close() {} });
        const healthyResult = await healthy;
        assert.equal(healthyResult.uploadedTextureIds.length, 1);
        assert.equal(sm.getResidentDecodedTextureBytes(), 4);
        const healthyBytes = sm.getResidentAssetBytes();

        let lateClosed = false;
        resolvers[0]!({ width: 2, height: 2, close() { lateClosed = true; } });
        await rejected;
        assert.equal(lateClosed, true);
        assert.equal(attempts.length, 2);
        assert.equal(attempts[0]!.textureId, attempts[1]!.textureId, "fixture must recycle same slot");
        assert.notEqual(attempts[0]!.importId, attempts[1]!.importId);
        assert.equal(sm.getResidentDecodedTextureBytes(), 4, "late upload cannot resize healthy slot");
        assert.equal(sm.getResidentAssetBytes(), healthyBytes);
        assert.equal(sm.getActiveNodeCount(), 2);
        assert.equal(sm.getSkeletonCount(), 1);
        assert.equal(sm.getActiveTextureCount(), 3);

        // Even an active import may not upload into a texture it does not own.
        assert.throws(
          () => replaceOwned(attempts[0]!.importId, 0, 1, 1, new Uint8Array(4), true),
          /import no longer owns texture_id/
        );
        assert.equal(sm.getResidentDecodedTextureBytes(), 4);
        sm.destroyNodeSubtree(healthyResult.spawnedRootNodes[0]!);
        assert.equal(sm.getResidentAssetBytes(), 0);
        assert.equal(sm.getResidentDecodedTextureBytes(), 0);

        // A synchronous geometry-only import cannot leave a pending stale
        // image for the next async import.
        const rawParent = sm.getRootSceneNode().createChildSceneNode("RawParent");
        sm.loadGltf(jointSkinPngGlb, rawParent);
        assert.equal(eng.pending_embedded_image_count(), 0);
        (globalThis as Record<string, unknown>).createImageBitmap = async () => ({
          width: 1, height: 1, close() {},
        });
        const afterRaw = await sm.loadGltfWithTexturesDetailed(jointSkinPngGlb, undefined, {
          strictTextures: true,
        });
        assert.equal(afterRaw.uploadedTextureIds.length, 1);
        assert.equal(afterRaw.failedTextures.length, 0);
        sm.destroyNodeSubtree(rawParent.handle);
        sm.destroyNodeSubtree(afterRaw.spawnedRootNodes[0]!);
        assert.equal(sm.getResidentAssetBytes(), 0);
        assert.equal(sm.getResidentDecodedTextureBytes(), 0);
      } finally {
        if (origCreateBitmap === undefined) {
          delete (globalThis as Record<string, unknown>).createImageBitmap;
        } else {
          (globalThis as Record<string, unknown>).createImageBitmap = origCreateBitmap;
        }
        if (origOffscreen === undefined) {
          delete (globalThis as Record<string, unknown>).OffscreenCanvas;
        } else {
          (globalThis as Record<string, unknown>).OffscreenCanvas = origOffscreen;
        }
      }

      root.dispose();
    }
  });

  it("exposes v1.2/v1.3 compositor v2, GPU profiling, resource stats, and glTF extensions in both WASM builds", async (t) => {
    const builds = [
      { name: "wasm-webgpu", dir: resolve(currentDir, "../wasm-webgpu") },
      { name: "wasm-webgl", dir: resolve(currentDir, "../wasm-webgl") },
    ];
    for (const build of builds) {
      const bin = resolve(build.dir, "ogre_wasm_bg.wasm");
      const js = resolve(build.dir, "ogre_wasm.js");
      if (!existsSync(bin) || !existsSync(js)) {
        t.skip(`${build.name} artifact not built yet; run ./scripts/build-wasm.sh`);
        return;
      }
      const mod = (await import(pathToFileURL(js).href)) as unknown as NodeWasmExports;
      mod.initSync({ module: readFileSync(bin) });
      const root = new OgreRoot({ wasmEngine: new mod.WasmOgreEngine(`V130_${build.name}`, 640, 480) });
      try {
        root.setCompositor({
          shadowsEnabled: true,
          toneMappingEnabled: true,
          exposure: 1.15,
          bloomIntensity: 0.25,
          fxaaEnabled: true,
          iblIntensity: 0.45,
          environment: "sunset",
          skyboxEnabled: true,
          skyboxRoughness: 0.2,
          msaaSamples: 4,
        });
        assert.equal(root.setGpuProfilingEnabled(true), false);
        assert.equal(root.getGpuTimings(), null);
        const stats = root.getResourceStats();
        assert.equal(stats.activeMsaaSamples, 1);
        assert.ok(stats.activeMeshes >= 1);
        assert.ok(stats.activeMaterials >= 1);

        // Verify a GLB using KHR_materials_unlit + KHR_texture_transform + explicit TANGENT imports cleanly.
        const pos = new Float32Array([0, 0, 0, 1, 0, 0, 0, 1, 0]);
        const nrm = new Float32Array([0, 0, 1, 0, 0, 1, 0, 0, 1]);
        const tan = new Float32Array([1, 0, 0, 1, 1, 0, 0, 1, 1, 0, 0, 1]);
        const uv = new Float32Array([0, 0, 1, 0, 0, 1]);
        const binBytes = new Uint8Array(pos.byteLength + nrm.byteLength + tan.byteLength + uv.byteLength);
        binBytes.set(new Uint8Array(pos.buffer), 0);
        binBytes.set(new Uint8Array(nrm.buffer), 36);
        binBytes.set(new Uint8Array(tan.buffer), 72);
        binBytes.set(new Uint8Array(uv.buffer), 120);
        const jsonStr = JSON.stringify({
          asset: { version: "2.0" },
          scene: 0,
          scenes: [{ nodes: [0] }],
          nodes: [{ name: "UnlitTanNode", mesh: 0 }],
          meshes: [{
            name: "UnlitTanMesh",
            primitives: [{
              attributes: { POSITION: 0, NORMAL: 1, TANGENT: 2, TEXCOORD_0: 3 },
              material: 0,
            }],
          }],
          materials: [{
            name: "UnlitMat",
            pbrMetallicRoughness: {
              baseColorFactor: [0.9, 0.4, 0.2, 1.0],
              baseColorTexture: {
                index: 0,
                extensions: {
                  KHR_texture_transform: { offset: [0.25, 0.5], scale: [2.0, 2.0], rotation: 0.5 },
                },
              },
            },
            extensions: { KHR_materials_unlit: {} },
          }],
          textures: [{ source: 0 }],
          images: [{ uri: "external_unused.png" }],
          buffers: [{ byteLength: binBytes.byteLength }],
          bufferViews: [
            { buffer: 0, byteOffset: 0, byteLength: 36 },
            { buffer: 0, byteOffset: 36, byteLength: 36 },
            { buffer: 0, byteOffset: 72, byteLength: 48 },
            { buffer: 0, byteOffset: 120, byteLength: 24 },
          ],
          accessors: [
            { bufferView: 0, componentType: 5126, count: 3, type: "VEC3", min: [0, 0, 0], max: [1, 1, 0] },
            { bufferView: 1, componentType: 5126, count: 3, type: "VEC3" },
            { bufferView: 2, componentType: 5126, count: 3, type: "VEC4" },
            { bufferView: 3, componentType: 5126, count: 3, type: "VEC2" },
          ],
        });
        const enc = new TextEncoder().encode(jsonStr);
        const jp = new Uint8Array(Math.ceil(enc.byteLength / 4) * 4);
        jp.fill(0x20);
        jp.set(enc);
        const bp = new Uint8Array(Math.ceil(binBytes.byteLength / 4) * 4);
        bp.set(binBytes);
        const total = 12 + 8 + jp.byteLength + 8 + bp.byteLength;
        const glb = new Uint8Array(total);
        const dv = new DataView(glb.buffer);
        dv.setUint32(0, 0x46546c67, true);
        dv.setUint32(4, 2, true);
        dv.setUint32(8, total, true);
        dv.setUint32(12, jp.byteLength, true);
        dv.setUint32(16, 0x4e4f534a, true);
        glb.set(jp, 20);
        const boff = 20 + jp.byteLength;
        dv.setUint32(boff, bp.byteLength, true);
        dv.setUint32(boff + 4, 0x004e4942, true);
        glb.set(bp, boff + 8);

        const sm = root.getSceneManager();
        const spawned = sm.loadGltf(glb);
        assert.equal(spawned, 1);
        const frame = root.renderOneFrame();
        assert.ok(frame.instanceCount >= 1);
      } finally {
        root.dispose();
      }
    }
  });
});
