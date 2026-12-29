import assert from "node:assert/strict";
import { existsSync, readFileSync } from "node:fs";
import { it } from "node:test";
import { fc, propertyOptions } from "./property.test.helpers.js";
import { InMemoryEngineBridge, OgreRoot, type SceneManager, type WasmEngineBridge } from "./index.js";

const names = fc.array(fc.constantFrom("門", "馬", "🌍", "a", "|", "\\", '"', "\t", "\r", "\n", "\0"),
  { minLength: 1, maxLength: 28 }).map(parts => parts.join(""));

it("property: overlapping node numbers cannot cross scene boundaries or survive a subtree deletion", () => {
  fc.assert(fc.property(fc.integer({ min: 1, max: 20 }), fc.nat(19), names, (depth, split, name) => {
    const roots = ["A", "B"].map(id => new OgreRoot({ wasmEngine: new InMemoryEngineBridge(id, 640, 480) }));
    try {
      const a = roots[0]!.getSceneManager(), b = roots[1]!.getSceneManager();
      const chain = (manager: SceneManager) => {
        let node = manager.getRootSceneNode();
        return Array.from({ length: depth }, () => node = node.createChildSceneNode(name));
      };
      const local = chain(a), foreign = chain(b);
      const index = split % depth;
      const node = local[index]!, other = foreign[index]!;
      assert.equal(node.handle, other.handle);
      assert.throws(() => a.spawnSkinnedBeam(0, 0, 0, 0, other), /Invalid scene parent/);
      const beam = a.spawnSkinnedBeam(0, 0, 0, 0, node);
      const entity = beam.attachNewEntity(name);
      a.destroyNodeSubtree(node.handle);
      const replacement = a.getRootSceneNode().createChildSceneNode(name);
      assert.ok(replacement.isAlive && !entity.isAlive && !beam.isAlive);
      assert.throws(() => a.spawnInstancedGrid(2, 1, 0, node), /Invalid scene parent/);
      for (let i = 0; i < depth; i++) {
        assert.equal(local[i]!.isAlive, i < index);
        assert.ok(foreign[i]!.isAlive);
      }
      assert.equal(roots[0]!.renderOneFrame().instanceCount, 0);
    } finally {
      roots.forEach(root => root.dispose());
    }
  }), propertyOptions);
});

for (const kind of ["memory", "webgpu", "webgl"]) {
  const binary = new URL(`../wasm-${kind}/ogre_wasm_bg.wasm`, import.meta.url);
  const glue = new URL("ogre_wasm.js", binary);
  const missing = kind !== "memory" && (!existsSync(binary) || !existsSync(glue));
  const options = { skip: missing && "Build the WASM package first" };
  const factory = async () => {
    if (kind === "memory") return () => new InMemoryEngineBridge("properties", 640, 480);
    const mod = await import(glue.href);
    mod.initSync({ module: readFileSync(binary) });
    return (): WasmEngineBridge => new mod.WasmOgreEngine("properties", 640, 480);
  };

  it(`property: ${kind} preserves pick names and live handles through JSON`, options, async () => {
    const make = await factory();
    fc.assert(fc.property(names, name => {
      const root = new OgreRoot({ wasmEngine: make() });
      try {
        const sm = root.getSceneManager();
        const entity = sm.getRootSceneNode().createChildSceneNode("node").attachNewEntity(name);
        assert.equal(root.renderOneFrame().instanceCount, 1);
        const hit = sm.pickEntityAtScreen(0.5, 0.5);
        assert.equal(hit?.entityHandle, entity.handle);
        assert.equal(hit?.name, name);
        sm.setEntityVisible(entity.handle, false);
        assert.equal(root.renderOneFrame().instanceCount, 0);
        assert.equal(sm.pickEntityAtScreen(0.5, 0.5), null);
      } finally {
        root.dispose();
      }
    }), propertyOptions);
  });

  it(`property: ${kind} rejects a bad row atomically and replaying a valid sparse edit is a no-op`, options, async () => {
    const make = await factory();
    fc.assert(fc.property(fc.array(fc.boolean(), { minLength: 2, maxLength: 20 }),
      fc.nat(19), fc.constantFrom("duplicate", "expired", "material", "visibility", "transform"),
      (visible, offset, fault) => {
        const root = new OgreRoot({ wasmEngine: make() });
        try {
          const sm = root.getSceneManager(), parent = sm.getRootSceneNode();
          const ids = BigUint64Array.from(visible.map(() => parent.createChildSceneNode("n").attachNewEntity("e").handle));
          const initial = Uint8Array.from(visible, Number);
          const expected = visible.filter(Boolean).length;
          assert.equal(sm.updateInstances(ids, { visibility: initial }), visible.length - expected);
          const broken = ids.slice();
          const row = offset % ids.length;
          const visibility = initial.map(v => 1 - v);
          const materialIds = new Uint32Array(ids.length);
          const transforms = Float32Array.from(visible.flatMap(() => [0, 0, 0, 0, 0, 0, 1, 1, 1, 1]));
          switch (fault) {
            case "duplicate": broken[row] = ids[(row + 1) % ids.length]!; break;
            case "expired": {
              const temp = parent.createChildSceneNode("retired");
              broken[row] = temp.attachNewEntity("temp").handle;
              sm.destroyNodeSubtree(temp.handle);
              break;
            }
            case "material": materialIds[row] = 0xffff_ffff; break;
            case "visibility": visibility[row] = 2; break;
            case "transform": transforms[10 * row + 6] = 0; break;
          }
          assert.throws(() => sm.updateInstances(broken, { visibility, materialIds, transforms }));
          assert.equal(sm.updateInstances(ids, { visibility: initial }), 0);
          assert.equal(root.renderOneFrame().instanceCount, expected);
          const slice = ids.subarray(row), edit = { visibility: initial.subarray(row).map(v => 1 - v) };
          assert.equal(sm.updateInstances(slice, edit), slice.length);
          assert.equal(sm.updateInstances(slice, edit), 0);
          assert.equal(root.renderOneFrame().instanceCount,
            visible.filter((v, i) => i < row ? v : !v).length);
        } finally {
          root.dispose();
        }
      }), propertyOptions);
  });

  it(`property: ${kind} scalar writes restore the pose after bulk, physics and direct edits`, options, async () => {
    const make = await factory();
    const operation = fc.constantFrom("physics", "batch", "bridge", "translate");
    fc.assert(fc.property(fc.integer({ min: 1, max: 32 }), fc.array(operation, { minLength: 3, maxLength: 18 }),
      (units, actions) => {
        const bridge = make(), root = new OgreRoot({ wasmEngine: bridge });
        try {
          const sm = root.getSceneManager();
          const node = sm.getRootSceneNode().createChildSceneNode("moving");
          const handles = BigUint64Array.of(node.attachNewEntity("unit").handle);
          const x = units / 32;
          const transforms = Float32Array.of(x, 0, 0, 0, x, 0, 1, 1, 1);
          sm.addPhysicsBody(node, 5);
          for (const action of actions) {
            switch (action) {
              case "physics": sm.stepPhysics(1 / 60); break;
              case "bridge": bridge.set_node_position(node.handle, 3, 5, 7); break;
              case "batch":
                sm.setNodeTransforms(BigUint64Array.of(node.handle), Float32Array.of(1, 2, 3, 0, 0, 0, 1, 1, 2, 3));
                break;
              case "translate": node.translate(2, 1, 0); break;
            }
            node.setPosition(x, 0, 0).setRotationEuler(0, x, 0).setScale(1, 1, 1);
            assert.equal(sm.updateInstances(handles, { transforms, rotation: "euler" }), 0);
          }
        } finally {
          root.dispose();
        }
      }), propertyOptions);
  });

  if (kind === "memory") continue;
  it(`property: ${kind} projects back through the displayed pixel and rejects stale pick frames`, options, async () => {
    const make = await factory();
    const unit = fc.integer({ min: 1, max: 99 });
    fc.assert(fc.property(fc.boolean(), unit, unit, unit, unit, fc.integer({ min: 1, max: 3 }), names,
      (ortho, u, v, w, h, dpr, id) => {
        const root = new OgreRoot({ wasmEngine: make() });
        try {
          const width = w + 320, height = h + 240;
          root.resize(width * dpr, height * dpr);
          if (ortho) root.setCameraOrthographic({ height: 6, near: 0.1, far: 100 });
          else root.setCameraPerspective({ fovYRadians: 1, near: 0.1, far: 100 });
          root.setCameraPosition(0, 0, 10).setCameraTarget(0, 0, 0);
          const sm = root.getSceneManager();
          const group = sm.createBoxInstances(sm.getRootSceneNode(), [{
            id, position: [0, 0, 0], scale: [1, 1, 1], material: 0, mask: 2,
          }]);
          root.renderOneFrame();
          const frame = root.getFrameProjection(width, height)!;
          const x = u * width / 100, y = v * height / 100;
          const { origin, direction } = frame.screenToRay(x, y);
          const p = frame.worldToScreen({
            x: origin.x + direction.x * 5, y: origin.y + direction.y * 5, z: origin.z + direction.z * 5,
          })!;
          assert.ok(Math.abs(p.x - x) < 0.002 && Math.abs(p.y - y) < 0.002);
          const pick = (mask: number) => sm.pickEntitiesAtScreen(width / 2, height / 2, { frame, mask });
          assert.deepEqual(pick(1), []);
          assert.equal(pick(2)[0]?.id, id);
          root.renderOneFrame();
          assert.deepEqual(pick(2), []);
          group.dispose();
          group.dispose();
          assert.equal(root.renderOneFrame().instanceCount, 0);
        } finally {
          root.dispose();
        }
      }), propertyOptions);
  });
}
