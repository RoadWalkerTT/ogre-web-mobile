import assert from "node:assert/strict";
import { describe, it } from "node:test";
import {
  attachOgreWorkerHost,
  createOgreVueDirective,
  InMemoryEngineBridge,
  mountOgreForReact,
  mountOgreForVue,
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
  it("can force a complete shadow atlas and ignores unsupported or disposed bridges", () => {
    const calls: boolean[] = [];
    const wasmEngine = Object.assign(new InMemoryEngineBridge("shadow", 640, 360), {
      set_shadow_receiver_culling(value: boolean) { calls.push(value); return true; },
    });
    const unsupported = new OgreRoot();
    assert.equal(unsupported.setShadowReceiverCulling(false), false);
    unsupported.dispose();
    const root = new OgreRoot({ wasmEngine });
    assert.equal(root.setShadowReceiverCulling(false), true);
    assert.equal(root.setShadowReceiverCulling(true), true);
    root.dispose();
    assert.equal(root.setShadowReceiverCulling(false), false);
    assert.deepEqual(calls, [false, true]);
  });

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
      probeWebGpuAdapter: async () => true,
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

  it("bounds the WebGPU loop and ignores a completed fence from an old loop", async () => {
    const completions: Array<() => void> = [];
    const frames: FrameRequestCallback[] = [];
    const queue = { onSubmittedWorkDone: () => new Promise<void>(done => completions.push(done)) };
    const canvas = { getContext: () => ({ getConfiguration: () => ({ device: { queue } }) }) } as unknown as HTMLCanvasElement;
    const wasmEngine = Object.assign(new InMemoryEngineBridge("pacing", 640, 360), {
      backend_name: () => "webgpu",
    });
    const root = new OgreRoot({ canvas, wasmEngine });
    const raf = globalThis.requestAnimationFrame;
    globalThis.requestAnimationFrame = cb => frames.push(cb);
    try {
      const seen: number[] = [];
      root.startRenderingLoop(frame => seen.push(frame.frameIndex));
      frames.shift()!(16);
      frames.shift()!(32);
      assert.equal(frames.length, 0);
      root.stopRenderingLoop();
      root.startRenderingLoop(frame => seen.push(-frame.frameIndex));
      completions.shift()!();
      await new Promise<void>(done => setImmediate(done));
      for (const tick of frames.splice(0)) tick(48);
      assert.deepEqual(seen, [1, 2, -3]);
      root.dispose();
      for (const complete of completions) complete();
      await new Promise<void>(done => setImmediate(done));
      for (const tick of frames) tick(64);
      assert.deepEqual(seen, [1, 2, -3]);
    } finally {
      globalThis.requestAnimationFrame = raf;
      root.dispose();
    }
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

  it("reports headless backend on simulated bridge and rejects webgpu-only when unavailable", async () => {
    // Even if a canvas reports WebGL2 capability, a headless OgreRoot must NOT misreport webgl2.
    const glCapableCanvas = {
      width: 640,
      height: 360,
      clientWidth: 640,
      clientHeight: 360,
      getContext: (kind: string) => (kind === "webgl2" ? {} : null),
    } as unknown as HTMLCanvasElement;

    const simulated = new OgreRoot({ canvas: glCapableCanvas, sceneName: "SimTest" });
    assert.equal(simulated.backend, "headless");
    assert.equal(simulated.isSimulated, true);

    // Explicit `preferredBackend: "webgpu"` must fail cleanly when navigator.gpu is absent,
    // never silently falling back to loadWebGlWasm.
    let webglCalled = false;
    await assert.rejects(
      () =>
        OgreRoot.create({
          canvas: glCapableCanvas,
          preferredBackend: "webgpu",
          loadWebGpuWasm: async () => {
            throw new Error("should not load webgpu bundle without adapter");
          },
          loadWebGlWasm: async () => {
            webglCalled = true;
            throw new Error("should never fall back to webgl2 for webgpu-only");
          },
        }),
      /WebGPU/
    );
    assert.equal(webglCalled, false);
  });

  it("falls back to loadWebGlWasm in Worker auto mode when WebGPU is unavailable or fails", async () => {
    const makeFakeScope = () => {
      const outbound: OgreWorkerOutboundMessage[] = [];
      let listener: ((ev: { data: OgreWorkerInboundMessage }) => void) | null = null;
      const scope: WorkerScopeLike = {
        postMessage: (msg) => outbound.push(msg),
        addEventListener: (_type, cb) => {
          listener = cb;
        },
        requestAnimationFrame: () => 1,
        cancelAnimationFrame: () => {},
      };
      return {
        scope,
        outbound,
        dispatch: (msg: OgreWorkerInboundMessage) =>
          (listener as (ev: { data: OgreWorkerInboundMessage }) => void)({ data: msg }),
      };
    };

    // Case 1: WebGPU adapter probe returns false -> auto directly loads WebGL2 without calling WebGPU.
    const case1 = makeFakeScope();
    let webgpuCalls1 = 0;
    let webglCalls1 = 0;
    let passedBackend1 = "";
    attachOgreWorkerHost(case1.scope, {
      probeWebGpuAdapter: async () => false,
      loadWebGpuWasm: async () => {
        webgpuCalls1 += 1;
        throw new Error("should not call webgpu loader when adapter probe is false");
      },
      loadWebGlWasm: async () => {
        webglCalls1 += 1;
        return {
          default: async () => undefined,
          WasmOgreEngine: Object.assign(
            function () {
              return new InMemoryEngineBridge("FallbackGL", 640, 360);
            } as unknown as new (s: string, w: number, h: number) => InMemoryEngineBridge,
            {
              create_with_canvas: async () => new InMemoryEngineBridge("FallbackGL", 640, 360),
              create_with_offscreen_canvas: async (_c: OffscreenCanvas, _s: string, pref: string) => {
                passedBackend1 = pref;
                const bridge = new InMemoryEngineBridge("FallbackGL", 640, 360);
                bridge.backend_name = () => "webgl2";
                return bridge;
              },
            }
          ),
        };
      },
    });
    case1.dispatch({
      type: "init",
      canvas: { width: 640, height: 360 } as unknown as OffscreenCanvas,
      width: 640,
      height: 360,
      preferredBackend: "auto",
    });
    await new Promise((r) => setTimeout(r, 15));
    assert.equal(webgpuCalls1, 0);
    assert.equal(webglCalls1, 1);
    assert.equal(passedBackend1, "webgl2");
    assert.deepEqual(case1.outbound[0], { type: "ready", backend: "webgl2" });
    case1.dispatch({ type: "dispose" });

    // Case 2: WebGPU adapter probe returns true, but WebGPU loader fails -> auto falls back to WebGL2.
    const case2 = makeFakeScope();
    let webglCalls2 = 0;
    attachOgreWorkerHost(case2.scope, {
      probeWebGpuAdapter: async () => true,
      loadWebGpuWasm: async () => {
        throw new Error("simulated WebGPU bundle init failure");
      },
      loadWebGlWasm: async () => {
        webglCalls2 += 1;
        return {
          default: async () => undefined,
          WasmOgreEngine: Object.assign(
            function () {
              return new InMemoryEngineBridge("FallbackGL2", 640, 360);
            } as unknown as new (s: string, w: number, h: number) => InMemoryEngineBridge,
            {
              create_with_canvas: async () => new InMemoryEngineBridge("FallbackGL2", 640, 360),
              create_with_offscreen_canvas: async () => {
                const bridge = new InMemoryEngineBridge("FallbackGL2", 640, 360);
                bridge.backend_name = () => "webgl2";
                return bridge;
              },
            }
          ),
        };
      },
    });
    case2.dispatch({
      type: "init",
      canvas: { width: 640, height: 360 } as unknown as OffscreenCanvas,
      width: 640,
      height: 360,
      preferredBackend: "auto",
    });
    await new Promise((r) => setTimeout(r, 15));
    assert.equal(webglCalls2, 1);
    assert.deepEqual(case2.outbound[0], { type: "ready", backend: "webgl2" });
    case2.dispatch({ type: "dispose" });
  });

  it("enforces worker host dispose during init, buffers pre-ready messages, and rejects duplicate init", async () => {
    const outbound: OgreWorkerOutboundMessage[] = [];
    let listener: ((ev: { data: OgreWorkerInboundMessage }) => void) | null = null;
    let rafStarted = false;
    let freeCalled = 0;
    let resolveFactory!: (engine: InMemoryEngineBridge) => void;

    const scope: WorkerScopeLike = {
      postMessage: (msg) => outbound.push(msg),
      addEventListener: (_type, cb) => {
        listener = cb;
      },
      requestAnimationFrame: () => {
        rafStarted = true;
        return 7;
      },
      cancelAnimationFrame: () => {},
    };

    attachOgreWorkerHost(scope, {
      probeWebGpuAdapter: async () => true,
      loadWebGpuWasm: async () => ({
        default: async () => undefined,
        WasmOgreEngine: Object.assign(
          function () {
            return new InMemoryEngineBridge("LateInit", 640, 360);
          } as unknown as new (s: string, w: number, h: number) => InMemoryEngineBridge,
          {
            create_with_canvas: async () => new InMemoryEngineBridge("LateInit", 640, 360),
            create_with_offscreen_canvas: () =>
              new Promise<InMemoryEngineBridge>((resolve) => {
                resolveFactory = resolve;
              }),
          }
        ),
      }),
    });

    const dispatch = (msg: OgreWorkerInboundMessage) =>
      (listener as (ev: { data: OgreWorkerInboundMessage }) => void)({ data: msg });
    const fakeCanvas = { width: 640, height: 360 } as unknown as OffscreenCanvas;

    dispatch({ type: "init", canvas: fakeCanvas, width: 640, height: 360 });
    // Duplicate init while initializing must post an error.
    dispatch({ type: "init", canvas: fakeCanvas, width: 640, height: 360 });
    assert.equal(outbound.some((m) => m.type === "error"), true);

    // Wait until create_with_offscreen_canvas is awaiting, then send dispose mid-init.
    await new Promise((r) => setTimeout(r, 10));
    dispatch({ type: "dispose" });

    // Resolve the late-created engine after dispose; host must immediately free it and never post ready.
    const lateEngine = Object.assign(
      Object.create(Object.getPrototypeOf(new InMemoryEngineBridge("LateInit", 640, 360))),
      new InMemoryEngineBridge("LateInit", 640, 360),
      {
        free() {
          freeCalled += 1;
        },
      }
    ) as InMemoryEngineBridge;
    resolveFactory(lateEngine);
    await new Promise((r) => setTimeout(r, 10));

    assert.equal(freeCalled, 1, "late-created engine must be freed when dispose won the race");
    assert.equal(outbound.some((m) => m.type === "ready"), false);
    assert.equal(rafStarted, false);
  });

  it("parses structured JSON ray-pick hits containing pipes, quotes, Unicode, and large handles", () => {
    const bridge = new InMemoryEngineBridge("PickSpecial", 640, 360);
    const root = new OgreRoot({ wasmEngine: bridge });
    const sm = root.getSceneManager();
    const node = sm.getRootSceneNode().createChildSceneNode("PipeNode");
    node.attachNewEntity('Arm|Left"01"|測試', 0, 0);

    const hit = sm.pickEntityAtScreen(0.5, 0.5);
    assert.ok(hit !== null);
    assert.equal(hit.name, 'Arm|Left"01"|測試');
    assert.equal(typeof hit.entityHandle, "bigint");
    assert.ok(hit.entityHandle > 0n);
  });

  it("replaces a tainted WebGPU canvas on late auto fallback, reuses an untouched detached canvas on pre-surface failure, and never falls back on strict webgpu", async () => {
    const origNav = Object.getOwnPropertyDescriptor(globalThis, "navigator");
    Object.defineProperty(globalThis, "navigator", {
      configurable: true,
      value: {
        gpu: {
          requestAdapter: async () => ({}),
        },
      },
    });
    try {
      const initialCanvas = { width: 640, height: 360, id: "initial" } as unknown as HTMLCanvasElement;
      const freshCanvas = { width: 640, height: 360, id: "fresh" } as unknown as HTMLCanvasElement;
      const tainted = new Set<HTMLCanvasElement>();
      let fallbackCanvasRequested = 0;
      let webglReceivedCanvas: HTMLCanvasElement | null = null;

      const root = await OgreRoot.create({
        canvas: initialCanvas,
        preferredBackend: "auto",
        createFallbackCanvas: (failed) => {
          fallbackCanvasRequested += 1;
          assert.strictEqual(failed, initialCanvas);
          return freshCanvas;
        },
        loadWebGpuWasm: async () => ({
          default: async () => undefined,
          WasmOgreEngine: Object.assign(
            function () {
              return new InMemoryEngineBridge("GpuFail", 640, 360);
            } as unknown as new (s: string, w: number, h: number) => InMemoryEngineBridge,
            {
              create_with_canvas: async (c: HTMLCanvasElement) => {
                // Simulate acquiring a WebGPU context before failing (untagged error, like browser injection).
                tainted.add(c);
                throw new Error("simulated post-context WebGPU device init failure");
              },
            }
          ),
        }),
        loadWebGlWasm: async () => ({
          default: async () => undefined,
          WasmOgreEngine: Object.assign(
            function () {
              return new InMemoryEngineBridge("GlOk", 640, 360);
            } as unknown as new (s: string, w: number, h: number) => InMemoryEngineBridge,
            {
              create_with_canvas: async (c: HTMLCanvasElement) => {
                if (tainted.has(c)) {
                  throw new Error("canvas already locked to WebGPU context");
                }
                webglReceivedCanvas = c;
                const b = new InMemoryEngineBridge("GlOk", 640, 360);
                b.backend_name = () => "webgl2";
                return b;
              },
            }
          ),
        }),
      });

      assert.equal(fallbackCanvasRequested, 1);
      assert.strictEqual(webglReceivedCanvas, freshCanvas);
      assert.strictEqual(root.canvas, freshCanvas);
      assert.equal(root.backend, "webgl2");

      // Untouched detached canvas (WebGPU fails BEFORE acquiring context) must reuse the same
      // canvas directly without requiring DOM attachment or createFallbackCanvas.
      const detachedCanvas = { width: 640, height: 360, id: "detached" } as unknown as HTMLCanvasElement;
      let detachedFallbackCalled = false;
      let detachedWebglCanvas: HTMLCanvasElement | null = null;
      const detachedRoot = await OgreRoot.create({
        canvas: detachedCanvas,
        preferredBackend: "auto",
        createFallbackCanvas: () => {
          detachedFallbackCalled = true;
          return freshCanvas;
        },
        loadWebGpuWasm: async () => ({
          default: async () => undefined,
          WasmOgreEngine: Object.assign(
            function () {
              return new InMemoryEngineBridge("GpuPreFail", 640, 360);
            } as unknown as new (s: string, w: number, h: number) => InMemoryEngineBridge,
            {
              create_with_canvas: async () => {
                throw new Error("[pre_surface] adapter request failed before canvas touch");
              },
            }
          ),
        }),
        loadWebGlWasm: async () => ({
          default: async () => undefined,
          WasmOgreEngine: Object.assign(
            function () {
              return new InMemoryEngineBridge("GlDetachedOk", 640, 360);
            } as unknown as new (s: string, w: number, h: number) => InMemoryEngineBridge,
            {
              create_with_canvas: async (c: HTMLCanvasElement) => {
                detachedWebglCanvas = c;
                const b = new InMemoryEngineBridge("GlDetachedOk", 640, 360);
                b.backend_name = () => "webgl2";
                return b;
              },
            }
          ),
        }),
      });
      assert.equal(detachedFallbackCalled, false);
      assert.strictEqual(detachedWebglCanvas, detachedCanvas);
      assert.strictEqual(detachedRoot.canvas, detachedCanvas);
      assert.equal(detachedRoot.backend, "webgl2");

      // Strict "webgpu" must reject without calling createFallbackCanvas or loadWebGlWasm.
      let strictFallbackCalled = false;
      let strictWebglCalled = false;
      await assert.rejects(
        () =>
          OgreRoot.create({
            canvas: initialCanvas,
            preferredBackend: "webgpu",
            createFallbackCanvas: () => {
              strictFallbackCalled = true;
              return freshCanvas;
            },
            loadWebGpuWasm: async () => ({
              default: async () => undefined,
              WasmOgreEngine: Object.assign(
                function () {
                  return new InMemoryEngineBridge("GpuFail", 640, 360);
                } as unknown as new (s: string, w: number, h: number) => InMemoryEngineBridge,
                {
                  create_with_canvas: async () => {
                    throw new Error("strict WebGPU failure");
                  },
                }
              ),
            }),
            loadWebGlWasm: async () => {
              strictWebglCalled = true;
              throw new Error("must not call webgl");
            },
          }),
        /strict WebGPU failure/
      );
      assert.equal(strictFallbackCalled, false);
      assert.equal(strictWebglCalled, false);
    } finally {
      if (origNav) {
        Object.defineProperty(globalThis, "navigator", origNav);
      } else {
        delete (globalThis as Record<string, unknown>).navigator;
      }
    }
  });

  it("recovers Worker late WebGPU post-context failure via fallback_required + fresh canvas transfer", async () => {
    const outbound: OgreWorkerOutboundMessage[] = [];
    const clientListeners: ((ev: MessageEvent<OgreWorkerOutboundMessage>) => void)[] = [];
    let hostListener: ((ev: { data: OgreWorkerInboundMessage }) => void) | null = null;
    const seenCanvases: OffscreenCanvas[] = [];
    const taintedOffscreen = new Set<OffscreenCanvas>();

    const hostScope: WorkerScopeLike = {
      postMessage: (msg) => {
        outbound.push(msg);
        for (const l of [...clientListeners]) {
          l({ data: msg } as MessageEvent<OgreWorkerOutboundMessage>);
        }
      },
      addEventListener: (_t, cb) => {
        hostListener = cb;
      },
      requestAnimationFrame: () => 1,
      cancelAnimationFrame: () => {},
    };

    attachOgreWorkerHost(hostScope, {
      probeWebGpuAdapter: async () => true,
      loadWebGpuWasm: async () => ({
        default: async () => undefined,
        WasmOgreEngine: Object.assign(
          function () {
            return new InMemoryEngineBridge("WorkerGpuFail", 640, 360);
          } as unknown as new (s: string, w: number, h: number) => InMemoryEngineBridge,
          {
            create_with_canvas: async () => new InMemoryEngineBridge("unused", 640, 360),
            create_with_offscreen_canvas: async (c: OffscreenCanvas) => {
              seenCanvases.push(c);
              taintedOffscreen.add(c);
              throw new Error("[post_surface] WebGPU surface config failed after acquiring context");
            },
          }
        ),
      }),
      loadWebGlWasm: async () => ({
        default: async () => undefined,
        WasmOgreEngine: Object.assign(
          function () {
            return new InMemoryEngineBridge("WorkerGlOk", 640, 360);
          } as unknown as new (s: string, w: number, h: number) => InMemoryEngineBridge,
          {
            create_with_canvas: async () => new InMemoryEngineBridge("unused", 640, 360),
            create_with_offscreen_canvas: async (c: OffscreenCanvas) => {
              if (taintedOffscreen.has(c)) {
                throw new Error("OffscreenCanvas already locked to WebGPU context");
              }
              seenCanvases.push(c);
              const b = new InMemoryEngineBridge("WorkerGlOk", 640, 360);
              b.backend_name = () => "webgl2";
              return b;
            },
          }
        ),
      }),
    });

    const fakeWorker = {
      postMessage: (msg: OgreWorkerInboundMessage) => {
        hostListener?.({ data: msg });
      },
      addEventListener: (
        _t: string,
        cb: (ev: MessageEvent<OgreWorkerOutboundMessage>) => void
      ) => {
        clientListeners.push(cb);
      },
      removeEventListener: (
        _t: string,
        cb: (ev: MessageEvent<OgreWorkerOutboundMessage>) => void
      ) => {
        const idx = clientListeners.indexOf(cb);
        if (idx >= 0) clientListeners.splice(idx, 1);
      },
      terminate: () => {},
    } as unknown as Worker;

    const offscreen1 = { width: 640, height: 360, tag: "first" } as unknown as OffscreenCanvas;
    const offscreen2 = { width: 640, height: 360, tag: "fresh" } as unknown as OffscreenCanvas;
    const canvas1 = {
      width: 640,
      height: 360,
      transferControlToOffscreen: () => offscreen1,
    } as unknown as HTMLCanvasElement;
    const canvas2 = {
      width: 640,
      height: 360,
      transferControlToOffscreen: () => offscreen2,
    } as unknown as HTMLCanvasElement;

    const client = new OgreOffscreenWorkerClient(fakeWorker, canvas1, {
      preferredBackend: "auto",
      recreateCanvas: () => canvas2,
    });

    await new Promise((r) => setTimeout(r, 30));
    assert.equal(outbound.some((m) => m.type === "fallback_required"), true);
    assert.equal(
      outbound.some((m) => m.type === "ready" && m.backend === "webgl2"),
      true
    );
    assert.equal(seenCanvases.length, 2);
    assert.strictEqual(seenCanvases[0], offscreen1);
    assert.strictEqual(seenCanvases[1], offscreen2);
    assert.strictEqual(client.getCanvas(), canvas2);
    client.dispose();
  });

  it("commits Worker buffered operations transactionally and recovers cleanly on buffered error", async () => {
    const outbound: OgreWorkerOutboundMessage[] = [];
    let listener: ((ev: { data: OgreWorkerInboundMessage }) => void) | null = null;
    let rafStarted = false;
    let freeCount = 0;
    let attempt = 0;
    let resolveFactory!: (engine: InMemoryEngineBridge) => void;

    const scope: WorkerScopeLike = {
      postMessage: (msg) => outbound.push(msg),
      addEventListener: (_t, cb) => {
        listener = cb;
      },
      requestAnimationFrame: () => {
        rafStarted = true;
        return 11;
      },
      cancelAnimationFrame: () => {},
    };

    attachOgreWorkerHost(scope, {
      probeWebGpuAdapter: async () => true,
      loadWebGpuWasm: async () => ({
        default: async () => undefined,
        WasmOgreEngine: Object.assign(
          function () {
            return new InMemoryEngineBridge("TxWorker", 640, 360);
          } as unknown as new (s: string, w: number, h: number) => InMemoryEngineBridge,
          {
            create_with_canvas: async () => new InMemoryEngineBridge("TxWorker", 640, 360),
            create_with_offscreen_canvas: () => {
              attempt += 1;
              if (attempt === 1) {
                return new Promise<InMemoryEngineBridge>((resolve) => {
                  resolveFactory = resolve;
                });
              }
              return Promise.resolve(new InMemoryEngineBridge("TxWorkerRetryOk", 640, 360));
            },
          }
        ),
      }),
    });

    const dispatch = (msg: OgreWorkerInboundMessage) =>
      (listener as (ev: { data: OgreWorkerInboundMessage }) => void)({ data: msg });
    const fakeCanvas = { width: 640, height: 360 } as unknown as OffscreenCanvas;

    dispatch({ type: "init", canvas: fakeCanvas, width: 640, height: 360 });
    dispatch({ type: "resize", width: 1024, height: 768 });
    await new Promise((r) => setTimeout(r, 10));

    const throwingEngine = Object.assign(
      Object.create(Object.getPrototypeOf(new InMemoryEngineBridge("BadResize", 640, 360))),
      new InMemoryEngineBridge("BadResize", 640, 360),
      {
        resize() {
          throw new Error("buffered resize boom");
        },
        free() {
          freeCount += 1;
        },
      }
    ) as InMemoryEngineBridge;
    resolveFactory(throwingEngine);
    await new Promise((r) => setTimeout(r, 15));

    assert.equal(freeCount, 1, "failed buffered op must free candidate engine exactly once");
    assert.equal(outbound.filter((m) => m.type === "ready").length, 0);
    assert.equal(outbound.filter((m) => m.type === "error").length, 1);
    assert.equal(rafStarted, false);

    // Host must have returned to idle so a fresh retry init succeeds cleanly.
    dispatch({ type: "init", canvas: fakeCanvas, width: 640, height: 360 });
    await new Promise((r) => setTimeout(r, 15));
    assert.equal(outbound.filter((m) => m.type === "ready").length, 1);
    assert.equal(rafStarted, true);
    dispatch({ type: "dispose" });
  });

  it("enforces strictTextures for missing decoder, malformed metadata, zero textures, and decoded pixel budget", async () => {
    const baseBridge = new InMemoryEngineBridge("StrictTexTest", 640, 360);
    let pendingCount = 1;
    let pendingReady = false;
    let pendingMeta = "2|image/png|1";
    let pendingBytes = new Uint8Array([0x89, 0x50, 0x4e, 0x47]);

    const bridge = Object.assign(
      Object.create(Object.getPrototypeOf(baseBridge)),
      baseBridge,
      {
        instantiate_gltf_bytes: () => {
          pendingReady = true;
          return 1;
        },
        pending_embedded_image_count: () => (pendingReady ? pendingCount : 0),
        pending_embedded_image_meta: () => pendingMeta,
        pending_embedded_image_bytes: () => pendingBytes,
        clear_pending_embedded_images: () => {
          if (pendingReady) pendingCount = 0;
          pendingReady = false;
        },
      }
    ) as InMemoryEngineBridge;

    const root = new OgreRoot({ wasmEngine: bridge });
    const sm = root.getSceneManager();

    // 1) Missing decoder (Node without createImageBitmap) + strictTextures: true MUST reject.
    const errors1: number[] = [];
    await assert.rejects(
      () =>
        sm.loadGltfWithTextures(new Uint8Array([1, 2, 3]), undefined, {
          strictTextures: true,
          onTextureError: (id) => errors1.push(id),
        }),
      /unavailable/
    );
    assert.deepEqual(errors1, [2]);

    // 2) Zero embedded textures + strictTextures: true MUST succeed with zero error callbacks.
    pendingCount = 0;
    const errors2: number[] = [];
    const countZero = await sm.loadGltfWithTextures(new Uint8Array([1, 2, 3]), undefined, {
      strictTextures: true,
      onTextureError: (id) => errors2.push(id),
    });
    assert.equal(countZero, 1);
    assert.equal(errors2.length, 0);

    // 3) Malformed metadata + strictTextures: true MUST reject and invoke onTextureError.
    pendingCount = 1;
    pendingMeta = "bad_meta_without_separators";
    const errors3: number[] = [];
    await assert.rejects(
      () =>
        sm.loadGltfWithTextures(new Uint8Array([1, 2, 3]), undefined, {
          strictTextures: true,
          onTextureError: (id) => errors3.push(id),
        }),
      /Failed to decode embedded glTF textures/
    );
    assert.deepEqual(errors3, [-1]);

    // 4) Unknown-format decoded bitmap exceeding pixel budget rejects cleanly and closes bitmap.
    const origCreateBitmap = (globalThis as Record<string, unknown>).createImageBitmap;
    const origOffscreen = (globalThis as Record<string, unknown>).OffscreenCanvas;
    let bitmapClosed = false;
    let decodeCalls = 0;
    const makePngHeader = (w: number, h: number) => {
      const buf = new Uint8Array(24);
      buf.set([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a], 0);
      buf.set([0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52], 8);
      const dv = new DataView(buf.buffer);
      dv.setUint32(16, w, false);
      dv.setUint32(20, h, false);
      return buf;
    };
    try {
      (globalThis as Record<string, unknown>).createImageBitmap = async () => {
        decodeCalls++;
        return {
          width: 8,
          height: 8,
          close: () => {
            bitmapClosed = true;
          },
        };
      };
      (globalThis as Record<string, unknown>).OffscreenCanvas = class FakeCanvas {
        getContext() {
          return {
            drawImage: () => {},
            getImageData: () => ({ data: new Uint8ClampedArray(8 * 8 * 4) }),
          };
        }
      };
      // 4a) Unknown-format image rejects fail-closed BEFORE createImageBitmap by default.
      pendingCount = 1;
      pendingMeta = "2|image/x-custom|1";
      pendingBytes = new Uint8Array([1, 2, 3, 4]);
      await assert.rejects(
        () =>
          sm.loadGltfWithTextures(new Uint8Array([1, 2, 3]), undefined, {
            strictTextures: true,
            maxDecodedTexturePixels: 16,
          }),
        /Unsupported or unprobed image format/
      );
      assert.equal(decodeCalls, 0, "unknown image format must fail closed before decode by default");

      // 4b) Explicit allowUnknownImageFormats: true decodes, enforces pixel budget, and closes bitmap.
      pendingCount = 1;
      pendingMeta = "2|image/x-custom|1";
      pendingBytes = new Uint8Array([1, 2, 3, 4]);
      await assert.rejects(
        () =>
          sm.loadGltfWithTextures(new Uint8Array([1, 2, 3]), undefined, {
            strictTextures: true,
            allowUnknownImageFormats: true,
            maxDecodedTexturePixels: 16,
          }),
        /exceeds decoded pixel budget/
      );
      assert.equal(bitmapClosed, true);
      assert.equal(decodeCalls, 1);

      // 5) Forged PNG header declaring 16384x16384, single-edge > maxTextureDimension (8192x1),
      //    and truncated/corrupt image/png header ALL reject BEFORE createImageBitmap is ever called.
      decodeCalls = 0;
      pendingCount = 1;
      pendingMeta = "3|image/png|1";
      pendingBytes = makePngHeader(16_384, 16_384);
      await assert.rejects(
        () =>
          sm.loadGltfWithTextures(new Uint8Array([1, 2, 3]), undefined, {
            strictTextures: true,
          }),
        /exceeds decoded pixel budget before decode/
      );
      assert.equal(decodeCalls, 0, "PNG decompression bomb must reject before createImageBitmap");

      pendingCount = 1;
      pendingMeta = "4|image/png|1";
      pendingBytes = makePngHeader(8_192, 1);
      await assert.rejects(
        () =>
          sm.loadGltfWithTextures(new Uint8Array([1, 2, 3]), undefined, {
            strictTextures: true,
            maxTextureDimension: 4096,
          }),
        /exceeds decoded pixel budget before decode/
      );
      assert.equal(decodeCalls, 0, "oversized single dimension must reject before createImageBitmap");

      pendingCount = 1;
      pendingMeta = "5|image/png|1";
      pendingBytes = new Uint8Array([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a]);
      await assert.rejects(
        () =>
          sm.loadGltfWithTextures(new Uint8Array([1, 2, 3]), undefined, {
            strictTextures: true,
          }),
        /Corrupt or truncated image header/
      );
      assert.equal(decodeCalls, 0, "corrupt PNG header must fail closed before createImageBitmap");

      // 6) Shared cumulative decoded texture residency budget across sequential imports.
      (globalThis as Record<string, unknown>).createImageBitmap = async () => ({
        width: 4,
        height: 4,
        close: () => {},
      });
      pendingCount = 1;
      pendingMeta = "2|image/png|1";
      pendingBytes = makePngHeader(4, 4); // 64 decoded bytes
      await sm.loadGltfWithTextures(new Uint8Array([1, 2, 3]), undefined, {
        strictTextures: true,
        maxTotalDecodedTextureBytes: 96,
      });
      pendingCount = 1;
      pendingMeta = "3|image/png|1";
      pendingBytes = makePngHeader(4, 4); // 64 + 64 = 128 > 96 -> rejected across imports!
      await assert.rejects(
        () =>
          sm.loadGltfWithTextures(new Uint8Array([1, 2, 3]), undefined, {
            strictTextures: true,
            maxTotalDecodedTextureBytes: 96,
          }),
        /exceeds decoded pixel budget before decode/
      );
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

  it("rebinds React and Vue adapters (pick, orbit, resize, teardown, and DOM restore) to replacement fallback canvas", async () => {
    type Listener = (ev: Record<string, unknown>) => void;
    interface FakeCanvasNode {
      id: string;
      className: string;
      style: { cssText: string };
      width: number;
      height: number;
      clientWidth: number;
      clientHeight: number;
      parentNode: FakeParentNode | null;
      listeners: Map<string, Set<Listener>>;
      addEventListener: (type: string, cb: Listener) => void;
      removeEventListener: (type: string, cb: Listener) => void;
      dispatch: (type: string, ev: Record<string, unknown>) => void;
      getBoundingClientRect: () => { left: number; top: number; width: number; height: number };
      setPointerCapture: () => void;
    }
    interface FakeParentNode {
      child: FakeCanvasNode;
      replaceChild: (fresh: FakeCanvasNode, old: FakeCanvasNode) => FakeCanvasNode;
    }

    const makeFakeCanvas = (id: string, parent: FakeParentNode | null): FakeCanvasNode => {
      const listeners = new Map<string, Set<Listener>>();
      const node: FakeCanvasNode = {
        id,
        className: "ogre-viewport",
        style: { cssText: "" },
        width: 640,
        height: 360,
        clientWidth: 640,
        clientHeight: 360,
        parentNode: parent,
        listeners,
        addEventListener(type, cb) {
          let set = listeners.get(type);
          if (!set) {
            set = new Set();
            listeners.set(type, set);
          }
          set.add(cb);
        },
        removeEventListener(type, cb) {
          listeners.get(type)?.delete(cb);
        },
        dispatch(type, ev) {
          for (const cb of [...(listeners.get(type) ?? [])]) {
            cb(ev);
          }
        },
        getBoundingClientRect: () => ({ left: 0, top: 0, width: node.clientWidth, height: node.clientHeight }),
        setPointerCapture: () => {},
      };
      return node;
    };

    const origNav = Object.getOwnPropertyDescriptor(globalThis, "navigator");
    const origDoc = Object.getOwnPropertyDescriptor(globalThis, "document");
    const origRo = Object.getOwnPropertyDescriptor(globalThis, "ResizeObserver");
    const origRaf = Object.getOwnPropertyDescriptor(globalThis, "requestAnimationFrame");
    const origCaf = Object.getOwnPropertyDescriptor(globalThis, "cancelAnimationFrame");

    let createdFreshCount = 0;
    const observedTargets: FakeCanvasNode[] = [];
    const roCallbacks: (() => void)[] = [];

    Object.defineProperty(globalThis, "navigator", {
      configurable: true,
      value: { gpu: { requestAdapter: async () => ({}) } },
    });
    Object.defineProperty(globalThis, "document", {
      configurable: true,
      value: {
        createElement: (tag: string) => {
          assert.equal(tag, "canvas");
          createdFreshCount += 1;
          return makeFakeCanvas(`fresh-${createdFreshCount}`, null);
        },
      },
    });
    Object.defineProperty(globalThis, "ResizeObserver", {
      configurable: true,
      value: class FakeResizeObserver {
        cb: () => void;
        constructor(cb: () => void) {
          this.cb = cb;
          roCallbacks.push(cb);
        }
        observe(el: FakeCanvasNode) {
          observedTargets.push(el);
        }
        disconnect() {}
      },
    });
    Object.defineProperty(globalThis, "requestAnimationFrame", {
      configurable: true,
      value: () => 1,
    });
    Object.defineProperty(globalThis, "cancelAnimationFrame", {
      configurable: true,
      value: () => {},
    });

    try {
      const runAdapterScenario = async (kind: "react" | "vue") => {
        const parent: FakeParentNode = {
          child: null as unknown as FakeCanvasNode,
          replaceChild(fresh, old) {
            assert.strictEqual(parent.child, old);
            old.parentNode = null;
            fresh.parentNode = parent;
            parent.child = fresh;
            return old;
          },
        };
        const initial = makeFakeCanvas(`${kind}-initial`, parent);
        parent.child = initial;

        const tainted = new Set<unknown>();
        const replacedPairs: [HTMLCanvasElement, HTMLCanvasElement][] = [];
        let picks = 0;
        let lastResized: [number, number] | null = null;
        let lastBridge: InMemoryEngineBridge | null = null;

        const mountFn = kind === "react" ? mountOgreForReact : mountOgreForVue;
        const session = mountFn(initial as unknown as HTMLCanvasElement, {
          preferredBackend: "auto",
          onCanvasReplaced: (fresh, old) => replacedPairs.push([fresh, old]),
          onPick: (hit) => {
            if (hit) picks += 1;
          },
          loadWebGpuWasm: async () => ({
            default: async () => undefined,
            WasmOgreEngine: Object.assign(
              function () {
                return new InMemoryEngineBridge("Fail", 640, 360);
              } as unknown as new (s: string, w: number, h: number) => InMemoryEngineBridge,
              {
                create_with_canvas: async (c: HTMLCanvasElement) => {
                  tainted.add(c);
                  throw new Error("WebGPU late device failure after context acquisition");
                },
              }
            ),
          }),
          loadWebGlWasm: async () => ({
            default: async () => undefined,
            WasmOgreEngine: Object.assign(
              function () {
                return new InMemoryEngineBridge("GlAdapter", 640, 360);
              } as unknown as new (s: string, w: number, h: number) => InMemoryEngineBridge,
              {
                create_with_canvas: async (c: HTMLCanvasElement) => {
                  if (tainted.has(c)) {
                    throw new Error("canvas locked in WebGPU mode");
                  }
                  const b = new InMemoryEngineBridge("GlAdapter", 640, 360);
                  b.backend_name = () => "webgl2";
                  b.resize = (w, h) => {
                    lastResized = [w, h];
                  };
                  const n = b.create_child_scene_node(b.root_scene_node(), "Target");
                  b.create_entity_and_attach("TargetCube", 0, 0, n);
                  lastBridge = b;
                  return b;
                },
              }
            ),
          }),
        });

        const root = await session.ready;
        assert.ok(root !== null);
        assert.equal(root.backend, "webgl2");
        assert.equal(replacedPairs.length, 1);
        const active = session.canvas as unknown as FakeCanvasNode;
        assert.notStrictEqual(active, initial);
        assert.strictEqual(parent.child, active);
        assert.strictEqual(initial.parentNode, null);
        assert.strictEqual(observedTargets[observedTargets.length - 1], active);

        // Old detached canvas MUST NOT receive pick events; active replacement canvas MUST!
        initial.dispatch("pointerdown", { clientX: 320, clientY: 180, pointerId: 1 });
        initial.dispatch("pointerup", { clientX: 320, clientY: 180, pointerId: 1 });
        assert.equal(picks, 0, `${kind}: detached old canvas must not trigger onPick`);

        active.dispatch("pointerdown", { clientX: 320, clientY: 180, pointerId: 2 });
        active.dispatch("pointerup", { clientX: 320, clientY: 180, pointerId: 2 });
        assert.equal(picks, 1, `${kind}: active fallback canvas must trigger onPick`);

        // Orbit drag on active canvas updates camera position.
        const camBefore = lastBridge!.getCameraState().position.slice();
        active.dispatch("pointerdown", { clientX: 100, clientY: 100, pointerId: 3 });
        active.dispatch("pointermove", { clientX: 200, clientY: 140, pointerId: 3 });
        active.dispatch("pointerup", { clientX: 200, clientY: 140, pointerId: 3 });
        assert.notDeepEqual(lastBridge!.getCameraState().position, camBefore);

        // ResizeObserver targets active canvas and propagates dimensions to root.resize.
        active.clientWidth = 800;
        active.clientHeight = 500;
        roCallbacks[roCallbacks.length - 1]!();
        assert.deepEqual(lastResized, [800, 500]);

        // Dispose detaches listeners from active canvas, restores original node under default DOM swap,
        // and notifies onCanvasReplaced so host refs stay synced with the restored original canvas.
        session.dispose();
        assert.strictEqual(parent.child, initial);
        assert.strictEqual(initial.parentNode, parent);
        assert.strictEqual(session.canvas as unknown, initial);
        assert.equal(replacedPairs.length, 2);
        assert.strictEqual(replacedPairs[1]![0] as unknown, initial);
        assert.strictEqual(replacedPairs[1]![1] as unknown, active);
        active.dispatch("pointerdown", { clientX: 320, clientY: 180, pointerId: 4 });
        active.dispatch("pointerup", { clientX: 320, clientY: 180, pointerId: 4 });
        assert.equal(picks, 1, `${kind}: disposed active canvas must not fire onPick`);
      };

      await runAdapterScenario("react");
      await runAdapterScenario("vue");

      // Dual WebGPU + WebGL 2 failure, onReady throwing, mid-init dispose, StrictMode remount,
      // and tainted restored canvas retry safety for both React and Vue mount helpers.
      for (const kind of ["react", "vue"] as const) {
        const mountFn = kind === "react" ? mountOgreForReact : mountOgreForVue;
        const parent: FakeParentNode = {
          child: null as unknown as FakeCanvasNode,
          replaceChild(fresh, old) {
            assert.strictEqual(parent.child, old);
            old.parentNode = null;
            fresh.parentNode = parent;
            parent.child = fresh;
            return old;
          },
        };
        const initial = makeFakeCanvas(`${kind}-dualfail`, parent);
        parent.child = initial;

        // 1) Both WebGPU (post_surface) and replacement WebGL 2 fail: original canvas MUST be
        //    restored transactionally with zero stranded replacement nodes and zero onCanvasReplaced calls.
        const dualErrors: unknown[] = [];
        const dualReplaced: unknown[] = [];
        const dualSession = mountFn(initial as unknown as HTMLCanvasElement, {
          preferredBackend: "auto",
          onCanvasReplaced: (n, o) => dualReplaced.push([n, o]),
          onError: (e) => dualErrors.push(e),
          loadWebGpuWasm: async () => ({
            default: async () => undefined,
            WasmOgreEngine: Object.assign(
              function () {
                return new InMemoryEngineBridge("GpuFail", 640, 360);
              } as unknown as new (s: string, w: number, h: number) => InMemoryEngineBridge,
              {
                create_with_canvas: async () => {
                  throw new Error("[post_surface] WebGPU surface config failed");
                },
              }
            ),
          }),
          loadWebGlWasm: async () => ({
            default: async () => undefined,
            WasmOgreEngine: Object.assign(
              function () {
                return new InMemoryEngineBridge("GlFail", 640, 360);
              } as unknown as new (s: string, w: number, h: number) => InMemoryEngineBridge,
              {
                create_with_canvas: async () => {
                  throw new Error("replacement GL init failed");
                },
              }
            ),
          }),
        });

        assert.equal(await dualSession.ready, null);
        assert.equal(dualErrors.length, 1);
        assert.equal(dualReplaced.length, 0);
        assert.strictEqual(parent.child, initial, `${kind}: original canvas must be restored on dual failure`);
        assert.strictEqual(initial.parentNode, parent);
        assert.strictEqual(dualSession.canvas as unknown, initial);
        dualSession.dispose();
        assert.strictEqual(parent.child, initial);

        // 2) Retrying WebGL 2 on that restored WebGPU-tainted canvas MUST replace it rather than
        //    reusing the tainted canvas for a different context mode!
        const webglSawCanvases: unknown[] = [];
        const retrySession = mountFn(initial as unknown as HTMLCanvasElement, {
          preferredBackend: "webgl2",
          loadWebGlWasm: async () => ({
            default: async () => undefined,
            WasmOgreEngine: Object.assign(
              function () {
                return new InMemoryEngineBridge("GlRetry", 640, 360);
              } as unknown as new (s: string, w: number, h: number) => InMemoryEngineBridge,
              {
                create_with_canvas: async (c: HTMLCanvasElement) => {
                  webglSawCanvases.push(c);
                  const b = new InMemoryEngineBridge("GlRetry", 640, 360);
                  b.backend_name = () => "webgl2";
                  return b;
                },
              }
            ),
          }),
        });
        const retryRoot = await retrySession.ready;
        assert.ok(retryRoot !== null);
        assert.equal(webglSawCanvases.length, 1);
        assert.notStrictEqual(
          webglSawCanvases[0],
          initial,
          `${kind}: restored WebGPU-tainted canvas must not be reused directly for WebGL 2`
        );
        retrySession.dispose();
        assert.strictEqual(parent.child, initial);

        // 3) onReady throwing after default DOM swap MUST dispose created root, detach listeners,
        //    restore original canvas, and notify ref owner.
        const freshInit = makeFakeCanvas(`${kind}-onready-throw`, parent);
        parent.child = freshInit;
        let freedCount = 0;
        const onReadySwapLog: [unknown, unknown][] = [];
        const onReadyErrors: unknown[] = [];
        const throwSession = mountFn(freshInit as unknown as HTMLCanvasElement, {
          preferredBackend: "auto",
          onCanvasReplaced: (n, o) => onReadySwapLog.push([n, o]),
          onReady: () => {
            throw new Error("host onReady boom");
          },
          onError: (e) => onReadyErrors.push(e),
          loadWebGpuWasm: async () => ({
            default: async () => undefined,
            WasmOgreEngine: Object.assign(
              function () {
                return new InMemoryEngineBridge("Gpu", 640, 360);
              } as unknown as new (s: string, w: number, h: number) => InMemoryEngineBridge,
              {
                create_with_canvas: async () => {
                  throw new Error("[post_surface] WebGPU failed");
                },
              }
            ),
          }),
          loadWebGlWasm: async () => ({
            default: async () => undefined,
            WasmOgreEngine: Object.assign(
              function () {
                return new InMemoryEngineBridge("GlOk", 640, 360);
              } as unknown as new (s: string, w: number, h: number) => InMemoryEngineBridge,
              {
                create_with_canvas: async () => {
                  const b = new InMemoryEngineBridge("GlOk", 640, 360);
                  b.backend_name = () => "webgl2";
                  b.free = () => {
                    freedCount += 1;
                  };
                  return b;
                },
              }
            ),
          }),
        });
        assert.equal(await throwSession.ready, null);
        assert.equal(freedCount, 1, `${kind}: onReady throw must dispose created OgreRoot`);
        assert.equal(onReadyErrors.length, 1);
        assert.strictEqual(parent.child, freshInit, `${kind}: onReady throw must restore original canvas`);
        assert.strictEqual(throwSession.canvas as unknown, freshInit);
        assert.equal(onReadySwapLog.length, 2, `${kind}: ref owner must be notified on swap and restore`);
        assert.strictEqual(onReadySwapLog[1]![0], freshInit);

        // 4) StrictMode-style mount -> immediate dispose mid-init -> remount leaves zero orphans/leaks.
        const smCanvas = makeFakeCanvas(`${kind}-strictmode`, parent);
        parent.child = smCanvas;
        let resolveFirstGl!: (b: InMemoryEngineBridge) => void;
        let glAttempt = 0;
        let smFreed = 0;
        const makeLoaders = () => ({
          preferredBackend: "auto" as const,
          loadWebGpuWasm: async () => ({
            default: async () => undefined,
            WasmOgreEngine: Object.assign(
              function () {
                return new InMemoryEngineBridge("Gpu", 640, 360);
              } as unknown as new (s: string, w: number, h: number) => InMemoryEngineBridge,
              {
                create_with_canvas: async () => {
                  throw new Error("[post_surface] WebGPU failed");
                },
              }
            ),
          }),
          loadWebGlWasm: async () => ({
            default: async () => undefined,
            WasmOgreEngine: Object.assign(
              function () {
                return new InMemoryEngineBridge("GlSm", 640, 360);
              } as unknown as new (s: string, w: number, h: number) => InMemoryEngineBridge,
              {
                create_with_canvas: () => {
                  glAttempt += 1;
                  const b = new InMemoryEngineBridge("GlSm", 640, 360);
                  b.backend_name = () => "webgl2";
                  b.free = () => {
                    smFreed += 1;
                  };
                  if (glAttempt === 1) {
                    return new Promise<InMemoryEngineBridge>((r) => {
                      resolveFirstGl = r;
                    });
                  }
                  return Promise.resolve(b);
                },
              }
            ),
          }),
        });

        const s1 = mountFn(smCanvas as unknown as HTMLCanvasElement, makeLoaders());
        await new Promise((r) => setTimeout(r, 10));
        // Unmount before s1 resolves (StrictMode first unmount)
        s1.dispose();
        const b1 = new InMemoryEngineBridge("GlSm1", 640, 360);
        b1.backend_name = () => "webgl2";
        b1.free = () => {
          smFreed += 1;
        };
        resolveFirstGl(b1);
        assert.equal(await s1.ready, null);
        assert.equal(smFreed, 1, `${kind}: mid-init disposed root must be freed`);
        assert.strictEqual(parent.child, smCanvas, `${kind}: mid-init dispose must restore original canvas`);

        // StrictMode second mount on restored canvas succeeds cleanly on a fresh replacement canvas.
        const s2 = mountFn(smCanvas as unknown as HTMLCanvasElement, makeLoaders());
        const r2 = await s2.ready;
        assert.ok(r2 !== null);
        assert.notStrictEqual(parent.child, smCanvas);
        s2.dispose();
        assert.equal(smFreed, 2);
        assert.strictEqual(parent.child, smCanvas);
      }
    } finally {
      if (origNav) Object.defineProperty(globalThis, "navigator", origNav);
      else delete (globalThis as Record<string, unknown>).navigator;
      if (origDoc) Object.defineProperty(globalThis, "document", origDoc);
      else delete (globalThis as Record<string, unknown>).document;
      if (origRo) Object.defineProperty(globalThis, "ResizeObserver", origRo);
      else delete (globalThis as Record<string, unknown>).ResizeObserver;
      if (origRaf) Object.defineProperty(globalThis, "requestAnimationFrame", origRaf);
      else delete (globalThis as Record<string, unknown>).requestAnimationFrame;
      if (origCaf) Object.defineProperty(globalThis, "cancelAnimationFrame", origCaf);
      else delete (globalThis as Record<string, unknown>).cancelAnimationFrame;
    }
  });
  it("forwards import ownership and rolls back before host texture error callbacks", async () => {
    const bridge = new InMemoryEngineBridge("OwnedTextures", 320, 180);
    const instantiate = bridge.instantiate_gltf_bytes.bind(bridge);
    let pending = false;
    let meta = "2|image/png|1";
    const header = new Uint8Array(24);
    header.set([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]);
    header.set([0, 0, 0, 13, 0x49, 0x48, 0x44, 0x52], 8);
    new DataView(header.buffer).setUint32(16, 1);
    new DataView(header.buffer).setUint32(20, 1);
    bridge.instantiate_gltf_bytes = (parent, bytes) => {
      const count = instantiate(parent, bytes);
      pending = true;
      return count;
    };
    bridge.pending_embedded_image_count = () => (pending ? 1 : 0);
    bridge.pending_embedded_image_meta = () => meta;
    bridge.pending_embedded_image_bytes = () => header;
    bridge.clear_pending_embedded_images = () => { pending = false; };
    let unsafeCalls = 0;
    const replace = bridge.replace_texture_rgba.bind(bridge);
    bridge.replace_texture_rgba = () => { unsafeCalls += 1; };
    const ownedIds: bigint[] = [];
    bridge.replace_gltf_import_texture_rgba = (importId, id, width, height, rgba, srgb) => {
      ownedIds.push(importId);
      assert.equal(id, 2);
      replace(id, width, height, rgba, srgb);
    };
    const root = new OgreRoot({ wasmEngine: bridge });
    const sm = root.getSceneManager();
    const globals = globalThis as Record<string, unknown>;
    const originalBitmap = globals.createImageBitmap;
    const originalCanvas = globals.OffscreenCanvas;
    try {
      globals.createImageBitmap = async () => ({ width: 1, height: 1, close() {} });
      globals.OffscreenCanvas = class FakeCanvas {
        getContext() {
          return {
            drawImage() {},
            getImageData: () => ({ data: new Uint8ClampedArray(4) }),
          };
        }
      };
      const input = new Uint8Array(12);
      const good = await sm.loadGltfWithTexturesDetailed(input, undefined, { strictTextures: true });
      assert.equal(good.uploadedTextureIds.length, 1);
      assert.deepEqual(ownedIds, [1n]);
      assert.equal(unsafeCalls, 0);
      const baselineNodes = sm.getActiveNodeCount();
      const baselineBytes = sm.getResidentAssetBytes();

      // An older reusable-slot bridge lacking the guard must not silently
      // fall back to the unsafe replacement function.
      delete (bridge as Partial<InMemoryEngineBridge>).replace_gltf_import_texture_rgba;
      Object.defineProperty(bridge, "replace_gltf_import_texture_rgba", { value: undefined, configurable: true });
      await assert.rejects(
        () => sm.loadGltfWithTextures(input, undefined, { strictTextures: true }),
        /ownership guard unavailable/
      );
      assert.equal(unsafeCalls, 0);
      assert.equal(sm.getActiveNodeCount(), baselineNodes);
      assert.equal(sm.getResidentAssetBytes(), baselineBytes);

      // A malformed entry must be drained and rolled back before a throwing
      // or reentrant host callback (including the missing decoder path).
      meta = "bad metadata";
      await assert.rejects(
        () => sm.loadGltfWithTextures(input, undefined, {
          strictTextures: true,
          onTextureError() {
            assert.equal(pending, false);
            assert.equal(sm.getActiveNodeCount(), baselineNodes);
            assert.equal(sm.getResidentAssetBytes(), baselineBytes);
            throw new Error("callback rejected malformed metadata");
          },
        }),
        /callback rejected malformed metadata/
      );
      meta = "2|image/png|1";
      delete globals.createImageBitmap;
      await assert.rejects(
        () => sm.loadGltfWithTextures(input, undefined, {
          strictTextures: true,
          onTextureError() {
            assert.equal(pending, false);
            assert.equal(sm.getActiveNodeCount(), baselineNodes);
            assert.equal(sm.getResidentAssetBytes(), baselineBytes);
            throw new Error("callback rejected missing decoder");
          },
        }),
        /callback rejected missing decoder/
      );
      assert.equal(unsafeCalls, 0);
    } finally {
      if (originalBitmap === undefined) delete globals.createImageBitmap;
      else globals.createImageBitmap = originalBitmap;
      if (originalCanvas === undefined) delete globals.OffscreenCanvas;
      else globals.OffscreenCanvas = originalCanvas;
      root.dispose();
    }
  });

  it("reads the whole GPU profile in a single poll and keeps zero-tick bloom", () => {
    let reads = 0;
    const bridge = Object.assign(new InMemoryEngineBridge("profile", 32, 32), {
      gpu_timings(): Float64Array { throw Error("second poll"); },
      gpu_profile() {
        return ++reads === 1 ? new Float64Array() : Float64Array.of(5, 0, 2, 4, 1, 3, -1, 0, 1, 6);
      },
    });
    const root = new OgreRoot({ wasmEngine: bridge });
    assert.equal(root.getGpuProfile(), null);
    assert.deepEqual(root.getGpuProfile(), {
      frame: 5, preSkinMs: 0, shadowMs: 2, sceneMs: 4, postMs: 1,
      mainMs: 3, visibilityMs: null, bloomMs: 0, preSkinRecorded: true, skippedFrames: 6,
    });
    assert.equal(reads, 2);
    root.dispose();
  });

  it("forwards v1.2/v1.3 skybox, MSAA, GPU profiler timings, and resource stats", () => {
    const compositorV2Calls: [boolean, number, number][] = [];
    let profilingEnabled = false;
    let timingsSample = new Float64Array(0);

    const bridge = Object.assign(new InMemoryEngineBridge("v130", 800, 600), {
      set_compositor_v2(skybox: boolean, roughness: number, msaa: number) {
        compositorV2Calls.push([skybox, roughness, msaa]);
      },
      set_gpu_profiling_enabled(enabled: boolean) {
        profilingEnabled = enabled;
        return enabled;
      },
      gpu_timings() {
        return timingsSample;
      },
      active_msaa_samples() {
        return 4;
      },
    });

    const root = new OgreRoot({ wasmEngine: bridge });
    root.setCompositor({
      shadowsEnabled: true,
      toneMappingEnabled: true,
      exposure: 1.2,
      bloomIntensity: 0.3,
      fxaaEnabled: true,
      iblIntensity: 0.4,
      environment: "sunset",
      skyboxEnabled: true,
      skyboxRoughness: 0.25,
      msaaSamples: 4,
    });
    assert.deepEqual(compositorV2Calls, [[true, 0.25, 4]]);
    assert.equal(root.setGpuProfilingEnabled(true), true);
    assert.equal(profilingEnabled, true);
    assert.equal(root.getGpuTimings(), null);
    assert.equal(root.getGpuProfile(), null);

    timingsSample = Float64Array.from([7, 0.12, 0.45, 1.25, 0.31]);
    assert.deepEqual(root.getGpuTimings(), {
      frame: 7,
      preSkinMs: 0.12,
      shadowMs: 0.45,
      sceneMs: 1.25,
      postMs: 0.31,
    });

    const res = root.getResourceStats();
    assert.equal(res.activeMsaaSamples, 4);
    assert.equal(typeof res.residentAssetBytes, "number");
    root.dispose();
  });

});
