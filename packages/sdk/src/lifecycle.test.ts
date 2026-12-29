import assert from "node:assert/strict";
import { existsSync, readFileSync } from "node:fs";
import { test } from "node:test";
import { mountOgreForReact } from "./adapters/react.js";
import { mountOgreForVue } from "./adapters/vue.js";
import { OgreRoot } from "./engine.js";
import { SurfaceUnavailableError } from "./lifecycle.js";
import type { RendererLoss, RendererReady, WasmEngineBridge, WasmModuleExports } from "./types.js";
import { InMemoryEngineBridge } from "./wasm-bridge.js";

class Stub extends InMemoryEngineBridge {
  backend = "webgl2";
  presents = true;
  freed = 0;
  steps = 0;
  constructor() { super("test", 128, 128); }
  override backend_name() { return this.backend; }
  override free() { this.freed++; }
  override step_frame() { this.steps++; return super.step_frame(); }
  last_frame_presented() { return this.presents; }
}

function canvas(context?: object) {
  return Object.assign(new EventTarget(), { width: 128, height: 128, getContext: () => context }) as unknown as HTMLCanvasElement;
}

function loader(create: () => Promise<WasmEngineBridge>): () => Promise<WasmModuleExports> {
  return async () => ({
    default: async () => {},
    WasmOgreEngine: class extends Stub { static create_with_canvas = create; },
  });
}

function verifyLifetimes(root: OgreRoot) {
  const manager = root.getSceneManager();
  const parent = manager.getRootSceneNode();
  const initial = manager.getActiveNodeCount();
  for (let i = 0; i < 12; i++) {
    const child = parent.createChildSceneNode("box");
    const grandchild = child.createChildSceneNode("box part");
    const entity = grandchild.attachNewEntity("part");
    assert.equal(parent.getChildren()[0], child);
    assert.equal(child.getChildren()[0], grandchild);
    assert.equal(manager.destroyNodeSubtree(child.handle), 2);
    assert.equal(manager.destroyNodeSubtree(child.handle), 0);
    assert.equal(manager.getActiveNodeCount(), initial);
    assert.equal(parent.getChildren().length, 0);
    assert.equal(child.getChildren().length, 0);
    assert.equal(entity.isAlive, false);
    assert.throws(() => grandchild.setPosition(0, 0, 0), /expired/);
    assert.throws(() => child.createChildSceneNode("invalid"), /expired/);
    assert.equal(root.renderOneFrame().instanceCount, 0);
    assert.equal(manager.pickEntityAtScreen(0.5, 0.5), null);
  }
  assert.equal(manager.destroyNodeSubtree(parent.handle), 0);
}

test("subtree removal invalidates descendants and disposal invalidates the root", () => {
  const root = new OgreRoot();
  verifyLifetimes(root);
  const scene = root.getSceneManager().getRootSceneNode();
  const stale = scene.createChildSceneNode("remaining");
  root.dispose();
  root.dispose();
  assert.equal(scene.isAlive, false);
  assert.throws(() => stale.attachNewEntity("expired"), /expired/);
  assert.equal(root.resume(), "disposed");
});

test("aborted startup frees a late surface once without presenting", async () => {
  const abort = new AbortController();
  const bridge = new Stub();
  let start!: () => void;
  const started = new Promise<void>(resolve => { start = resolve; });
  let finish!: (bridge: Stub) => void;
  const gate = new Promise<Stub>(resolve => { finish = resolve; });
  let released = 0;
  const options = {
    canvas: canvas({ getExtension: () => ({ loseContext() { released++; } }) }),
    preferredBackend: "webgl2" as const, signal: abort.signal, releaseContextOnDispose: true,
    loadWebGlWasm: loader(() => { start(); return gate; }),
  };
  const pending = OgreRoot.create(options);
  await started;
  abort.abort();
  await assert.rejects(pending, { name: "AbortError" });
  await assert.rejects(OgreRoot.create(options), { name: "AbortError" });
  finish(bridge);
  await gate;
  assert.equal(bridge.steps, 0);
  assert.equal(bridge.freed, 1);
  assert.equal(released, 1);
});

test("first successful presentation, WebGL loss and retry use separate scenes", async () => {
  const original = new Stub();
  const restored = new Stub();
  const ready: RendererReady[] = [];
  const losses: RendererLoss[] = [];
  const first = canvas();
  const other = canvas();
  const root = await OgreRoot.create({
    preferredBackend: "webgl2", canvas: first, sceneName: "first",
    createFallbackCanvas: () => other, loadWebGlWasm: loader(async () => original),
    onReady: event => ready.push(event), onDeviceLost: event => losses.push(event),
  });
  original.presents = false;
  assert.throws(() => root.renderOneFrame(), SurfaceUnavailableError);
  assert.deepEqual(ready.map(e => e.stage), ["surface"]);
  original.presents = true;
  root.renderOneFrame();
  root.renderOneFrame();
  assert.deepEqual(ready.map(e => [e.stage, e.frameIndex]), [["surface", 0], ["first-frame", 1]]);
  first.dispatchEvent(new Event("webglcontextlost"));
  first.dispatchEvent(new Event("webglcontextlost"));
  assert.equal(losses.length, 1);
  assert.equal(losses[0]?.retryable, true);
  assert.equal(losses[0]?.source, "context-lost");
  assert.equal(root.resume(), "recreate");
  assert.throws(() => root.renderOneFrame(), /context lost/);
  await assert.rejects(root.recreate({ loadWebGlWasm: loader(async () => { throw Error("offline"); }) }), /offline/);
  const replacement = await root.recreate({ sceneName: "second", loadWebGlWasm: loader(async () => restored) });
  assert.equal(replacement.canvas, other);
  assert.equal(replacement.renderOneFrame().frameIndex, 1);
  assert.equal(ready.at(-1)?.sceneName, "second");
  assert.equal(original.freed, 1);
  replacement.dispose();
  other.dispatchEvent(new Event("webglcontextlost"));
  assert.equal(losses.length, 1);
  assert.equal(restored.freed, 1);
});

test("WebGPU loss while suspended invalidates only the affected view", async () => {
  let lose!: (value: { message: string }) => void;
  const lost = new Promise<{ message: string }>(resolve => { lose = resolve; });
  const bridge = new Stub();
  bridge.backend = "webgpu";
  let released = 0;
  const surface = canvas({
    getConfiguration: () => ({ device: { lost } }),
    unconfigure: () => { released++; },
  });
  const losses: RendererLoss[] = [];
  const root = new OgreRoot({
    wasmEngine: bridge, canvas: surface, releaseContextOnDispose: true,
    onDeviceLost: event => losses.push(event),
  });
  const other = new OgreRoot();
  assert.deepEqual(root.suspend({ releaseUnused: true }), root.getResourceStats());
  assert.throws(() => root.renderOneFrame(), /suspended/);
  assert.equal(bridge.steps, 0);
  assert.equal(other.renderOneFrame().frameIndex, 1);
  assert.equal(root.resume(), "ready");
  root.renderOneFrame();
  root.suspend();
  lose({ message: "Device removed" });
  await lost;
  surface.dispatchEvent(new Event("contextlost"));
  assert.equal(root.resume(), "recreate");
  assert.equal(losses.length, 1);
  assert.equal(losses[0]?.reason, "Device removed");
  assert.equal(losses[0]?.source, "device-lost");
  assert.equal(other.renderOneFrame().frameIndex, 2);
  root.dispose();
  root.dispose();
  assert.equal(released, 1);
  other.dispose();
});

test("startup diagnostic distinguishes a solid frame from a non-uniform frame", () => {
  const pixels = new Uint8ClampedArray(32 * 32 * 4);
  const readback = { drawImage() {}, getImageData: () => ({ data: pixels }) };
  const old = Object.getOwnPropertyDescriptor(globalThis, "document");
  Object.defineProperty(globalThis, "document", {
    configurable: true, value: { createElement: () => ({ getContext: () => readback }) },
  });
  try {
    const root = new OgreRoot({ canvas: canvas(), wasmEngine: new Stub() });
    assert.equal(root.diagnoseFrame(), "unavailable");
    root.renderOneFrame();
    assert.equal(root.diagnoseFrame(), "blank");
    pixels[8] = 255;
    assert.equal(root.diagnoseFrame(), "visible");
    root.dispose();
  } finally {
    if (old) Object.defineProperty(globalThis, "document", old);
    else Reflect.deleteProperty(globalThis, "document");
  }
});

const triangle = `<mesh><submeshes><submesh material="rail">
  <faces count="1"><face v1="0" v2="1" v3="2"/></faces>
  <geometry vertexcount="3"><vertexbuffer positions="true">
    <vertex><position x="0" y="1" z="0"/></vertex>
    <vertex><position x="-1" y="-1" z="0"/></vertex>
    <vertex><position x="1" y="-1" z="0"/></vertex>
  </vertexbuffer></geometry></submesh></submeshes></mesh>`;

for (const backend of ["webgpu", "webgl"]) {
  test(backend + " WASM keeps shared meshes and reuses released slots safely", async t => {
    const moduleUrl = new URL("../wasm-" + backend + "/ogre_wasm.js", import.meta.url);
    const binaryUrl = new URL("ogre_wasm_bg.wasm", moduleUrl);
    if (!existsSync(binaryUrl) || !existsSync(moduleUrl)) return t.skip("Build both WASM backends first");
    const mod = await import(moduleUrl.href);
    mod.initSync({ module: readFileSync(binaryUrl) });
    const root = new OgreRoot({ wasmEngine: new mod.WasmOgreEngine("rail", 512, 512) });
    try {
      verifyLifetimes(root);
      const sm = root.getSceneManager();
      const scene = sm.getRootSceneNode();
      const initial = root.getResourceStats();
      for (let i = 0; i < 12; i++) {
        const mesh = sm.loadOgreMeshXmlHandles(triangle)[0]!;
        const first = scene.createChildSceneNode("first");
        const copy = scene.createChildSceneNode("copy").setRotationEuler(0, 0.2, 0);
        first.attachNewEntity("first", mesh);
        copy.attachNewEntity("copy", mesh);
        sm.destroyNodeSubtree(first.handle);
        assert.equal(sm.releaseMesh(mesh), false);
        assert.throws(() => sm.replaceMesh(mesh, triangle), /referenced/);
        assert.equal(root.renderOneFrame().instanceCount, 1);
        sm.destroyNodeSubtree(copy.handle);
        const updated = sm.replaceMesh(mesh, triangle);
        assert.equal(sm.releaseMesh(mesh), false);
        assert.equal(sm.releaseMesh(updated), true);
        const fresh = sm.loadOgreMeshXmlHandles(triangle)[0]!;
        assert.equal(fresh.id, mesh.id);
        assert.throws(() => scene.attachNewEntity("expired", updated), /expired/);
        assert.equal(sm.releaseMesh(fresh), true);
        assert.deepEqual(root.getResourceStats(), initial);
      }
    } finally {
      root.dispose();
    }
  });
}

test("late cancellation cannot release a replacement context on the same element", async () => {
  let releases = 0;
  const target = canvas({ getExtension: () => ({ loseContext() { releases++; } }) });
  const controller = new AbortController();
  let finish!: (bridge: Stub) => void;
  const gate = new Promise<Stub>(resolve => { finish = resolve; });
  const original = new Stub();
  const startup = OgreRoot.create({
    preferredBackend: "webgl2", canvas: target, releaseContextOnDispose: true,
    signal: controller.signal,
    loadWebGlWasm: loader(() => { controller.abort(); return gate; }),
  });
  await assert.rejects(startup, { name: "AbortError" });
  const retry = new OgreRoot({ canvas: target, wasmEngine: new Stub(), releaseContextOnDispose: true });
  finish(original);
  await gate;
  assert.equal(original.freed, 1);
  assert.equal(releases, 0);
  retry.dispose();
  assert.equal(releases, 1);
});

for (const mount of [mountOgreForReact, mountOgreForVue]) {
  test(mount.name + " discards a disposed mount's late bridge without losing its replacement", async () => {
    let releases = 0;
    const target = canvas({ getExtension: () => ({ loseContext() { releases++; } }) });
    const original = new Stub();
    const replacement = new Stub();
    let start!: () => void;
    const started = new Promise<void>(resolve => { start = resolve; });
    let finish!: (bridge: Stub) => void;
    const gate = new Promise<Stub>(resolve => { finish = resolve; });
    const stale: unknown[] = [];
    const options = {
      preferredBackend: "webgl2" as const, releaseContextOnDispose: true, orbit: false as const,
    };
    const first = mount(target, {
      ...options, loadWebGlWasm: loader(() => { start(); return gate; }),
      onRendererReady: event => stale.push(event), onError: error => stale.push(error),
    });
    await started;
    first.dispose();
    const second = mount(target, { ...options, loadWebGlWasm: loader(async () => replacement) });
    const root = await second.ready;
    assert.ok(root);
    finish(original);
    await gate;
    assert.equal(await first.ready, null);
    assert.deepEqual(stale, []);
    assert.equal(original.freed, 1);
    assert.equal(releases, 0);
    assert.equal(root.renderOneFrame().frameIndex, 1);
    second.dispose();
    assert.equal(replacement.freed, 1);
    assert.equal(releases, 1);
  });
}

test("mount cancellation preserves the caller's abort reason", async () => {
  const controller = new AbortController();
  const errors: unknown[] = [];
  const session = mountOgreForReact(canvas(), {
    preferredBackend: "webgl2", signal: controller.signal,
    loadWebGlWasm: loader(async () => new Stub()), onError: error => errors.push(error),
  });
  const reason = new Error("cancel mount");
  controller.abort(reason);
  assert.equal(await session.ready, null);
  assert.deepEqual(errors, [reason]);
  session.dispose();
});

test("a failed submission reports only the first incident", () => {
  const bridge = new Stub();
  bridge.step_frame = () => { throw new Error("submit failed"); };
  const events: RendererLoss[] = [];
  const root = new OgreRoot({ wasmEngine: bridge, onDeviceLost: e => events.push(e) });
  assert.throws(() => root.renderOneFrame(), /submit failed/);
  assert.throws(() => root.renderOneFrame(), /submit failed/);
  assert.equal(events.length, 1);
  assert.equal(events[0]?.source, "submission");
  assert.equal(events[0]?.retryable, false);
  root.dispose();
});
