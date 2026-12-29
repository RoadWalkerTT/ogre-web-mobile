import assert from "node:assert/strict";
import { test } from "node:test";
import { setImmediate as settle } from "node:timers/promises";
import { fc, propertyOptions } from "./property.test.helpers.js";
import { InMemoryEngineBridge } from "./wasm-bridge.js";
import type { WasmModuleExports } from "./types.js";
import { attachOgreWorkerHost, type OgreWorkerHostOptions } from "./worker/ogre-worker-host.js";
import { OgreOffscreenWorkerClient, type OgreWorkerInboundMessage, type OgreWorkerOutboundMessage } from "./worker/ogre-worker.js";

function loader(factory: NonNullable<WasmModuleExports["WasmOgreEngine"]["create_with_offscreen_canvas"]>) {
  return async (): Promise<WasmModuleExports> => ({
    default: async () => {},
    WasmOgreEngine: class extends InMemoryEngineBridge {
      static create_with_canvas = async () => assert.fail("Worker used a DOM canvas");
      static create_with_offscreen_canvas = factory;
    },
  });
}

function host(options: OgreWorkerHostOptions, firstFrame = 1) {
  let receive!: (e: { data: OgreWorkerInboundMessage }) => void;
  const events: OgreWorkerOutboundMessage[] = [];
  const frames = new Map<number, (time: number) => void>();
  const state = { failSchedule: false };
  attachOgreWorkerHost({
    addEventListener(_type, fn) { receive = fn; },
    postMessage(event) { events.push(event); },
    requestAnimationFrame(fn) {
      if (state.failSchedule) throw new Error("schedule");
      const id = firstFrame++;
      frames.set(id, fn);
      return id;
    },
    cancelAnimationFrame(id) { frames.delete(id); },
  }, options);
  const send = (data: OgreWorkerInboundMessage) => receive({ data });
  const init = (preferredBackend: "auto" | "webgl2" | "webgpu") => {
    const canvas = {} as OffscreenCanvas;
    send({ type: "init", preferredBackend, width: 80, height: 80, canvas });
    return canvas;
  };
  return { events, frames, send, init, state };
}

class Candidate extends InMemoryEngineBridge {
  freed = 0;
  size: number[] = [];
  debug: boolean[] = [];
  eye: number[] = [];
  exposure?: number;
  constructor(readonly fail = "none") { super("worker", 80, 80); }
  override free() { this.freed++; }
  override resize(w: number, h: number) {
    if (this.fail === "resize") throw new Error("resize");
    this.size = [w, h];
  }
  override set_debug_draw_flags(a: boolean, b: boolean) {
    if (this.fail === "debug") throw new Error("debug");
    this.debug = [a, b];
  }
  override set_compositor_params(_shadows: boolean, _tone: boolean, exposure: number) {
    if (this.fail === "compositor") throw new Error("compositor");
    this.exposure = exposure;
  }
  override set_camera_position(x: number, y: number, z: number) {
    if (this.fail === "orbit") throw new Error("orbit");
    this.eye = [x, y, z];
  }
}

test("property: worker commits buffered input once or frees the failed candidate and retries cleanly", async () => {
  const input = fc.record({
    width: fc.integer({ min: -5, max: 512 }), height: fc.integer({ min: -5, max: 512 }),
    exposure: fc.integer({ min: 1, max: 8 }), debug: fc.boolean(), zoom: fc.integer({ min: 1, max: 3 }),
  });
  await fc.assert(fc.asyncProperty(fc.array(input, { minLength: 1, maxLength: 6 }),
    fc.constantFrom("none", "resize", "debug", "compositor", "orbit", "schedule"),
    fc.integer({ min: 0, max: 3 }), async (commands, fail, frameId) => {
      const first = new Candidate(fail);
      const retry = new Candidate();
      const queue = [first, retry];
      const worker = host({ loadWebGlWasm: loader(async () => queue.shift()!) }, frameId);
      worker.state.failSchedule = fail === "schedule";
      worker.init("webgl2");
      for (const c of commands) {
        worker.send({ type: "resize", width: c.width, height: c.height });
        worker.send({ type: "debug", wireframeAabb: c.debug, lightGizmos: !c.debug });
        worker.send({ type: "compositor", options: {
          shadowsEnabled: true, toneMappingEnabled: true, exposure: c.exposure,
          bloomIntensity: 1, fxaaEnabled: false, iblIntensity: 1,
        } });
        worker.send({ type: "orbit", deltaYaw: 0, deltaPitch: 0, zoomDelta: c.zoom });
      }
      assert.deepEqual(worker.events, []);
      await settle();
      if (fail !== "none") {
        assert.deepEqual(worker.events.splice(0), [{ type: "error", message: fail }]);
        assert.equal(first.freed, 1);
        assert.equal(worker.frames.size, 0);
        worker.state.failSchedule = false;
        worker.init("webgl2");
        await settle();
        assert.deepEqual(retry.size, []);
        assert.deepEqual(retry.debug, []);
        assert.equal(retry.exposure, undefined);
        assert.ok(Math.abs(Math.hypot(...retry.eye) - 6) < 1e-9, "failed orbit input reached retry");
      } else {
        const last = commands.at(-1)!;
        assert.deepEqual(first.size, [Math.max(1, last.width), Math.max(1, last.height)]);
        assert.deepEqual(first.debug, [last.debug, !last.debug]);
        assert.equal(first.exposure, last.exposure);
        const distance = commands.reduce((d, c) => d + c.zoom, 6);
        assert.ok(Math.abs(Math.hypot(...first.eye) - distance) < 1e-9);
      }
      assert.deepEqual(worker.events, [{ type: "ready", backend: "headless" }]);
      assert.equal(worker.frames.size, 1);
      worker.send({ type: "dispose" });
      worker.send({ type: "dispose" });
      assert.equal(first.freed, 1);
      assert.equal(retry.freed, Number(fail !== "none"));
      assert.equal(worker.frames.size, 0);
    }), propertyOptions);
});

test("property: worker disposal wins over duplicate inits and a late bridge", async () => {
  await fc.assert(fc.asyncProperty(fc.integer({ min: 1, max: 6 }), fc.boolean(), fc.boolean(),
    async (duplicates, reject, gpu) => {
      const engine = new Candidate();
      let resolve!: (candidate: Candidate) => void;
      let fail!: (reason: Error) => void;
      const pending = new Promise<Candidate>((ok, err) => { resolve = ok; fail = err; });
      let creations = 0;
      const load = loader(() => { creations++; return pending; });
      const worker = host({ loadWebGlWasm: load, loadWebGpuWasm: load, probeWebGpuAdapter: async () => gpu });
      worker.init("auto");
      await settle();
      for (let i = 0; i < duplicates; i++) worker.init("auto");
      worker.send({ type: "dispose" });
      if (reject) fail(new Error("late failure"));
      else resolve(engine);
      await settle();
      assert.equal(creations, 1);
      assert.deepEqual(worker.events.map(e => e.type), Array(duplicates).fill("error"));
      assert.equal(engine.freed, Number(!reject));
      assert.equal(worker.frames.size, 0);
    }), propertyOptions);
});

test("property: worker auto fallback distinguishes detached, untouched and locked canvases", async () => {
  await fc.assert(fc.asyncProperty(fc.constantFrom("auto", "webgpu", "webgl2"), fc.boolean(),
    fc.constantFrom("ok", "early", "late", "untagged"), fc.boolean(), async (preferred, adapter, stage, locked) => {
      const calls: string[] = [];
      let original: OffscreenCanvas;
      const worker = host({
        probeWebGpuAdapter: async () => adapter,
        loadWebGpuWasm: loader(async () => {
          calls.push("gpu");
          if (stage === "ok") return new Candidate();
          throw new Error(stage === "early" ? "[pre_surface]" : stage === "late" ? "[post_surface]" : "unknown");
        }),
        loadWebGlWasm: loader(async canvas => {
          calls.push(canvas === original ? "reuse" : "fresh");
          if (canvas === original && stage === "untagged" && locked && calls.includes("gpu")) {
            throw new Error("canvas locked");
          }
          return new Candidate();
        }),
      });
      original = worker.init(preferred);
      await settle();
      const expected: string[] = [];
      const gpu = preferred !== "webgl2" && adapter;
      if (gpu) expected.push("gpu");
      const strictFailure = preferred === "webgpu" && (!gpu || stage !== "ok");
      if (!strictFailure && (!gpu || stage !== "ok")) {
        if (!gpu || stage !== "late") expected.push("reuse");
        if (gpu && (stage === "late" || (stage === "untagged" && locked))) {
          assert.deepEqual(worker.events.splice(0).map(e => e.type), ["fallback_required"]);
          assert.equal(worker.frames.size, 0);
          worker.init("webgl2");
          await settle();
          expected.push("fresh");
        }
      }
      assert.deepEqual(calls, expected);
      assert.deepEqual(worker.events.map(e => e.type), [strictFailure ? "error" : "ready"]);
      worker.send({ type: "dispose" });
    }), propertyOptions);
});

test("property: worker client forwards orbit and fallback messages only while mounted", () => {
  const orbit = fc.tuple(fc.integer(), fc.integer(), fc.integer());
  fc.assert(fc.property(fc.array(orbit, { minLength: 1, maxLength: 6 }), fc.boolean(), (moves, unmount) => {
    const sent: OgreWorkerInboundMessage[] = [];
    let terminated = 0;
    let transfers = 0;
    const worker = Object.assign(new EventTarget(), {
      postMessage: (msg: OgreWorkerInboundMessage) => sent.push(msg),
      terminate() { terminated++; },
    }) as unknown as Worker;
    const makeCanvas = () => ({
      width: 1, height: 1, transferControlToOffscreen() { transfers++; return {}; },
    }) as HTMLCanvasElement;
    const client = new OgreOffscreenWorkerClient(worker, makeCanvas(), {
      recreateCanvas: makeCanvas,
      onCanvasReplaced() { if (unmount) client.dispose(); },
    });
    const events: OgreWorkerOutboundMessage[] = [];
    const unsubscribe = client.onMessage(msg => events.push(msg));
    const stats = { type: "stats", fps: 60, drawCalls: 2, instances: 3 };
    worker.dispatchEvent(new MessageEvent("message", { data: stats }));
    unsubscribe();
    for (const move of moves) client.orbit(...move);
    const fallback = () => worker.dispatchEvent(new MessageEvent("message", {
      data: { type: "fallback_required", backend: "webgl2", reason: "surface" },
    }));
    fallback();
    client.dispose();
    fallback();
    client.orbit(1, 1, 1);
    assert.deepEqual(events, [stats]);
    assert.equal(terminated, 1);
    assert.equal(transfers, unmount ? 1 : 2);
    assert.deepEqual(sent.slice(1, 1 + moves.length), moves.map(([deltaYaw, deltaPitch, zoomDelta]) =>
      ({ type: "orbit", deltaYaw, deltaPitch, zoomDelta })));
    assert.deepEqual(sent.slice(1 + moves.length).map(msg => msg.type), unmount ? ["dispose"] : ["init", "dispose"]);
  }), propertyOptions);
});
