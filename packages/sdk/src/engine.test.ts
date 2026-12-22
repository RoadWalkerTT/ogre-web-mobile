import assert from "node:assert/strict";
import { describe, it } from "node:test";
import {
  attachOgreWorkerHost,
  createOgreVueDirective,
  InMemoryEngineBridge,
  mountOgreForReact,
  OgreOffscreenWorkerClient,
  supportsOffscreenCanvas,
  WebXrController,
} from "./index.js";
import type {
  OgreWorkerInboundMessage,
  OgreWorkerOutboundMessage,
  WorkerScopeLike,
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

  it("drives attachOgreWorkerHost lifecycle (init, resize, orbit, compositor, debug, stats, dispose)", async () => {
    const outbound: OgreWorkerOutboundMessage[] = [];
    let listener: ((ev: { data: OgreWorkerInboundMessage }) => void) | null = null;
    let rafCb: ((time: number) => void) | null = null;
    let cancelled = false;

    const fakeScope: WorkerScopeLike = {
      postMessage: (msg) => outbound.push(msg),
      addEventListener: (_type, cb) => {
        listener = cb;
      },
      requestAnimationFrame: (cb) => {
        rafCb = cb;
        return 42;
      },
      cancelAnimationFrame: () => {
        cancelled = true;
      },
    };

    attachOgreWorkerHost(fakeScope, {
      loadWebGpuWasm: async () => ({
        default: async () => undefined,
        WasmOgreEngine: Object.assign(
          function () {
            return new InMemoryEngineBridge("WorkerTest", 800, 600);
          } as unknown as new (s: string, w: number, h: number) => InMemoryEngineBridge,
          {
            create_with_canvas: async () => new InMemoryEngineBridge("WorkerCanvas", 800, 600),
            create_with_offscreen_canvas: async () =>
              new InMemoryEngineBridge("WorkerOffscreen", 800, 600),
          }
        ),
      }),
    });

    assert.ok(listener !== null);
    const dispatch = (msg: OgreWorkerInboundMessage) =>
      (listener as (ev: { data: OgreWorkerInboundMessage }) => void)({ data: msg });
    const fakeOffscreen = { width: 800, height: 600 } as unknown as OffscreenCanvas;
    dispatch({
      type: "init",
      canvas: fakeOffscreen,
      width: 800,
      height: 600,
      preferredBackend: "auto",
    });

    await new Promise((r) => setTimeout(r, 10));
    assert.equal(outbound[0]?.type, "ready");
    assert.ok(rafCb !== null);

    dispatch({ type: "resize", width: 1024, height: 576 });
    dispatch({ type: "orbit", deltaYaw: 0.2, deltaPitch: -0.1, zoomDelta: -0.5 });
    dispatch({
      type: "compositor",
      options: {
        shadowsEnabled: true,
        toneMappingEnabled: true,
        exposure: 1.25,
        bloomIntensity: 0.3,
        fxaaEnabled: true,
        iblIntensity: 0.4,
        environment: "sunset",
      },
    });
    dispatch({ type: "debug", wireframeAabb: true, lightGizmos: true });

    for (let i = 1; i <= 15; i++) {
      const cb = rafCb as (t: number) => void;
      cb(i * 16.6);
    }
    assert.ok(outbound.some((m) => m.type === "stats"));

    dispatch({ type: "dispose" });
    assert.equal(cancelled, true);
  });

  it("stops loop immediately when stopRenderingLoop() is called inside onFrame and disposes idempotently", () => {
    let freeCalls = 0;
    const bridge = new InMemoryEngineBridge("LifecycleTest", 640, 360);
    const wrapped = Object.assign(
      Object.create(Object.getPrototypeOf(bridge)),
      bridge,
      {
        free() {
          freeCalls += 1;
        },
      }
    );
    const root = new OgreRoot({ wasmEngine: wrapped });

    let scheduledCount = 0;
    let nextTick: ((time: number) => void) | null = null;
    const origRaf = globalThis.requestAnimationFrame;
    const origCancel = globalThis.cancelAnimationFrame;
    globalThis.requestAnimationFrame = (cb) => {
      scheduledCount += 1;
      nextTick = cb;
      return scheduledCount;
    };
    globalThis.cancelAnimationFrame = () => {};
    try {
      let frameCalls = 0;
      root.startRenderingLoop(() => {
        frameCalls += 1;
        root.stopRenderingLoop();
      });
      assert.equal(scheduledCount, 1);
      assert.ok(nextTick !== null);
      (nextTick as (t: number) => void)(16.6);
      assert.equal(frameCalls, 1);
      // Stopping inside onFrame must NOT schedule another requestAnimationFrame.
      assert.equal(scheduledCount, 1);
    } finally {
      globalThis.requestAnimationFrame = origRaf;
      globalThis.cancelAnimationFrame = origCancel;
    }

    root.dispose();
    root.dispose();
    assert.equal(freeCalls, 1);
  });

  it("forwards orbit and outbound messages through OgreOffscreenWorkerClient", () => {
    const sent: OgreWorkerInboundMessage[] = [];
    let workerListener: ((ev: MessageEvent<OgreWorkerOutboundMessage>) => void) | null = null;
    let terminated = false;

    const fakeWorker = {
      postMessage: (msg: OgreWorkerInboundMessage) => sent.push(msg),
      addEventListener: (
        _type: string,
        cb: (ev: MessageEvent<OgreWorkerOutboundMessage>) => void
      ) => {
        workerListener = cb;
      },
      removeEventListener: () => {
        workerListener = null;
      },
      terminate: () => {
        terminated = true;
      },
    } as unknown as Worker;

    const fakeCanvas = {
      width: 640,
      height: 360,
      transferControlToOffscreen: () => ({ width: 640, height: 360 }),
    } as unknown as HTMLCanvasElement;

    const client = new OgreOffscreenWorkerClient(fakeWorker, fakeCanvas);
    const received: OgreWorkerOutboundMessage[] = [];
    const unsubscribe = client.onMessage((m) => received.push(m));

    client.orbit(0.25, -0.15, -1.0);
    assert.equal(sent[0]?.type, "init");
    assert.deepEqual(sent[1], {
      type: "orbit",
      deltaYaw: 0.25,
      deltaPitch: -0.15,
      zoomDelta: -1.0,
    });

    assert.ok(workerListener !== null);
    (workerListener as (ev: MessageEvent<OgreWorkerOutboundMessage>) => void)({
      data: { type: "ready", backend: "webgpu" },
    } as MessageEvent<OgreWorkerOutboundMessage>);
    assert.equal(received.length, 1);
    assert.equal(received[0]?.type, "ready");

    unsubscribe();
    client.dispose();
    assert.equal(terminated, true);
  });
});
