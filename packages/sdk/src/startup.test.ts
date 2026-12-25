import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { OgreRoot } from "./engine.js";
import { InMemoryEngineBridge } from "./wasm-bridge.js";
import type { WasmModuleExports } from "./types.js";

function canvas(id: string): HTMLCanvasElement {
  return { width: 320, height: 180, id } as HTMLCanvasElement;
}

function embedded(
  bytes: Uint8Array<ArrayBuffer>,
  factory: WasmModuleExports["WasmOgreEngine"]["create_with_canvas"]
): () => Promise<WasmModuleExports> {
  return async () => ({
    default: async (options) => {
      assert.strictEqual(options?.module_or_path, bytes);
    },
    WasmOgreEngine: Object.assign(class extends InMemoryEngineBridge {}, {
      create_with_canvas: factory,
    }),
  });
}

describe("OgreRoot startup", () => {
  it("warns only for a simulated canvas and allows strict callers to reject headless startup", async (t) => {
    const warn = t.mock.method(console, "warn", () => {});
    const target = canvas("empty");
    const offline = await OgreRoot.create({});
    assert.equal(offline.backend, "headless");
    assert.equal(warn.mock.callCount(), 0);
    const simulated = await OgreRoot.create({ canvas: target });
    assert.equal(simulated.isSimulated, true);
    assert.equal(warn.mock.callCount(), 1);
    assert.match(String(warn.mock.calls[0]?.arguments[0]), /headless.*loadWebGpuWasm/);
    await assert.rejects(OgreRoot.create({ canvas: target, strictRendering: true }), /loader/);
    await assert.rejects(OgreRoot.create({ strictRendering: true }), /canvas/);
    await assert.rejects(OgreRoot.create({ canvas: target, preferredBackend: "webgpu" }), /loader/);
    assert.equal(warn.mock.callCount(), 1);
  });

  it("initializes the forced backend from embedded bytes, freeing a rejected loader-created bridge", async () => {
    const bytes = new Uint8Array([1, 2, 3]);
    let calls = 0;
    let freed = 0;
    const options = {
      canvas: canvas("offline"),
      strictRendering: true,
      preferredBackend: "webgl2" as const,
      wasmBytes: { webgl2: bytes },
      loadWebGpuWasm: async () => assert.fail("forced WebGL 2 loaded the WebGPU module"),
      loadWebGlWasm: embedded(bytes, async (target, scene, backend) => {
        assert.equal(target.id, "offline");
        assert.equal(backend, "webgl2");
        const bridge = Object.assign(new InMemoryEngineBridge(scene, 320, 180), {
          free: () => { freed++; },
        });
        if (calls++ > 0) bridge.backend_name = () => backend;
        return bridge;
      }),
    };
    await assert.rejects(OgreRoot.create(options), /headless/);
    assert.equal(freed, 1);
    const root = await OgreRoot.create(options);
    assert.equal(root.backend, "webgl2");
    root.dispose();
    assert.equal(freed, 2);
  });

  it("uses separate inline bundles and a fresh canvas after WebGPU surface acquisition", async () => {
    const previous = Object.getOwnPropertyDescriptor(globalThis, "navigator");
    Object.defineProperty(globalThis, "navigator", {
      configurable: true,
      value: { gpu: { requestAdapter: async () => ({}) } },
    });
    try {
      const first = canvas("webgpu");
      const fresh = canvas("webgl");
      const gpu = new Uint8Array([1]);
      const gl = new Uint8Array([2]);
      const events: string[] = [];
      const options = {
        canvas: first,
        strictRendering: true,
        wasmBytes: { webgpu: gpu, webgl2: gl },
        loadWebGpuWasm: embedded(gpu, async (target, _scene, backend) => {
          events.push(backend);
          assert.strictEqual(target, first);
          throw new Error("[post_surface] Unable to acquire device");
        }),
        createFallbackCanvas: (old: HTMLCanvasElement) => {
          events.push("replace");
          assert.strictEqual(old, first);
          return fresh;
        },
        loadWebGlWasm: embedded(gl, async (target, scene, backend) => {
          events.push(backend);
          assert.strictEqual(target, fresh);
          const bridge = new InMemoryEngineBridge(scene, 320, 180);
          bridge.backend_name = () => backend;
          return bridge;
        }),
      };
      await assert.rejects(OgreRoot.create({ ...options, preferredBackend: "webgpu" }), /post_surface/);
      assert.deepEqual(events, ["webgpu"]);
      events.length = 0;
      const root = await OgreRoot.create(options);
      assert.strictEqual(root.canvas, fresh);
      assert.equal(root.backend, "webgl2");
      assert.deepEqual(events, ["webgpu", "replace", "webgl2"]);
      root.dispose();
    } finally {
      if (previous) Object.defineProperty(globalThis, "navigator", previous);
      else Reflect.deleteProperty(globalThis, "navigator");
    }
  });
});
