import assert from "node:assert/strict";
import { test, type TestContext } from "node:test";
import { setImmediate as settle } from "node:timers/promises";
import { mountOgreForReact } from "./adapters/react.js";
import { mountOgreForVue } from "./adapters/vue.js";
import { OgreRoot } from "./engine.js";
import { fc, propertyOptions } from "./property.test.helpers.js";
import { InMemoryEngineBridge } from "./wasm-bridge.js";
import type { WasmModuleExports } from "./types.js";

function replaceGlobal(t: TestContext, key: string, value: unknown) {
  const old = Object.getOwnPropertyDescriptor(globalThis, key);
  Object.defineProperty(globalThis, key, { configurable: true, value });
  t.after(() => {
    if (old) Object.defineProperty(globalThis, key, old);
    else Reflect.deleteProperty(globalThis, key);
  });
}

class Bridge extends InMemoryEngineBridge {
  freed = 0;
  orbits = 0;
  constructor(readonly backend = "webgl2") { super("fixture", 80, 80); }
  override backend_name() { return this.backend; }
  override free() { this.freed++; }
  override set_camera_position() { this.orbits++; }
}

function load(factory: WasmModuleExports["WasmOgreEngine"]["create_with_canvas"]) {
  return async (): Promise<WasmModuleExports> => ({
    default: async () => {},
    WasmOgreEngine: class extends Bridge { static create_with_canvas = factory; },
  });
}

function canvas(context?: object) {
  return Object.assign(new EventTarget(), {
    width: 80, height: 80, style: { cssText: "" }, getContext: () => context,
    getBoundingClientRect: () => ({ width: 80, height: 80, left: 0, top: 0 }),
  }) as unknown as HTMLCanvasElement;
}

function mountCanvas(original: HTMLCanvasElement) {
  const parent = {
    child: original,
    replaceChild(next: HTMLCanvasElement, previous: HTMLCanvasElement) {
      assert.equal(this.child, previous);
      Object.assign(previous, { parentNode: null });
      Object.assign(next, { parentNode: this });
      this.child = next;
    },
  };
  Object.assign(original, { parentNode: parent });
  return parent;
}

test("property: cancelled recreation restores every canvas swap and suppresses late readiness", async t => {
  replaceGlobal(t, "navigator", { gpu: { requestAdapter: async () => ({}) } });
  replaceGlobal(t, "document", { createElement: () => canvas() });
  await fc.assert(fc.asyncProperty(fc.boolean(), fc.boolean(), fc.boolean(), fc.integer({ min: 0, max: 3 }),
    async (fallback, callerCancels, cancelOnReady, replacements) => {
      const first = canvas();
      const parent = mountCanvas(first);
      const original = new Bridge();
      let owner = new OgreRoot({
        canvas: first, wasmEngine: original,
        loadWebGpuWasm: load(async () => { throw new Error("[post_surface]"); }),
        loadWebGlWasm: load(async () => new Bridge()),
        preferredBackend: fallback ? "auto" : "webgl2",
      });
      for (let i = 0; i < replacements; i++) {
        const previous = new AbortController();
        owner = await owner.recreate({ signal: previous.signal });
        previous.abort(); // A completed startup's signal must not cancel a later replacement.
      }
      const active = owner.canvas;
      const candidate = new Bridge();
      const caller = new AbortController();
      const reason = new Error("caller cancelled");
      const cancel = () => callerCancels ? caller.abort(reason) : owner.dispose();
      let complete!: () => void;
      let notifications = 0;
      const pending = owner.recreate({
        signal: caller.signal,
        loadWebGlWasm: load(() => new Promise<Bridge>(resolve => { complete = () => resolve(candidate); })),
        onReady() {
          notifications++;
          if (cancelOnReady) cancel();
        },
      });
      const rejected = assert.rejects(pending, error => callerCancels
        ? error === reason : error instanceof Error && /disposed/.test(error.message));
      await settle();
      assert.notEqual(parent.child, active);
      if (!cancelOnReady) cancel();
      complete();
      await rejected;
      await settle();
      assert.equal(notifications, Number(cancelOnReady));
      assert.equal(parent.child, active);
      assert.equal(candidate.freed, 1);
      assert.equal(caller.signal.aborted, callerCancels);
      if (callerCancels) owner = await owner.recreate();
      owner.dispose();
      assert.equal(original.freed, 1);
    }), propertyOptions);
});

test("property: canvas startup follows adapter availability, strict selection and bridge identity", async t => {
  let probes = 0;
  let availableAfter = 0;
  replaceGlobal(t, "navigator", { gpu: { requestAdapter: async () => ++probes >= availableAfter ? {} : null } });
  await fc.assert(fc.asyncProperty(fc.constantFrom("auto", "webgl2", "webgpu"), fc.integer({ min: 1, max: 3 }),
    fc.boolean(), fc.boolean(), fc.constantFrom("webgpu", "webgl2", "metal", "headless", "unknown"),
    async (preferredBackend, attempt, failGpu, strictRendering, reported) => {
      probes = 0;
      availableAfter = attempt;
      const calls: string[] = [];
      const created: Bridge[] = [];
      const factory = (backend: string) => load(async () => {
        calls.push(backend);
        if (backend === "webgpu" && failGpu) throw new Error("[pre_surface]");
        const bridge = new Bridge(reported);
        created.push(bridge);
        return bridge;
      });
      const pending = OgreRoot.create({
        canvas: canvas(), preferredBackend, strictRendering,
        loadWebGpuWasm: factory("webgpu"), loadWebGlWasm: factory("webgl2"),
      });
      const canGpu = attempt <= 2 && preferredBackend !== "webgl2";
      const rejected = strictRendering && reported === "headless";
      const useGl = preferredBackend !== "webgpu" && (!canGpu || failGpu || rejected);
      if (rejected || (!useGl && (!canGpu || failGpu))) {
        await assert.rejects(pending);
      } else {
        const root = await pending;
        assert.equal(root.backend, reported === "unknown" ? "other" : reported);
        root.dispose();
        root.dispose();
      }
      assert.equal(probes, preferredBackend === "webgl2" ? 0 : Math.min(attempt, 2));
      assert.deepEqual(calls, [...(canGpu ? ["webgpu"] : []), ...(useGl ? ["webgl2"] : [])]);
      for (const engine of created) assert.equal(engine.freed, 1);
    }), propertyOptions);
});

test("property: React and Vue restore the original canvas and release active bindings even when callbacks throw", async t => {
  replaceGlobal(t, "navigator", { gpu: { requestAdapter: async () => ({}) } });
  replaceGlobal(t, "document", { createElement: () => canvas() });
  let observed: HTMLCanvasElement | undefined;
  replaceGlobal(t, "ResizeObserver", class {
    observe(target: HTMLCanvasElement) { observed = target; }
    disconnect() { observed = undefined; }
  });
  await fc.assert(fc.asyncProperty(fc.boolean(), fc.constantFrom("early", "late", "unknown"),
    fc.constantFrom("none", "loader", "replace", "ready"), fc.integer({ min: 1, max: 120 }), fc.string(),
    async (vue, stage, fail, span, suffix) => {
      const mount = vue ? mountOgreForVue : mountOgreForReact;
      const original = canvas();
      const parent = mountCanvas(original);
      const bridge = new Bridge();
      const name = '馬|"🚂' + suffix;
      bridge.create_entity_and_attach(name, 0, 0, bridge.root_scene_node());
      const refs: HTMLCanvasElement[] = [];
      const errors: unknown[] = [];
      const picks: string[] = [];
      const session = mount(original, {
        loadWebGpuWasm: load(async () => {
          throw new Error(stage === "early" ? "[pre_surface]" : stage === "late" ? "[post_surface]" : "unknown");
        }),
        loadWebGlWasm: load(async target => {
          if (stage === "unknown" && target === original) throw new Error("canvas locked");
          if (fail === "loader") throw new Error("loader");
          return bridge;
        }),
        onCanvasReplaced(next) {
          refs.push(next);
          if (fail === "replace") throw new Error("replace");
        },
        onReady() { if (fail === "ready") throw new Error("ready"); },
        onError: error => errors.push(error),
        onPick: hit => { if (hit) picks.push(hit.name); },
      });
      const root = await session.ready;
      const swapped = stage !== "early" && fail !== "loader";
      const failed = fail === "loader" || fail === "ready" || (fail === "replace" && swapped);
      assert.equal(!root, failed);
      assert.equal(errors.length, Number(failed));
      const active = parent.child;
      assert.equal(active !== original, swapped && !failed);
      assert.equal(session.canvas, active);
      assert.equal(observed, failed ? undefined : active);
      const tap = (target: HTMLCanvasElement) => {
        for (const type of ["pointerdown", "pointerup"]) {
          target.dispatchEvent(Object.assign(new Event(type), { clientX: 2, clientY: 4, pointerId: 1 }));
        }
      };
      if (!failed) {
        if (swapped) tap(original);
        tap(active);
        assert.deepEqual(picks, [name]);
        const pinch = (distance: number) => active.dispatchEvent(Object.assign(new Event("touchmove"), {
          touches: [{ clientX: 0, clientY: 0 }, { clientX: distance, clientY: 0 }],
        }));
        const before = bridge.orbits;
        pinch(span);
        pinch(span + 1);
        active.dispatchEvent(new Event("touchend"));
        pinch(span + 20);
        assert.equal(bridge.orbits, before + 1);
      }
      session.dispose();
      session.dispose();
      tap(active);
      assert.equal(picks.length, Number(!failed));
      assert.equal(bridge.freed, Number(fail !== "loader"));
      assert.equal(parent.child, original);
      assert.equal(session.canvas, original);
      assert.equal(observed, undefined);
      assert.equal(refs.length, swapped ? 2 : 0);
      if (swapped) assert.equal(refs[1], original);
      // After rollback or normal unmount, a previously locked canvas still
      // cannot accept WebGL, even when a retry skips WebGPU entirely.
      const retried = mount(original, {
        preferredBackend: "webgl2",
        loadWebGlWasm: load(async () => new Bridge()),
      });
      assert.ok(await retried.ready);
      assert.equal(retried.canvas !== original, stage !== "early");
      retried.dispose();
      assert.equal(parent.child, original);
    }), propertyOptions);
});

test("property: delayed React and Vue startups cannot steal a remounted canvas in any completion order", async () => {
  const mount = fc.record({ vue: fc.boolean(), priority: fc.nat(100), fail: fc.boolean() });
  await fc.assert(fc.asyncProperty(fc.array(mount, { minLength: 1, maxLength: 6 }), fc.boolean(), async (old, vue) => {
    let releases = 0;
    const target = canvas({ getExtension: () => ({ loseContext() { releases++; } }) });
    const options = { preferredBackend: "webgl2" as const, orbit: false as const, releaseContextOnDispose: true };
    const stale: unknown[] = [];
    const pending = [];
    for (const item of old) {
      const bridge = new Bridge();
      let complete!: () => void;
      const session = (item.vue ? mountOgreForVue : mountOgreForReact)(target, {
        ...options, onRendererReady: e => stale.push(e), onError: e => stale.push(e), onReady: r => stale.push(r),
        loadWebGlWasm: load(() => new Promise<Bridge>((resolve, reject) => {
          complete = () => item.fail ? reject(new Error("late")) : resolve(bridge);
        })),
      });
      await settle();
      session.dispose();
      pending.push({ session, bridge, complete, ...item });
    }
    const current = (vue ? mountOgreForVue : mountOgreForReact)(target, {
      ...options, loadWebGlWasm: load(async () => new Bridge()),
    });
    const root = await current.ready;
    assert.ok(root);
    for (const item of pending.sort((a, b) => a.priority - b.priority)) {
      item.complete();
      await settle();
      assert.equal(await item.session.ready, null);
      assert.equal(item.bridge.freed, Number(!item.fail));
      assert.deepEqual(stale, []);
      assert.equal(releases, 0);
    }
    root.renderOneFrame();
    current.dispose();
    assert.equal(releases, 1);
  }), propertyOptions);
});

function captureFrames(t: TestContext) {
  let nextId = 0;
  const frames = new Map<number, FrameRequestCallback>();
  replaceGlobal(t, "requestAnimationFrame", (fn: FrameRequestCallback) => {
    frames.set(nextId, fn);
    return nextId++;
  });
  replaceGlobal(t, "cancelAnimationFrame", (id: number) => frames.delete(id));
  return frames;
}

test("property: a first-frame ready handler can retire the active loop before its frame callback", t => {
  const frames = captureFrames(t);
  fc.assert(fc.property(fc.constantFrom("stop", "restart", "suspend", "dispose"), action => {
    const bridge = new Bridge();
    let stale = 0;
    let current = 0;
    const root = new OgreRoot({
      wasmEngine: bridge,
      onReady(event) {
        if (event.stage !== "first-frame") return;
        if (action === "dispose") root.dispose();
        else if (action === "suspend") root.suspend();
        else {
          root.stopRenderingLoop();
          if (action === "restart") root.startRenderingLoop(() => current++);
        }
      },
    });
    const tick = () => {
      assert.equal(frames.size, 1);
      const [id, callback] = frames.entries().next().value!;
      frames.delete(id);
      callback(performance.now());
    };
    root.startRenderingLoop(() => stale++);
    tick();
    assert.equal(frames.size, Number(action === "restart"));
    if (action === "restart") tick();
    root.dispose();
    assert.equal(stale, 0);
    assert.equal(current, Number(action === "restart"));
    assert.equal(bridge.freed, 1);
  }), propertyOptions);
});

test("property: stopping, suspending or disposing from inside a frame cannot restart an old loop", t => {
  const frames = captureFrames(t);
  fc.assert(fc.property(fc.array(fc.constantFrom("stop", "suspend", "restart"), { minLength: 1, maxLength: 12 }),
    actions => {
      const bridge = new Bridge();
      const root = new OgreRoot({ wasmEngine: bridge });
      let ticks = 0;
      const onFrame = () => {
        const action = actions[ticks++];
        if (!action) root.dispose();
        else if (action === "suspend") root.suspend();
        else {
          root.stopRenderingLoop();
          if (action === "restart") root.startRenderingLoop(onFrame);
        }
      };
      root.startRenderingLoop(onFrame);
      for (let i = 0; i <= actions.length; i++) {
        assert.equal(frames.size, 1);
        const [id, callback] = frames.entries().next().value!;
        frames.delete(id);
        callback(performance.now());
        assert.equal(frames.size, Number(actions[i] === "restart"));
        if (actions[i] === "suspend") root.resume();
        if (actions[i] === "stop") root.startRenderingLoop(onFrame);
        callback(performance.now());
        assert.equal(ticks, i + 1);
      }
      root.dispose();
      assert.equal(bridge.freed, 1);
    }), propertyOptions);
});
