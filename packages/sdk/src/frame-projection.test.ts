import assert from "node:assert/strict";
import { existsSync, readFileSync } from "node:fs";
import { it } from "node:test";
import { OgreRoot } from "./engine.js";
import type { WasmEngineBridge } from "./types.js";

function close(a: number, b: number, epsilon = 0.001) {
  assert.ok(Math.abs(a - b) < epsilon, `${a} differs from ${b}`);
}

for (const backend of ["webgpu", "webgl"]) {
  const binary = new URL(`../wasm-${backend}/ogre_wasm_bg.wasm`, import.meta.url);
  const js = new URL("ogre_wasm.js", binary);
  const createRoot = async (canvas?: HTMLCanvasElement) => {
    const mod = await import(js.href) as {
      initSync(o: { module: BufferSource }): unknown;
      WasmOgreEngine: new (name: string, width: number, height: number) => WasmEngineBridge;
    };
    mod.initSync({ module: readFileSync(binary) });
    return new OgreRoot({ ...(canvas && { canvas }), wasmEngine: new mod.WasmOgreEngine("camera", 1600, 1200) });
  };
  const options = { skip: !(existsSync(binary) && existsSync(js)) && "Build the WASM package first" };

  it(`${backend} round-trips shifted and orthographic frames after rotation, zoom and resize`, options, async () => {
    const root = await createRoot();
    try {
      assert.equal(root.getFrameProjection(), null);
      const anchor = { x: 0.4, y: 1.2, z: -0.25 };
      const poses = [[1, 1], [1, -1], [-1, -1], [-1, 1]] as const;
      for (const ortho of [true, false]) {
        if (ortho) {
          root.setCameraOrthographic({ height: 6, near: 0.1, far: 100 });
        } else {
          root.setCameraPerspective({ fovYRadians: Math.PI / 4, near: 0.1, far: 100, shiftX: 0.25, shiftY: -0.1 });
        }
        for (const [dx, dz] of poses) for (const zoom of [0.65, 2.2]) for (const dpr of [1, 2]) {
          const width = 800, height = 600;
          root.resize(width * dpr, height * dpr);
          const eye = { x: dx * 6 / zoom, y: 7 / zoom, z: dz * 6 / zoom };
          root.setCameraPosition(eye.x, eye.y, eye.z).setCameraTarget(0, 0, 0);
          const stats = root.renderOneFrame();
          const frame = root.getFrameProjection(width, height)!;
          assert.equal(frame.frameId, stats.frameIndex);
          assert.equal(frame.viewport.pixelRatioX, dpr);
          assert.equal(frame.viewport.pixelRatioY, dpr);
          const screen = frame.worldToScreen(anchor)!;
          assert.equal(screen.clipped, false);
          assert.ok(screen.ndcDepth >= 0 && screen.ndcDepth <= 1);
          const ray = frame.screenToRay(screen.x, screen.y);
          const t = (anchor.y - ray.origin.y) / ray.direction.y;
          close(ray.origin.x + ray.direction.x * t, anchor.x);
          close(ray.origin.z + ray.direction.z * t, anchor.z);
          for (const [x, y] of [[2, 2], [400, 300], [798, 598]] as const) {
            const { origin, direction } = frame.screenToRay(x, y);
            const p = frame.worldToScreen({
              x: origin.x + direction.x * 3, y: origin.y + direction.y * 3, z: origin.z + direction.z * 3,
            })!;
            close(p.x, x);
            close(p.y, y);
          }
          const pan = frame.panToAnchor(anchor, 520, 310)!;
          root.setCameraPosition(eye.x + pan.x, eye.y + pan.y, eye.z + pan.z)
            .setCameraTarget(pan.x, pan.y, pan.z);
          assert.equal(root.getFrameProjection()!.sameFrame(frame), true);
          root.renderOneFrame();
          const after = root.getFrameProjection(width, height)!.worldToScreen(anchor)!;
          close(after.x, 520);
          close(after.y, 310);
        }
      }
    } finally {
      root.dispose();
    }
  });

  it(`${backend} imports one pickable box group and rolls back on failure`, options, async () => {
    const root = await createRoot();
    const other = await createRoot();
    try {
      const sm = root.getSceneManager(), scene = sm.getRootSceneNode();
      const box = { id: "cell", position: [0, 0, 0], scale: [1, 1, 1], material: 0 } as const;
      assert.throws(() => sm.createBoxInstances(other.getSceneManager().getRootSceneNode(), [box]));
      assert.throws(() => sm.createBoxInstances(scene, [box, box]));
      assert.throws(() => sm.createBoxInstances(scene, [{ ...box, material: 0xffffffff }]));
      assert.throws(() => sm.createBoxInstances(scene, [{ ...box, scale: [1, 2, Infinity] }]));
      const update = sm.updateInstances;
      sm.updateInstances = () => { throw Error("Test upload failure"); };
      assert.throws(() => sm.createBoxInstances(scene, [box]), /upload failure/);
      sm.updateInstances = update;
      assert.equal(scene.getChildren().length, 0);
      root.setCameraPosition(0, 0, 10).setCameraTarget(0, 0, 0);
      const group = sm.createBoxInstances(scene, [box, {
        ...box, id: "path", position: [0, 0, 2], rotation: [0, 0.2, 0], mask: 2,
      }]);
      assert.equal(root.renderOneFrame().instanceCount, 2);
      const frame = root.getFrameProjection(800, 600)!;
      const [hit] = sm.pickEntitiesAtScreen(400, 300, { frame, mask: 2 });
      assert.equal(hit?.id, "path");
      assert.equal(hit?.entityHandle, group.handles[1]);
      group.dispose();
      group.dispose();
      assert.equal(root.renderOneFrame().instanceCount, 0);
      assert.equal(scene.getChildren().length, 0);
    } finally {
      root.dispose();
      other.dispose();
    }
  });

  it(`${backend} returns masked triangle contacts and rejects stale frames and handles`, options, async () => {
    const layout = { clientWidth: 800, clientHeight: 600 };
    const root = await createRoot(layout as HTMLCanvasElement);
    const other = await createRoot();
    try {
      const sm = root.getSceneManager();
      const scene = sm.getRootSceneNode();
      root.setCameraPosition(0, 0, 10).setCameraTarget(0, 0, 0)
        .setCameraOrthographic({ height: 6, near: 0.1, far: 100 });
      const surface = scene.createChildSceneNode("surface");
      const low = surface.attachNewEntity("path");
      const high = scene.createChildSceneNode("rail").setPosition(0, 0, 2).attachNewEntity("track");
      const train = scene.createChildSceneNode("train").setPosition(0, 0, 4).attachNewEntity("train");
      sm.setEntityQuery(low.handle, { mask: 1, id: "tile-10" });
      sm.setEntityQuery(high.handle, { mask: 2, id: "piece-5" });
      sm.setEntityQuery(train.handle, { mask: 4 });
      root.renderOneFrame();
      other.renderOneFrame();
      layout.clientWidth = 650;
      root.resize(1300, 1200);
      const frame = root.getFrameProjection()!;
      assert.equal(frame.viewport.width, 1600);
      assert.equal(frame.viewport.cssWidth, 800);
      const hits = sm.pickEntitiesAtScreen(400, 300, { frame, mask: 3 });
      assert.deepEqual(hits.map(h => h.id), ["piece-5", "tile-10"]);
      assert.ok(hits[0]!.depth < hits[1]!.depth);
      assert.equal(hits[0]!.entity, high.handle);
      assert.equal(hits[0]!.direct, true);
      assert.equal(hits[0]!.frameId, frame.frameId);
      close(hits[0]!.point.z, 2.5);
      close(hits[0]!.normal.z, 1);
      assert.equal(sm.pickEntitiesAtScreen(400, 300, { frame, mask: 1 })[0]!.entity, low.handle);
      assert.equal(sm.pickEntitiesAtScreen(400, 300, { frame, limit: 1 })[0]!.id, String(train.handle));
      const miss = sm.pickEntitiesAtScreen(454, 300, { frame, mask: 2, radius: 5 })[0]!;
      assert.equal(miss.direct, false);
      close(miss.pointerDistance, 4);
      assert.deepEqual(sm.pickEntitiesAtScreen(454, 300, { frame, mask: 2 }), []);
      assert.deepEqual(sm.pickEntitiesAtScreen(400, 300, { frame: other.getFrameProjection(800, 600)! }), []);
      sm.setEntityQuery(train.handle, { mask: 0 });
      assert.equal(sm.pickEntityAtScreen(0.5, 0.5)?.entityHandle, high.handle);
      assert.equal(sm.destroyNodeSubtree(surface.handle), 1);
      assert.deepEqual(sm.pickEntitiesAtScreen(400, 300, { frame, mask: 1 }), []);
      assert.throws(() => sm.setEntityQuery(low.handle, { mask: 2 }), /expired/);
      root.renderOneFrame();
      assert.equal(root.getFrameProjection()!.viewport.cssWidth, 650);
      assert.equal(root.getFrameProjection()!.viewport.width, 1300);
      assert.deepEqual(sm.pickEntitiesAtScreen(400, 300, { frame }), []);
    } finally {
      root.dispose();
      other.dispose();
    }
  });
}
