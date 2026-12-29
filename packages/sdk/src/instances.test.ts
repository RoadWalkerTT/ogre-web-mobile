import assert from "node:assert/strict";
import { existsSync, readFileSync } from "node:fs";
import { it } from "node:test";
import { InMemoryEngineBridge, OgreRoot } from "./index.js";
import type { InstancePatch, WasmEngineBridge } from "./index.js";

function verifySparseEdits(engine: WasmEngineBridge) {
  const root = new OgreRoot({ wasmEngine: engine });
  const sm = root.getSceneManager();
  try {
    const scene = sm.getRootSceneNode();
    const a = scene.createChildSceneNode("a");
    const b = scene.createChildSceneNode("b");
    const handles = BigUint64Array.of(a.attachNewEntity("a").handle, b.attachNewEntity("b").handle);
    const single = handles.subarray(1);
    const id = sm.getMaterialCount();
    assert.equal(sm.loadOgreMaterialScript(`
      material Light {
        technique {
          pass {
            diffuse 0.8 0.5 0.1 1.0
            emissive 0.5 0.1 0.1
          }
        }
      }`), 1);
    const patch: InstancePatch = {
      rotation: "euler",
      transforms: Float32Array.of(1, 0, 0, 0.2, 0.3, 0, 1, 1, 1, 0, 0, 0, 0, 0, 0, 1, 1, 1),
      materialIds: Uint32Array.of(id, 0),
      visibility: Uint8Array.of(0, 1),
    };
    assert.equal(sm.updateInstances(handles, patch), 1);
    assert.equal(sm.updateInstances(handles, patch), 0);
    assert.equal(root.renderOneFrame().instanceCount, 1);
    assert.equal(sm.pickEntityAtScreen(0.5, 0.5)?.entityHandle, handles[1]);
    assert.deepEqual(sm.getInstanceUploadStats(), { changedInstances: 0, uploadedBytes: 0, writes: 0 });
    assert.equal(sm.setInstanceRelocation(true), false);
    assert.deepEqual(sm.getInstanceCopyStats(), { relocatedInstances: 0, copiedBytes: 0, copies: 0 });

    sm.setEntityVisible(handles[0]!, true);
    assert.equal(root.renderOneFrame().queuedDrawCalls, 2);
    assert.equal(sm.updateInstances(single, { materialIds: Uint32Array.of(id) }), 1);
    assert.equal(root.renderOneFrame().queuedDrawCalls, 1);
    const transforms = Float32Array.of(0, 1, 0, 0, 0, 0, 2, 1, 1, 1);
    assert.equal(sm.updateInstances(single, { transforms }), 1);
    assert.equal(sm.updateInstances(single, { transforms }), 0);

    // Validation of the last row must finish before the first row mutates.
    assert.throws(() => sm.updateInstances(handles, { visibility: Uint8Array.of(0) }));
    assert.throws(() => sm.updateInstances(handles, { visibility: Uint8Array.of(0, 2) }));
    assert.throws(() => sm.updateInstances(handles, {
      visibility: Uint8Array.of(0, 0), materialIds: Uint32Array.of(0, 0xffff_ffff),
    }));
    assert.throws(() => sm.updateInstances(BigUint64Array.of(handles[0]!, handles[0]!), {
      visibility: Uint8Array.of(0, 0),
    }));
    assert.throws(() => sm.updateInstances(single, { transforms: new Float32Array(10) }));
    assert.throws(() => sm.updateInstances(single, { transforms: new Float32Array(0) }));
    assert.equal(root.renderOneFrame().instanceCount, 2);
    assert.equal(sm.destroyNodeSubtree(b.handle), 1);
    const replacement = scene.createChildSceneNode("c").attachNewEntity("c");
    assert.notEqual(replacement.handle, handles[1]);
    assert.throws(() => sm.updateInstances(handles, { visibility: Uint8Array.of(0, 0) }));
    assert.equal(root.renderOneFrame().instanceCount, 2);
  } finally {
    root.dispose();
  }
  assert.throws(() => sm.updateInstances(new BigUint64Array(0), {}), /disposed/i);
  assert.throws(() => sm.setInstanceRelocation(true), /disposed/i);
  assert.throws(() => sm.getInstanceCopyStats(), /disposed/i);
}

it("keeps host writes and device copies independently measurable", () => {
  const bridge = new InMemoryEngineBridge("Repack", 960, 540);
  let enabled = false;
  Object.assign(bridge, {
    set_instance_relocation(value: boolean) { enabled = value; return true; },
    instance_upload_stats() { return Uint32Array.of(40, 448, 1); },
    instance_copy_stats() { return Uint32Array.of(36, 8512, 2); },
  });
  const root = new OgreRoot({ wasmEngine: bridge });
  try {
    const sm = root.getSceneManager();
    assert.equal(sm.setInstanceRelocation(true), true);
    assert.equal(enabled, true);
    assert.deepEqual(sm.getInstanceUploadStats(), { changedInstances: 40, uploadedBytes: 448, writes: 1 });
    assert.deepEqual(sm.getInstanceCopyStats(), { relocatedInstances: 36, copiedBytes: 8512, copies: 2 });
    assert.equal(sm.setInstanceRelocation(false), true);
    assert.equal(enabled, false);
  } finally {
    root.dispose();
  }
});

it("updates sparse instance properties atomically in the simulated bridge", () => {
  verifySparseEdits(new InMemoryEngineBridge("Sparse", 960, 540));
});

it("updates sparse instance properties atomically in the compiled WebGPU bridge", async (t) => {
  const binary = new URL("../wasm-webgpu/ogre_wasm_bg.wasm", import.meta.url);
  const glue = new URL("../wasm-webgpu/ogre_wasm.js", import.meta.url);
  if (!existsSync(binary) || !existsSync(glue)) return t.skip("Build the WASM package first");
  const mod = await import(glue.href);
  mod.initSync({ module: readFileSync(binary) });
  verifySparseEdits(new mod.WasmOgreEngine("Sparse", 960, 540));
});
