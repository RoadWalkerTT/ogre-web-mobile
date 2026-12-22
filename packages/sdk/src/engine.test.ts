import assert from "node:assert/strict";
import { describe, it } from "node:test";
import {
  createOgreVueDirective,
  mountOgreForReact,
  supportsOffscreenCanvas,
  WebXrController,
} from "./index.js";
import { OgreRoot } from "./engine.js";

describe("@ogre-wm/sdk OgreRoot and SceneManager", () => {
  it("builds a classic OGRE scene graph and batches instanced draw calls", () => {
    const root = new OgreRoot({ sceneName: "UnitTestScene" });
    assert.equal(root.backend, "headless");
    root
      .setCameraPosition(0, 3, 8)
      .setCameraTarget(0, 0, 0)
      .setClearColor(0.1, 0.1, 0.1, 1.0)
      .setCompositor({
        shadowsEnabled: true,
        toneMappingEnabled: true,
        exposure: 1.2,
        bloomIntensity: 0.25,
        fxaaEnabled: true,
        iblIntensity: 0.35,
      });

    const sm = root.getSceneManager();
    const rootNode = sm.getRootSceneNode();
    const pivot = rootNode.createChildSceneNode("PivotNode").setPosition(0, 1, 0);
    const cubeNode = pivot
      .createChildSceneNode("CubeNode")
      .setPosition(2, 0, 0)
      .setScale(1.5, 1.5, 1.5);

    const entity = cubeNode.attachNewEntity("HeroCube", 0, 0);
    assert.equal(entity.name, "HeroCube");

    // Spawn 100 instanced cubes sharing mesh 0 and material 0 -> still 1 single instanced draw call.
    const spawned = sm.spawnInstancedGrid(10, 0.75, 0);
    assert.equal(spawned, 100);

    const stats = root.renderOneFrame();
    assert.equal(stats.frameIndex, 1);
    assert.equal(stats.activeNodes, 103);
    assert.equal(stats.instanceCount, 101);
    assert.equal(stats.queuedDrawCalls, 1);
  });

  it("parses classic OGRE .material and DotScene .scene assets", () => {
    const root = new OgreRoot();
    const sm = root.getSceneManager();
    const matCount = sm.loadOgreMaterialScript(`
      material Examples/MetalBox {
        technique {
          pass {
            diffuse 0.7 0.7 0.8 1.0
            specular 1.0 1.0 1.0 64.0
            texture_unit {
              texture checker.png
            }
          }
        }
      }
    `);
    assert.equal(matCount, 1);

    const nodeCount = sm.loadOgreDotSceneXml(`
      <scene formatVersion="1.0">
        <nodes>
          <node name="Tower"><position x="0" y="1" z="0" /></node>
        </nodes>
      </scene>
    `);
    assert.equal(nodeCount, 1);
  });

  it("resolves OgreRoot.create cleanly in headless mode without canvas", async () => {
    const root = await OgreRoot.create({ sceneName: "AsyncHeadless" });
    assert.equal(root.backend, "headless");
    assert.equal(root.renderOneFrame().frameIndex, 1);
  });

  it("mounts and disposes React and Vue adapters cleanly", async () => {
    const fakeCanvas = {
      width: 640,
      height: 360,
      clientWidth: 640,
      clientHeight: 360,
      getContext: () => null,
    } as unknown as HTMLCanvasElement;

    let readyRoot: OgreRoot | null = null;
    const session = mountOgreForReact(fakeCanvas, {
      sceneName: "ReactAdapterTest",
      orbit: false,
      onReady: (r) => {
        readyRoot = r;
      },
    });
    const resolved = await session.ready;
    assert.ok(resolved !== null);
    assert.strictEqual(resolved, readyRoot);
    session.dispose();

    const vueDir = createOgreVueDirective();
    vueDir.mounted(fakeCanvas, { value: { sceneName: "VueAdapterTest", orbit: false } });
    vueDir.beforeUnmount(fakeCanvas);

    assert.equal(supportsOffscreenCanvas(), false);
    assert.equal(await WebXrController.isSupported("immersive-vr"), false);
  });
});
