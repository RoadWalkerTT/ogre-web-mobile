import assert from "node:assert/strict";
import { test, type TestContext } from "node:test";
import { OgreRoot } from "./engine.js";
import { fc, propertyOptions } from "./property.test.helpers.js";
import { InMemoryEngineBridge } from "./wasm-bridge.js";

type Image = { meta: string; bytes: Uint8Array };

// Exercise the SDK's shared pending-image queue. Clear invalidates the borrowed
// bytes, so asynchronous work must use a per-import copy.
class Imports extends InMemoryEngineBridge {
  pending: Image[] = [];
  batches: Image[][] = [];
  uploads: { owner: bigint; id: number; bytes: number; srgb: boolean }[] = [];
  rollbacks: bigint[] = [];
  constructor() { super("imports", 32, 32); }
  override instantiate_gltf_bytes(parent: bigint, bytes: Uint8Array) {
    const result = super.instantiate_gltf_bytes(parent, bytes);
    this.pending = this.batches.shift()!;
    return result;
  }
  override pending_embedded_image_count() { return this.pending.length; }
  override pending_embedded_image_meta(i: number) { return this.pending[i]!.meta; }
  override pending_embedded_image_bytes(i: number) { return this.pending[i]!.bytes; }
  override clear_pending_embedded_images() {
    for (const image of this.pending) image.bytes.fill(0);
    this.pending = [];
  }
  override replace_gltf_import_texture_rgba(owner: bigint, id: number, _w: number, _h: number, rgba: Uint8Array, srgb: boolean) {
    this.uploads.push({ owner, id, bytes: rgba.byteLength, srgb });
  }
  override rollback_gltf_import(owner: bigint) {
    this.rollbacks.push(owner);
    return super.rollback_gltf_import(owner);
  }
}

function installDecoder(t: TestContext) {
  const original = ["createImageBitmap", "OffscreenCanvas"].map(
    key => [key, Object.getOwnPropertyDescriptor(globalThis, key)] as const
  );
  t.after(() => {
    for (const [key, descriptor] of original) {
      if (descriptor) Object.defineProperty(globalThis, key, descriptor);
      else Reflect.deleteProperty(globalThis, key);
    }
  });
  // Synthetic pixel storage stays tiny even for oversized header tests.
  Object.defineProperty(globalThis, "OffscreenCanvas", { configurable: true, value: class {
    getContext() {
      return {
        drawImage() {},
        getImageData: (_x: number, _y: number, w: number, h: number) => ({ data: new Uint8Array(w * h * 4) }),
      };
    }
  } });
  return (decode?: (blob: Blob) => Promise<unknown>) =>
    Object.defineProperty(globalThis, "createImageBitmap", { configurable: true, value: decode });
}

function header(format: string, w: number, h: number) {
  if (format === "gif") return Uint8Array.of(71, 73, 70, 56, 57, 97, w, w >> 8, h, h >> 8);
  if (format === "jpeg") return Uint8Array.of(255, 216, 255, 192, 0, 11, 8, h >> 8, h, w >> 8, w, 1, 1, 17, 0);
  if (format === "webp") {
    const bytes = new Uint8Array(30);
    bytes.set([82, 73, 70, 70, 22, 0, 0, 0, 87, 69, 66, 80, 86, 80, 56, 88, 10]);
    bytes.set([w - 1, (w - 1) >> 8, 0, h - 1, (h - 1) >> 8, 0], 24);
    return bytes;
  }
  const bytes = new Uint8Array(24);
  bytes.set([137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82]);
  const view = new DataView(bytes.buffer);
  view.setUint32(16, w);
  view.setUint32(20, h);
  return bytes;
}

const format = fc.constantFrom("png", "jpeg", "gif", "webp");
const payload = new Uint8Array(12);

test("property: glTF image limits reject truncated or oversized headers before browser allocation", async t => {
  const install = installDecoder(t);
  await fc.assert(fc.asyncProperty(format, fc.integer({ min: 1, max: 8192 }), fc.integer({ min: 1, max: 8192 }),
    fc.boolean(), fc.integer({ min: -1, max: 1 }), fc.boolean(), async (kind, w, h, truncate, slack, allowUnknownImageFormats) => {
      const bridge = new Imports();
      const bytes = header(kind, w, h);
      bridge.batches.push([{ meta: "1|image/" + kind + "|1", bytes: truncate ? bytes.slice(0, -1) : bytes }]);
      const root = new OgreRoot({ wasmEngine: bridge });
      let calls = 0;
      install(async () => { calls++; throw new Error("stop at decoder"); });
      const result = await root.getSceneManager().loadGltfWithTexturesDetailed(payload, undefined, {
        allowUnknownImageFormats, maxTotalDecodedTextureBytes: w * h * 4 + slack,
      });
      assert.equal(calls, Number(!truncate && w <= 4096 && h <= 4096 && slack >= 0));
      assert.equal(result.failedTextures.length, 1);
      assert.equal(bridge.pending.length, 0);
      root.dispose();
    }), propertyOptions);
});

test("property: concurrent glTF reservations, ownership and color space survive reordered decodes", async t => {
  const install = installDecoder(t);
  const item = fc.record({
    pixels: fc.integer({ min: 1, max: 12 }), srgb: fc.boolean(), fail: fc.boolean(), priority: fc.nat(100),
  });
  await fc.assert(fc.asyncProperty(fc.array(item, { minLength: 2, maxLength: 9 }),
    fc.integer({ min: 1, max: 45 }), fc.boolean(), async (items, capacity, dispose) => {
      const bridge = new Imports();
      // Exercise SDK accounting for bridge versions without native byte counters.
      Object.defineProperty(bridge, "resident_decoded_texture_bytes", { value: undefined });
      const root = new OgreRoot({ wasmEngine: bridge });
      const scene = root.getSceneManager();
      const completions: { index: number; blob: Blob; resume: () => void }[] = [];
      let index = 0;
      let closed = 0;
      install(blob => new Promise((resolve, reject) => {
        const i = index;
        const { pixels, fail } = items[i]!;
        completions.push({ index: i, blob, resume: () => {
          if (fail) reject(new Error("decode"));
          else resolve({ width: pixels, height: 1, close() { closed++; } });
        } });
      }));
      let free = capacity;
      const admitted = items.map(({ pixels }) => {
        if (pixels > free) return false;
        free -= pixels;
        return true;
      });
      const options = { maxTotalDecodedTextureBytes: capacity * 4, rollbackOnTextureError: true };
      const loads = items.map(({ pixels, srgb }, i) => {
        index = i;
        bridge.batches.push([{ meta: (20 + i) + "|image/gif|" + Number(srgb), bytes: header("gif", pixels, 1) }]);
        return scene.loadGltfWithTexturesDetailed(payload, undefined, options);
      });
      const settled = Promise.allSettled(loads);
      assert.deepEqual(completions.map(c => c.index), items.flatMap((_, i) => admitted[i] ? [i] : []));
      assert.deepEqual(bridge.pending, []);
      if (dispose) root.dispose();
      for (const c of completions.sort((a, b) => items[a.index]!.priority - items[b.index]!.priority)) {
        assert.deepEqual(new Uint8Array(await c.blob.arrayBuffer()), header("gif", items[c.index]!.pixels, 1));
        c.resume();
      }
      const results = await settled;
      const successes = completions.filter(c => !items[c.index]!.fail);
      assert.equal(closed, successes.length);
      assert.deepEqual(bridge.uploads, dispose ? [] : successes.map(({ index: i }) => ({
        owner: BigInt(i + 1), id: 20 + i, bytes: 4 * items[i]!.pixels, srgb: items[i]!.srgb,
      })));
      for (const [i, result] of results.entries()) {
        if (dispose && admitted[i]) {
          assert.equal(result.status, "rejected");
        } else {
          assert.equal(result.status, "fulfilled");
          const failed = !admitted[i] || items[i]!.fail;
          assert.equal(result.value.rolledBack, failed);
          assert.deepEqual(result.value.uploadedTextureIds, failed ? [] : [20 + i]);
        }
      }
      if (!dispose) {
        assert.equal(scene.getActiveNodeCount(), successes.length + 1);
        const remaining = capacity - successes.reduce((n, c) => n + items[c.index]!.pixels, 0);
        assert.equal(scene.getResidentDecodedTextureBytes(), 4 * (capacity - remaining));
        // Refill exactly the budget, including bytes released by failed decodes.
        if (remaining > 0) {
          bridge.batches.push([{ meta: "99|image/gif|1", bytes: header("gif", remaining, 1) }]);
          install(async () => ({ width: remaining, height: 1, close() {} }));
          const retry = await scene.loadGltfWithTexturesDetailed(payload, undefined, options);
          assert.deepEqual(retry.uploadedTextureIds, [99]);
        }
      }
      root.dispose();
    }), propertyOptions);
});

test("property: glTF strict, explicit and callback failures roll back only their own import", async t => {
  const install = installDecoder(t);
  await fc.assert(fc.asyncProperty(fc.array(fc.boolean(), { maxLength: 6 }), fc.boolean(),
    fc.option(fc.boolean(), { nil: undefined }), fc.boolean(), fc.boolean(),
    async (valid, strictTextures, rollback, missingDecoder, callbackThrows) => {
      const bridge = new Imports();
      Object.defineProperty(bridge, "resident_decoded_texture_bytes", { value: undefined });
      const root = new OgreRoot({ wasmEngine: bridge });
      const scene = root.getSceneManager();
      const sibling = scene.getRootSceneNode().createChildSceneNode("unrelated");
      bridge.batches.push(valid.map((ok, i) => ({
        meta: ok ? i + "|image/png|0" : "missing fields", bytes: header("png", 2, 1),
      })));
      install(missingDecoder ? undefined : async () => ({ width: 2, height: 1, close() {} }));
      const uploaded = valid.filter(ok => ok && !missingDecoder).length;
      const failures = valid.length - uploaded;
      const undo = failures > 0 && (rollback ?? strictTextures);
      const callbacks: number[] = [];
      const promise = scene.loadGltfWithTexturesDetailed(payload, undefined, {
        strictTextures, ...(rollback === undefined ? {} : { rollbackOnTextureError: rollback }),
        onTextureError() {
          callbacks.push(bridge.rollbacks.length);
          if (callbackThrows) throw new Error("host callback");
        },
      });
      if (failures && (strictTextures || callbackThrows)) {
        await assert.rejects(promise, callbackThrows ? /host callback/ : /Failed to decode/);
      } else {
        const result = await promise;
        assert.equal(result.rolledBack, undo);
        assert.equal(result.failedTextures.length, failures);
      }
      assert.deepEqual(bridge.rollbacks, undo ? [1n] : []);
      assert.deepEqual(callbacks, Array(callbackThrows ? Math.min(1, failures) : failures).fill(Number(undo)));
      assert.equal(bridge.uploads.length, uploaded);
      assert.equal(scene.getResidentDecodedTextureBytes(), undo ? 0 : uploaded * 8);
      assert.equal(scene.getActiveNodeCount(), undo ? 2 : 3);
      assert.equal(sibling.isAlive, true);
      root.dispose();
    }), propertyOptions);
});

test("property: unprobed formats require opt-in and actual pixels must still fit after decode", async t => {
  const install = installDecoder(t);
  await fc.assert(fc.asyncProperty(fc.boolean(), fc.boolean(), fc.integer({ min: 1, max: 16 }),
    fc.integer({ min: 1, max: 16 }), fc.integer({ min: 1, max: 128 }),
    async (unknown, allowUnknownImageFormats, w, h, maxDecodedTexturePixels) => {
      const bridge = new Imports();
      bridge.batches.push([unknown ? {
        meta: "3|image/other|1", bytes: Uint8Array.of(1, 2, 3, 4),
      } : { meta: "3|image/png|1", bytes: header("png", 1, 1) }]);
      const root = new OgreRoot({ wasmEngine: bridge });
      let decoded = 0;
      let closed = 0;
      install(async () => {
        decoded++;
        return { width: w, height: h, close() { closed++; } };
      });
      const result = await root.getSceneManager().loadGltfWithTexturesDetailed(payload, undefined, {
        allowUnknownImageFormats, maxDecodedTexturePixels, rollbackOnTextureError: true,
      });
      const admitted = !unknown || allowUnknownImageFormats;
      const accepted = admitted && w * h <= maxDecodedTexturePixels;
      assert.equal(decoded, Number(admitted));
      assert.equal(closed, decoded);
      assert.equal(result.rolledBack, !accepted);
      assert.deepEqual(bridge.uploads, accepted ? [{ owner: 1n, id: 3, bytes: w * h * 4, srgb: true }] : []);
      root.dispose();
    }), propertyOptions);
});
