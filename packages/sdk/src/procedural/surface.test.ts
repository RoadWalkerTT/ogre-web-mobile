import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { Vector2 } from "./math.js";
import {
  Color, DataTexture, DoubleSide, MeshBasicMaterial, MeshStandardMaterial,
  packPbrMaterial, preparePbrPixels, RepeatWrapping, TextureLoader,
} from "./surface.js";

describe("procedural material colours", () => {
  it("round-trips all packed sRGB channels and preserves linear values", () => {
    for (let i = 0; i < 256; i++) {
      const packed = (i << 16) | ((255 - i) << 8) | (i ^ 127);
      assert.equal(new Color(packed).getHex(), packed);
    }
    assert.ok(Math.abs(new Color(0x808080).r - 0.2158605) < 1e-7);
    assert.equal(new Color("#a2f").getHexString(), "aa22ff");
    assert.equal(new Color("white").getHex(), 0xffffff);
    const hdr = new Color(2, 0, -1);
    assert.equal(hdr.getHex(), 0xff0000);
    assert.deepEqual(hdr.toArray(new Float32Array(4), 1), new Float32Array([0, 2, 0, -1]));
  });

  it("rounds arbitrary linear tints consistently with the sRGB transfer function", () => {
    const tint = new Color();
    for (let i = 0; i < 65536; i++) {
      const linear = i / 65535;
      const srgb = linear <= 0.0031308 ? linear * 12.92 : 1.055 * linear ** (1 / 2.4) - 0.055;
      assert.equal(tint.setRGB(0, 0, linear).getHex(), Math.round(255 * srgb));
    }
  });
});

describe("procedural textures and materials", () => {
  it("validates RGBA layout, shares pixel storage and transforms UVs", () => {
    const bytes = new Uint8Array(8);
    assert.throws(() => new DataTexture(bytes, 1, 1), RangeError);
    const map = new DataTexture(bytes, 2, 1);
    assert.equal(map.image.data, bytes);
    assert.equal(map.flipY, false);
    map.wrapS = RepeatWrapping;
    map.offset.set(0.25, 0.5);
    map.repeat.set(2, 4);
    map.updateMatrix();
    const uv = new Vector2(0.25, 0.5).applyMatrix3(map.matrix);
    assert.equal(uv.x, 0.75);
    assert.equal(uv.y, 2.5);
  });

  it("keeps material variants independent while sharing maps", () => {
    const map = new DataTexture(new Uint8Array(4), 1, 1);
    const original = new MeshStandardMaterial({ color: 0x123456, map, roughness: 0.3, depthWrite: false });
    original.normalScale.set(0.4, 0.8);
    original.userData.coat = 17;
    const variant = original.clone();
    assert.ok(variant instanceof MeshStandardMaterial);
    assert.equal(variant.map, map);
    assert.equal(variant.roughness, 0.3);
    assert.equal(variant.depthWrite, false);
    assert.equal(variant.normalScale.x, 0.4);
    variant.color.setHex(0);
    variant.normalScale.setScalar(1);
    variant.userData.coat = 3;
    assert.equal(original.userData.coat, 17);
    assert.equal(original.color.getHex(), 0x123456);
    assert.equal(original.normalScale.x, 0.4);
  });

  it("packs four validated tint regions only when supplied", () => {
    const material = new MeshStandardMaterial();
    const ordinary = packPbrMaterial(material, () => -1);
    assert.equal(ordinary.length, 19);
    const pack = (regions: Float32Array) => packPbrMaterial(material, () => -1, { regions });
    const regions = new Float32Array(16);
    regions.set([4, 0, 1.25, 1], 12);
    const packed = pack(regions);
    assert.deepEqual(packed.slice(0, 19), ordinary);
    assert.deepEqual(packed.slice(19), regions);
    regions.fill(0);
    assert.equal(packed[31], 4);
    for (const length of [0, 4, 15, 17]) assert.throws(() => pack(new Float32Array(length)), RangeError);
    for (const [i, value] of [[0, -1], [14, 4.1], [3, 1.01], [15, NaN]] as const) {
      regions.fill(0);
      regions[i] = value;
      assert.throws(() => pack(regions), RangeError);
    }
  });

  it("encodes linear ORM, emissive, clearcoat and independent instance tint", () => {
    const ormMap = new DataTexture(new Uint8Array([97, 121, 56, 255]), 1, 1);
    const m = new MeshStandardMaterial({
      color: 0x808080, roughness: 0.75, metalness: 0.5, ormMap, emissiveMap: ormMap,
      roughnessMap: ormMap, aoStrength: 0.625, clearcoat: 0.125, clearcoatRoughness: 0.25,
      side: DoubleSide, alphaTest: 0.5,
    }).clone();
    const tint = m.color.clone().multiply(new Color(1, 0.5, 0.25));
    const record = packPbrMaterial(m, (texture, usage) => {
      assert.equal(texture, ormMap);
      assert.ok(usage === "orm" || usage === "emissive");
      return usage === "orm" ? 3 : 4;
    }, { base: tint });
    assert.deepEqual(record.slice(0, 3), Float32Array.from(tint.toArray()));
    assert.equal(m.color.getHex(), 0x808080);
    assert.deepEqual(Array.from(record.slice(3)), [
      1, 0.75, 0.5, 0, 0, 0, -1, -1, 4, 1, 1, 0.5, 3, 0.625, 0.125, 0.25,
    ]);
    const bytes = ormMap.image.data;
    assert.equal(preparePbrPixels(bytes, "orm"), bytes);
    assert.deepEqual(Array.from(preparePbrPixels(bytes, "roughness")), [255, 121, 255, 255]);
    assert.deepEqual(Array.from(bytes), [97, 121, 56, 255]);
    m.ormMap = null;
    assert.equal(packPbrMaterial(m, (_, usage) => usage === "roughness" ? 5 : 0)[15], 5);
  });

  it("keeps unlit materials independent of coat maps and reuses the base texture", () => {
    const map = new DataTexture(new Uint8Array(4), 1, 1);
    const unlit = new MeshBasicMaterial({ map, ormMap: map, clearcoat: 1, transparent: true });
    const record = packPbrMaterial(unlit, (_, usage) => {
      assert.equal(usage, "color");
      return 2;
    });
    assert.deepEqual(Array.from(record.slice(0, 3)), [0, 0, 0]);
    assert.deepEqual(Array.from(record.slice(9, 12)), [2, -1, 2]);
    assert.deepEqual(Array.from(record.slice(14, 18)), [-2, -1, 1, 0]);
  });

  it("publishes an image only after decoding and propagates load failures", async () => {
    const saved = Object.getOwnPropertyDescriptor(globalThis, "Image");
    class TestImage {
      onload?: () => void;
      onerror?: () => void;
      set src(url: string) {
        queueMicrotask(() => url === "missing" ? this.onerror?.() : this.onload?.());
      }
    }
    Object.defineProperty(globalThis, "Image", { value: TestImage, configurable: true });
    try {
      const loader = new TextureLoader();
      const pending = loader.load("local");
      assert.equal(pending.image === null, true);
      await Promise.resolve();
      assert.ok(pending.image instanceof TestImage);
      assert.equal(pending.version, 1);
      await assert.rejects(loader.loadAsync("missing"), /Unable to load/);
    } finally {
      if (saved) Object.defineProperty(globalThis, "Image", saved);
      else Reflect.deleteProperty(globalThis, "Image");
    }
  });
});
