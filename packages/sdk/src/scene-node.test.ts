import assert from "node:assert/strict";
import { existsSync, readFileSync } from "node:fs";
import { it } from "node:test";
import { InMemoryEngineBridge, OgreRoot, type WasmEngineBridge } from "./index.js";

it("rejects foreign and expired parents before a bridge can reuse their handles", async () => {
  const a = new OgreRoot({ wasmEngine: new InMemoryEngineBridge("A", 960, 540) });
  const b = new OgreRoot({ wasmEngine: new InMemoryEngineBridge("B", 960, 540) });
  try {
    const sm = a.getSceneManager();
    const other = b.getSceneManager();
    const local = sm.getRootSceneNode().createChildSceneNode("local");
    const foreign = other.getRootSceneNode().createChildSceneNode("foreign");
    assert.equal(local.handle, foreign.handle);
    const invalid = /Invalid scene parent/;
    assert.throws(() => sm.spawnSkinnedBeam(0, 0, 0, 0, foreign), invalid);
    assert.throws(() => sm.spawnInstancedGrid(1, 1, 0, foreign), invalid);
    assert.throws(() => sm.createBoxInstances(foreign, []), invalid);
    assert.throws(() => sm.addPhysicsBody(foreign, 1), invalid);
    assert.throws(() => sm.loadOgreDotSceneXml("<scene/>", foreign), invalid);
    assert.throws(() => sm.loadGltf(new Uint8Array(), foreign), invalid);
    await assert.rejects(sm.loadGltfWithTextures(new Uint8Array(), foreign), invalid);
    assert.equal(a.renderOneFrame().instanceCount, 0);
    const beam = other.spawnSkinnedBeam(0, 0, 0, 0, foreign);
    assert.equal(b.renderOneFrame().instanceCount, 1);
    other.destroyNodeSubtree(foreign.handle);
    assert.equal(beam.isAlive, false);
    assert.throws(() => other.spawnSkinnedBeam(0, 0, 0, 0, foreign), invalid);
    assert.equal(local.isAlive, true);
  } finally {
    a.dispose();
    b.dispose();
  }
});

function checkWrites(bridge: WasmEngineBridge) {
  const root = new OgreRoot({ wasmEngine:bridge });
  const sm = root.getSceneManager();
  try {
    const node = sm.getRootSceneNode().createChildSceneNode("moving");
    const handles = BigUint64Array.of(node.attachNewEntity("box").handle);
    const pose = Float32Array.of(.25, 0, -.25, .125, .25, .5, 2, 1, .5);
    const apply = () => {
      node.setPosition(.25, 0, -.25).setRotationEuler(.125, .25, .5).setScale(2, 1, .5);
      assert.equal(sm.updateInstances(handles, { transforms:pose, rotation:"euler" }), 0);
    };
    apply();
    node.translate(100, 0, 0);
    apply();
    sm.setNodeTransforms(BigUint64Array.of(node.handle), Float32Array.of(100, 1, 0, 0, 0, 0, 1, 1, 1, 1));
    apply();
    sm.addPhysicsBody(node, 3);
    sm.stepPhysics(1 / 60);
    apply();
    bridge.set_node_position(node.handle, 100, 0, 0);
    apply();
    assert.equal(root.renderOneFrame().instanceCount, 1);
    assert.equal(sm.destroyNodeSubtree(node.handle), 1);
    const replacement = sm.getRootSceneNode().createChildSceneNode("replacement");
    assert.notEqual(replacement.handle, node.handle);
    assert.throws(() => node.setPosition(0, 0, 0), /expired/);
    if (bridge.try_set_node_component) {
      assert.equal(bridge.try_set_node_component(node.handle, 0, 100, 0, 0), false);
    }
  } finally {
    root.dispose();
  }
}

it("keeps component writes ordered on bridges without a scalar status method", () => {
  checkWrites(new InMemoryEngineBridge("Scene", 960, 540));
});

it("supports a bridge declining the scalar path without losing an edit", () => {
  const columns: number[] = [];
  const bridge: WasmEngineBridge = new InMemoryEngineBridge("Scene", 960, 540);
  bridge.try_set_node_component = (_, column) => { columns.push(column); return false; };
  checkWrites(bridge);
  assert.deepEqual(columns.slice(0, 6), [0, 1, 2, 0, 1, 2]);
});

it("preserves repeated edits after physics and bulk writes on WebGL 2 WASM", async t => {
  const binary = new URL("../wasm-webgl/ogre_wasm_bg.wasm", import.meta.url);
  const glue = new URL("../wasm-webgl/ogre_wasm.js", import.meta.url);
  if (!existsSync(binary) || !existsSync(glue)) return t.skip("Build the WASM package first");
  const mod = await import(glue.href);
  mod.initSync({ module:readFileSync(binary) });
  checkWrites(new mod.WasmOgreEngine("Scene", 960, 540));
});
