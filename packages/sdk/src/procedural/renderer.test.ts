import { strict as assert } from "node:assert";
import { describe, it } from "node:test";
import { fc, propertyOptions } from "../property.test.helpers.js";
import { BufferGeometry, DynamicDrawUsage, Float32BufferAttribute, PlaneGeometry } from "./geometry.js";
import { Matrix4 } from "./math.js";
import { observeSurface, type RenderDevice } from "./render-device.js";
import { ProceduralRenderer } from "./renderer.js";
import {
  Bone, DirectionalLight, Group, InstancedMesh, Mesh, PerspectiveCamera, PointLight, Scene, Skeleton, SkinnedMesh,
} from "./scene.js";
import { Color, DataTexture, Material, SRGBColorSpace } from "./surface.js";

// Copy command buffers at the device boundary. The renderer reuses them on the next submission.
class Device implements RenderDevice {
  meshes: { vertices: number[]; skinned: boolean; dynamic: boolean }[] = [];
  materials: number[][] = [];
  textures: { bytes: number[]; srgb: boolean }[] = [];
  instances: number[] = [];
  shapes: number[] = [];
  weights: number[][] = [];
  palettes: number[][] = [];
  updates: number[][] = [];
  view: number[] = [];
  lights: number[] = [];
  rows: number[][] = [];
  profiles: boolean[] = [];
  sample: number[] = [];
  reads = 0;
  resets = 0;
  frees = 0;

  mesh(vertices: Float32Array, _indices: Uint32Array, skinned: boolean, dynamic: boolean) {
    return this.meshes.push({ vertices: [...vertices], skinned, dynamic });
  }
  instance(source: number) { return 1000 + this.instances.push(source); }
  shape(id: number) { this.shapes.push(id); }
  morph(id: number, weights: number[]) { this.weights.push([id, ...weights]); }
  skin(slot: number, palette: Float32Array) { this.palettes.push([slot, ...palette]); }
  update(id: number, first: number, positions: Float32Array, normals: Float32Array) {
    this.updates.push([id, first, ...positions, ...normals]);
  }
  material(p: Float32Array) { return this.materials.push([...p]); }
  texture(_w: number, _h: number, bytes: Uint8Array, srgb: boolean) {
    return this.textures.push({ bytes: [...bytes], srgb });
  }
  draw(camera: Float32Array, lights: Float32Array, draws: Float32Array) {
    this.view = [...camera];
    this.lights = [...lights];
    assert.equal(draws.length % 20, 0);
    this.rows = Array.from({ length: draws.length / 20 }, (_, i) => [...draws.subarray(i * 20, i * 20 + 20)]);
    return this.rows.length ? 1 : 0; // One batched draw regardless of instance count.
  }
  last_upload_bytes() { return 160; }
  last_vertex_allocations() { return 3; }
  last_index_allocations() { return 2; }
  resource_stats() { return Uint32Array.of(5, 4, 3, 2048); }
  reset_resources() { this.resets++; }
  profile(enabled: boolean) { this.profiles.push(enabled); return true; }
  gpu_times() { this.reads++; return Float64Array.from(this.sample); }
  free() { this.frees++; }
}

function fixture() {
  const api = new Device();
  const renderer = new ProceduralRenderer(api, { pointScale: 2, directionalScale: 0.5 });
  const scene = new Scene(), camera = new PerspectiveCamera(90, 1, 0.25, 100);
  camera.position.z = 5;
  const draw = () => renderer.render(scene, camera);
  return { api, renderer, scene, camera, draw };
}

function texture() {
  const map = new DataTexture(Uint8Array.of(10, 20, 30, 255), 1, 1);
  map.colorSpace = SRGBColorSpace;
  return map;
}

describe("ProceduralRenderer", () => {
  it("invalidates static stream attributes and topology after replacement or revision", () => {
    const { scene, api, draw } = fixture();
    const g = new BufferGeometry().setAttribute("position", new Float32BufferAttribute([0,0,0,1,0,0,0,1,0], 3));
    const mesh = new Mesh(g, new Material());
    mesh.frustumCulled = false;
    scene.add(mesh);
    draw();
    g.setAttribute("position", new Float32BufferAttribute([9,0,0,1,0,0,0,1,0], 3));
    draw();
    assert.equal(api.meshes.length, 2);
    assert.equal(api.meshes[1]!.vertices[0], 9);
    g.setAttribute("normal", new Float32BufferAttribute([0,0,1,0,0,1,0,0,1], 3));
    draw();
    assert.equal(api.meshes.length, 3);
    g.getAttribute("normal").setXYZ(0,1,0,0).needsUpdate = true;
    draw();
    assert.equal(api.meshes.length, 4);
    assert.equal(api.meshes[3]!.vertices[3], 1);
    g.setIndex([2,1,0]);
    draw();
    assert.equal(api.meshes.length, 5);
    g.index!.setX(0,0).needsUpdate = true;
    draw();
    assert.equal(api.meshes.length, 6);
    g.setAttribute("uv", new Float32BufferAttribute([0,0,1,0,0,1], 2));
    draw();
    assert.equal(api.meshes.length, 7);
    g.setAttribute("color", new Float32BufferAttribute([0,1,0,0,1,0,0,1,0], 3));
    draw();
    assert.equal(api.meshes.length, 8);
    draw();
    assert.equal(api.meshes.length, 8);
  });

  it("updates replaced dynamic position arrays and refreshes bounds before culling", () => {
    const { scene, api, draw } = fixture();
    const far = [100,0,0,101,0,0,100,1,0];
    const near = [0,0,0,1,0,0,0,1,0];
    const g = new BufferGeometry().setAttribute("position", new Float32BufferAttribute(far,3).setUsage(DynamicDrawUsage));
    scene.add(new Mesh(g, new Material()));
    assert.equal(draw(), 0);
    const p = g.getAttribute("position");
    p.array.set(near);
    p.needsUpdate = true;
    assert.equal(draw(), 1);
    g.setAttribute("position", new Float32BufferAttribute([0.5,0,0,1,0,0,0,1,0],3).setUsage(DynamicDrawUsage));
    assert.equal(draw(), 1);
    assert.equal(api.meshes.length, 1);
    assert.equal(api.updates.length, 1);
    assert.equal(api.updates[0]![2], 0.5);
  });

  it("packs world transforms, lens and light data, then clears the previous frame", () => {
    const { api, scene, draw } = fixture();
    const mesh = new Mesh(new PlaneGeometry(), new Material());
    mesh.castShadow = true;
    mesh.position.x = 1;
    const sun = new DirectionalLight(0xffffff, 4), lamp = new PointLight(0xff0000, 3, 12);
    sun.position.y = 2;
    lamp.position.set(1, 0, 3);
    const group = new Group().add(mesh, lamp);
    group.position.y = 1;
    scene.add(sun, group);
    assert.equal(draw(), 1);
    assert.deepEqual(api.rows[0]!.slice(0, 4), [1, 1, 0, 1]);
    assert.deepEqual(api.rows[0]!.slice(16), [1, 1, 0, 1]);
    assert.deepEqual(api.view.slice(0, 3), [0, 0, 5]);
    assert.equal(api.view[5], -1);
    assert.deepEqual(api.view.slice(9, 12), [Math.fround(Math.PI / 2), 0.25, 100]);
    assert.deepEqual(api.lights, [0, -1, 0, 1, 1, 1, 2, 0, 1, 1, 3, 1, 0, 0, 6, 12]);
    group.visible = sun.visible = false;
    assert.equal(draw(), 0);
    assert.deepEqual(api.lights, []);
    assert.deepEqual(api.rows, []);
    for (let i = 0; i < 5; ++i) scene.add(new PointLight(0xffffff));
    assert.throws(draw, /four lights/);
  });

  it("culls before upload, with inclusive minimum and exclusive maximum distance", () => {
    const { api, scene, draw } = fixture();
    const mesh = new Mesh(new PlaneGeometry(), new Material());
    scene.add(mesh);
    mesh.position.x = 100;
    assert.equal(draw(), 0);
    mesh.position.x = 0;
    mesh.userData.maxDistance = 5;
    assert.equal(draw(), 0);
    mesh.userData = { minDistance: 5 };
    mesh.material.colorWrite = false;
    assert.equal(draw(), 0);
    assert.equal(api.meshes.length, 0);
    mesh.material.colorWrite = true;
    assert.equal(draw(), 1);
    mesh.position.z = 1;
    assert.equal(draw(), 0);
  });

  it("fits the foreground to the camera and suppresses duplicate shadow casting", () => {
    const { renderer, api, scene, camera, draw } = fixture();
    const mesh = new Mesh(new PlaneGeometry(), new Material());
    mesh.castShadow = true;
    mesh.position.set(1, 2, -4);
    const foreground = { scene: new Scene().add(mesh), camera: new PerspectiveCamera(90, 2, 0.25, 100) };
    renderer.render(scene, camera, {
      foreground, foregroundScale: 0.5,
      extraTransform: (_obj, world) => new Matrix4().makeScale(1, -1, 1).multiply(world),
    });
    assert.deepEqual(api.rows.map(r => [r[3], ...r.slice(16, 19)]), [[1, 0.25, 1, 3], [0, 0.25, -1, 3]]);
    scene.add(mesh);
    draw();
    assert.equal(api.rows.length, 1);
    assert.deepEqual(api.rows[0]!.slice(16, 19), [1, 2, -4]);
  });

  it("shares geometry by UV layout and invalidates only changed texture and surface variants", () => {
    const { scene, api, draw } = fixture();
    const geometry = new PlaneGeometry(), a = texture(), b = texture();
    const material = new Material({ map: a });
    scene.add(new Mesh(geometry, material), new Mesh(geometry, new Material({ map: b })));
    draw();
    draw();
    assert.deepEqual([api.meshes.length, api.textures.length, api.materials.length], [1, 2, 2]);
    a.image.data[0] = 200;
    a.needsUpdate = true;
    draw();
    assert.deepEqual(api.textures[2], { bytes: [200, 20, 30, 255], srgb: true });
    assert.deepEqual(api.rows.map(r => r.slice(0, 2)), [[1, 3], [1, 2]]);
    b.offset.x = 0.5;
    b.needsUpdate = true;
    draw();
    assert.equal(api.meshes[1]!.vertices[6]! - api.meshes[0]!.vertices[6]!, 0.5);
    assert.deepEqual(api.rows.map(r => r.slice(0, 2)), [[1, 3], [2, 4]]);
    material.roughness = 0.25;
    material.needsUpdate = true;
    draw();
    assert.equal(api.materials[4]![4], 0.25);
    assert.equal(api.textures.length, 4);
  });

  it("streams dirty positions once with fallback normals and no mesh reallocation", () => {
    const { scene, api, draw } = fixture();
    const p = new Float32BufferAttribute([0, 0, 0, 1, 0, 0, 0, 1, 0], 3).setUsage(DynamicDrawUsage);
    scene.add(new Mesh(new BufferGeometry().setAttribute("position", p), new Material()));
    draw();
    p.setX(0, -1).needsUpdate = true;
    draw();
    draw();
    assert.equal(api.meshes.length, 1);
    assert.equal(api.meshes[0]!.dynamic, true);
    assert.deepEqual(api.updates, [[1, 0, ...p.array, 0, 1, 0, 0, 1, 0, 0, 1, 0]]);
  });

  it("shares morph sources while retaining independent poses and skin palettes", () => {
    const { scene, api, draw } = fixture();
    const g = new PlaneGeometry(), mat = new Material();
    g.morphAttributes.position = [g.attributes.position!.clone()];
    const n = g.attributes.position!.count;
    g.setAttribute("skinIndex", new Float32BufferAttribute(new Float32Array(n * 4), 4));
    g.setAttribute("skinWeight", new Float32BufferAttribute(Array(n).fill([1, 0, 0, 0]).flat(), 4));
    for (const x of [1, 2]) {
      const bone = new Bone(), mesh = new SkinnedMesh(g, mat);
      bone.position.x = x;
      mesh.position.x = -1;
      mesh.add(bone);
      mesh.bind(new Skeleton([bone], [new Matrix4()]), new Matrix4());
      mesh.morphTargetInfluences[0] = x / 4;
      scene.add(mesh);
    }
    draw();
    draw();
    assert.equal(api.meshes[0]!.skinned, true);
    assert.deepEqual(api.shapes, [1]);
    assert.deepEqual(api.instances, [1]);
    assert.deepEqual(api.weights.slice(-2), [[1, 0.25], [1001, 0.5]]);
    assert.deepEqual(api.palettes.slice(-2).map(p => [p[0], p[13]]), [[1, 1], [2, 2]]);
    assert.deepEqual(api.rows.map(r => r[2]), [1, 2]);
  });

  it("batches exact pose partitions once and reuses slots after hiding, resetting or a failed upload", () => {
    class Atlas extends Device {
      counts: number[] = [];
      packed: number[] = [];
      calls = 0;
      fail = false;
      skin_batch(counts: Uint8Array, data: Float32Array) {
        if (this.fail) throw new Error("Rejected atlas");
        this.calls++;
        this.counts = [...counts];
        this.packed = [...data];
      }
    }
    const api = new Atlas(), renderer = new ProceduralRenderer(api);
    const camera = new PerspectiveCamera(90, 1, 0.25, 100), scene = new Scene();
    camera.position.z = 5;
    const draw = () => renderer.render(scene, camera);
    const g = new PlaneGeometry(), material = new Material(), n = g.attributes.position!.count;
    g.setAttribute("skinIndex", new Float32BufferAttribute(new Float32Array(n * 4), 4));
    g.setAttribute("skinWeight", new Float32BufferAttribute(Array(n).fill([1, 0, 0, 0]).flat(), 4));
    const meshes: SkinnedMesh[] = [];
    for (let i = 0; i < 14; i++) {
      const bones = Array.from({ length: 26 }, () => new Bone());
      bones[0]!.position.x = i + 1;
      const rig = new Skeleton(bones, bones.map(() => new Matrix4()));
      scene.add(...bones);
      for (let part = 0; part < 2; part++) {
        const mesh = new SkinnedMesh(g, material);
        mesh.bind(rig, new Matrix4());
        meshes.push(mesh);
        scene.add(mesh);
      }
    }
    draw();
    assert.equal(api.calls, 1);
    assert.equal(api.meshes.length, 1);
    assert.equal(api.palettes.length, 0);
    assert.deepEqual(api.counts, Array(14).fill(26));
    assert.equal(api.packed.length, 14 * 26 * 16);
    for (let i = 0; i < 14; i++) {
      assert.equal(api.packed[26 * 16 * i + 12], i + 1);
      assert.equal(api.rows[2 * i]![2], i + 1);
      assert.equal(api.rows[2 * i + 1]![2], i + 1);
    }
    meshes[0]!.visible = false;
    meshes[1]!.visible = false;
    meshes[3]!.position.x = 1;
    meshes[5]!.bindMatrix.makeTranslation(0.5, 0, 0);
    api.fail = true;
    assert.throws(draw, /Rejected atlas/);
    api.fail = false;
    draw();
    assert.equal(api.calls, 2);
    assert.equal(api.counts.length, 15);
    assert.deepEqual(api.rows.slice(0, 4).map(r => r[2]), [1, 2, 3, 4]);
    assert.deepEqual([0, 1, 2, 3].map(i => api.packed[26 * 16 * i + 12]), [2, 1, 3, 3.5]);
    renderer.reset();
    draw();
    assert.equal(api.meshes.length, 2);
    assert.equal(api.calls, 3);
    assert.equal(api.counts.length, 15);
  });

  it("matches dynamic instance culling across block boundaries, camera changes and edited transforms", () => {
    const { scene, api, camera, draw } = fixture();
    const batch = new InstancedMesh(new PlaneGeometry(), new Material(), 35);
    const group = new Group().add(batch);
    scene.add(group);
    for (let i = 0; i < 35; i++) batch.setMatrixAt(i, new Matrix4().makeTranslation(i < 32 ? 100 : i - 33, 0, 0));
    draw();
    assert.deepEqual(api.rows.map(r => r[16]), [-1, 0, 1]);
    camera.position.x = 100;
    draw();
    assert.equal(api.rows.length, 32);
    camera.position.x = 0;
    batch.setMatrixAt(0, new Matrix4());
    batch.count--;
    group.position.x = 2;
    batch.castShadow = true;
    draw();
    assert.deepEqual(api.rows.map(r => [r[16], r[3]]), [[2, 1], [1, 1], [2, 1]]);
    const cached = api.rows;
    batch.instanceMatrix.setUsage(DynamicDrawUsage);
    draw();
    assert.deepEqual(api.rows, cached);
  });

  it("invalidates cached instance rows for tint, texture and base color changes", () => {
    const { scene, api, draw } = fixture();
    const map = texture(), batch = new InstancedMesh(new PlaneGeometry(), new Material({ map }), 2);
    scene.add(batch);
    batch.setMatrixAt(0, new Matrix4());
    batch.setMatrixAt(1, new Matrix4());
    batch.setColorAt(0, new Color(0xff0000));
    draw();
    assert.deepEqual(api.rows.map(r => r[1]), [1, 2]);
    batch.setColorAt(1, new Color(0xff0000));
    draw();
    assert.deepEqual(api.rows.map(r => r[1]), [1, 1]);
    batch.material.color.setRGB(0.5, 1, 1);
    draw();
    assert.deepEqual(api.materials[2]!.slice(0, 3), [0.5, 0, 0]);
    map.needsUpdate = true;
    draw();
    assert.deepEqual(api.rows.map(r => r[1]), [4, 4]);
    assert.equal(api.textures.length, 2);
  });

  it("reports physical index allocations and the equivalent 32-bit budget", () => {
    const { api, renderer } = fixture();
    Object.assign(api, { index_buffer_stats: () => new Float64Array([2, 1, 28, 36]) });
    assert.deepEqual(renderer.resources(), {
      meshes: 5, materials: 4, textures: 3, residentAssetBytes: 2048,
      indexBuffers16: 2, indexBuffers32: 1, indexBytes: 28, equivalentIndexBytes32: 36,
    });
  });

  it("recreates cached resources after reset and releases a device exactly once", () => {
    const { scene, api, renderer, draw } = fixture();
    const batch = new InstancedMesh(new PlaneGeometry(), new Material({ map: texture() }), 1);
    batch.setMatrixAt(0, new Matrix4());
    scene.add(batch);
    draw();
    assert.deepEqual(renderer.resources(), { meshes: 5, materials: 4, textures: 3, residentAssetBytes: 2048 });
    renderer.reset();
    assert.deepEqual([api.resets, api.meshes.length, api.textures.length], [1, 1, 1]);
    draw();
    assert.deepEqual(api.rows[0]!.slice(0, 2), [2, 2]);
    assert.equal(api.textures.length, 2);
    renderer.dispose();
    renderer.dispose();
    assert.equal(api.frees, 1);
    for (const call of [draw, () => renderer.reset(), () => renderer.resources()]) assert.throws(call, /disposed/i);
  });

  it("profiles batched draws separately from instances and accepts delayed GPU samples", () => {
    const { scene, api, renderer, draw } = fixture();
    const geometry = new PlaneGeometry(), material = new Material();
    scene.add(new Mesh(geometry, material), new Mesh(geometry, material));
    draw();
    assert.equal(api.reads, 0);
    const { profiler } = renderer;
    profiler.enable();
    draw();
    assert.equal(profiler.latest?.gpu, null);
    api.sample = [1, 2, 3, 4, 5];
    draw();
    const { collectMs, submitMs, ...stats } = profiler.latest!;
    assert.ok(collectMs >= 0 && submitMs >= 0);
    assert.deepEqual(stats, {
      frame: 2, instances: 2, draws: 1, uploadBytes: 160, newVertexBuffers: 3, newIndexBuffers: 2,
      gpu: { sequence: 1, preSkinMs: 2, shadowsMs: 3, sceneMs: 4, postMs: 5 },
    });
    profiler.enable(false);
    draw();
    assert.equal(profiler.latest, null);
    assert.deepEqual(api.profiles, [true, false]);
    assert.equal(api.reads, 2);
  });

  it("reads an optional GPU breakdown without polling the previous timer API", () => {
    const { renderer, api, draw } = fixture();
    const { profiler } = renderer;
    let reads = 0;
    Object.assign(api, {
      gpu_profile() {
        return ++reads === 1 ? new Float64Array() : Float64Array.of(9, 0, 0, 4, 1, 3, 0, -1, 0, 2);
      },
    });
    draw();
    assert.equal(reads, 0);
    profiler.enable();
    draw();
    assert.equal(profiler.latest?.gpu, null);
    draw();
    assert.deepEqual(profiler.latest?.gpu, {
      sequence: 9, preSkinMs: 0, shadowsMs: 0, sceneMs: 4, postMs: 1,
      mainMs: 3, visibilityMs: 0, bloomMs: null, preSkinRecorded: false, skippedFrames: 2,
    });
    assert.equal(api.reads, 0);
    assert.equal(reads, 2);
  });

  it("does not leak skin slots or cache broken morph records when shape upload fails", () => {
    const { scene, api, draw } = fixture();
    const g = new PlaneGeometry(), mat = new Material();
    g.morphAttributes.position = [g.attributes.position!.clone(), g.attributes.position!.clone()];
    const n = g.attributes.position!.count;
    g.setAttribute("skinIndex", new Float32BufferAttribute(new Float32Array(n * 4), 4));
    g.setAttribute("skinWeight", new Float32BufferAttribute(Array(n).fill([1, 0, 0, 0]).flat(), 4));
    const bone = new Bone(), mesh = new SkinnedMesh(g, mat);
    mesh.add(bone);
    mesh.bind(new Skeleton([bone], [new Matrix4()]), new Matrix4());
    mesh.morphTargetInfluences[0] = 0.5;
    scene.add(mesh);

    let failSecondShape = true;
    const origShape = api.shape.bind(api);
    let shapeCalls = 0;
    api.shape = (id: number) => {
      shapeCalls += 1;
      if (failSecondShape && shapeCalls === 2) throw new Error("shape budget exceeded");
      origShape(id);
    };
    assert.throws(draw, /shape budget exceeded/);
    assert.equal(api.weights.length, 0);

    failSecondShape = false;
    assert.equal(draw(), 1);
    assert.equal(api.rows[0]![2], 1);
    assert.deepEqual(api.palettes[0]![0], 1);
  });

  it("reuses texture and material slots in place when device update hooks exist", () => {
    const updatedTextures: { id: number; bytes: number[]; srgb: boolean }[] = [];
    const updatedMaterials: { id: number; params: number[] }[] = [];
    class UpdatingDevice extends Device {
      update_texture(id: number, _w: number, _h: number, bytes: Uint8Array, srgb: boolean) {
        updatedTextures.push({ id, bytes: [...bytes], srgb });
      }
      update_material(id: number, params: Float32Array) {
        updatedMaterials.push({ id, params: [...params] });
      }
    }
    const api = new UpdatingDevice();
    const renderer = new ProceduralRenderer(api);
    const scene = new Scene(), camera = new PerspectiveCamera(90, 1, 0.25, 100);
    camera.position.z = 5;
    const map = texture(), mat = new Material({ map });
    const batch = new InstancedMesh(new PlaneGeometry(), mat, 2);
    batch.setMatrixAt(0, new Matrix4());
    batch.setMatrixAt(1, new Matrix4());
    batch.setColorAt(0, new Color(0xff0000));
    batch.setColorAt(1, new Color(0x00ff00));
    scene.add(batch);

    renderer.render(scene, camera);
    assert.equal(api.textures.length, 1);
    assert.equal(api.materials.length, 2);

    map.image.data[0] = 180;
    map.needsUpdate = true;
    renderer.render(scene, camera);
    assert.equal(api.textures.length, 1);
    assert.equal(api.materials.length, 2);
    assert.equal(updatedTextures.length, 1);
    assert.equal(updatedTextures[0]!.id, 1);
    assert.equal(updatedTextures[0]!.bytes[0], 180);
    assert.equal(updatedMaterials.length, 2);

    mat.roughness = 0.25;
    mat.needsUpdate = true;
    renderer.render(scene, camera);
    assert.equal(api.materials.length, 2);
    assert.equal(updatedMaterials.length, 4);
    assert.equal(updatedMaterials[2]!.params[4], 0.25);

    // Replacing texture.image without bumping texture.version must also upload in place.
    map.image = { data: Uint8Array.of(99, 88, 77, 255), width: 1, height: 1 };
    renderer.render(scene, camera);
    assert.equal(api.textures.length, 1);
    assert.equal(updatedTextures.length, 2);
    assert.equal(updatedTextures[1]!.bytes[0], 99);
  });

  it("rejects mismatched UV transforms across textures on the same procedural material", () => {
    const { scene, draw } = fixture();
    const map = texture(), normalMap = texture();
    normalMap.offset.x = 0.5;
    normalMap.needsUpdate = true;
    scene.add(new Mesh(new PlaneGeometry(), new Material({ map, normalMap })));
    assert.throws(draw, /identical UV transform/i);

    normalMap.offset.x = 0;
    normalMap.needsUpdate = true;
    assert.equal(draw(), 1);
  });
});

describe("observeSurface", () => {
  it("waits for WebGL restoration and removes both event listeners", () => {
    const canvas = new EventTarget() as HTMLCanvasElement, events: string[] = [];
    const stop = observeSurface(canvas, "webgl2", () => events.push("lost"), () => events.push("restored"));
    assert.equal(canvas.dispatchEvent(new Event("webglcontextlost", { cancelable: true })), false);
    assert.deepEqual(events, ["lost"]);
    canvas.dispatchEvent(new Event("webglcontextrestored"));
    stop();
    canvas.dispatchEvent(new Event("webglcontextlost"));
    canvas.dispatchEvent(new Event("webglcontextrestored"));
    assert.deepEqual(events, ["lost", "restored"]);
  });

  it("ignores stale WebGPU loss notifications after replacing the device", async () => {
    const device = { lost: Promise.resolve() }, events: string[] = [];
    const canvas = { getContext: () => ({ getConfiguration: () => ({ device }) }) } as unknown as HTMLCanvasElement;
    const watch = (name: string) => observeSurface(canvas, "webgpu", () => events.push(name), () => events.push("renew"));
    watch("old")();
    watch("current");
    await device.lost;
    assert.deepEqual(events, ["current", "renew"]);
  });
});

it("property: cached draw rows match a linear visibility oracle across block and camera changes", () => {
  const edit = fc.record({
    index: fc.nat(68), far: fc.boolean(), pan: fc.boolean(), trim: fc.nat(4),
    parent: fc.integer({ min: -1, max: 1 }), shadow: fc.boolean(),
  });
  fc.assert(fc.property(fc.constantFrom(31, 32, 33, 63, 64, 65, 69),
    fc.array(edit, { minLength: 4, maxLength: 24 }), (size, edits) => {
      const { scene, api, camera, draw } = fixture();
      const batch = new InstancedMesh(new PlaneGeometry(), new Material(), size);
      const group = new Group().add(batch);
      scene.add(group);
      const xs = Array.from({ length: size }, (_, i) => i < 32 ? 100 : 0);
      const place = (i: number) => batch.setMatrixAt(i, new Matrix4().makeTranslation(xs[i]!, i / 128, 0));
      xs.forEach((_, i) => place(i));
      for (const op of edits) {
        const index = op.index % size;
        xs[index] = op.far ? 100 : 0;
        batch.count = size;
        place(index);
        batch.count -= op.trim;
        group.position.x = op.parent;
        camera.position.x = op.pan ? 100 : 0;
        batch.castShadow = op.shadow;
        draw();
        const expected = xs.slice(0, batch.count).flatMap((x, i) =>
          Math.abs(x + op.parent - camera.position.x) < 5 ? [[x + op.parent, i / 128, +op.shadow]] : []);
        assert.deepEqual(api.rows.map(row => [row[16], row[17], row[3]]), expected);
      }
    }), propertyOptions);
});

it("property: edits invalidate bounds and topology while compatible dynamic vertices reuse storage", () => {
  const change = fc.record({ far: fc.boolean(), replace: fc.boolean(), topology: fc.boolean() });
  fc.assert(fc.property(fc.boolean(), fc.array(change, { minLength: 3, maxLength: 20 }), (dynamic, edits) => {
    const { scene, api, draw } = fixture();
    const g = new BufferGeometry();
    function attribute(x: number) {
      const a = new Float32BufferAttribute([x, 0, 0, x + 1, 0, 0, x, 1, 0], 3);
      return dynamic ? a.setUsage(DynamicDrawUsage) : a;
    }
    g.setAttribute("position", attribute(0));
    scene.add(new Mesh(g, new Material()));
    draw();
    let uploads = 1, updates = 0, topologyDirty = false;
    for (const [i, op] of edits.entries()) {
      const x = op.far ? 100 : i / 32;
      const next = attribute(x);
      if (op.replace) g.setAttribute("position", next);
      else {
        const a = g.getAttribute("position");
        a.array.set(next.array);
        a.needsUpdate = true;
      }
      if (op.topology) {
        g.setIndex(i % 2 ? [2, 1, 0] : [0, 1, 2]);
        topologyDirty = true;
      }
      assert.equal(draw(), op.far ? 0 : 1);
      if (!op.far) {
        if (dynamic && !topologyDirty) {
          updates++;
          assert.equal(api.updates.at(-1)?.[2], x);
        } else {
          uploads++;
          assert.equal(api.meshes.at(-1)?.vertices[0], x);
        }
        topologyDirty = false;
      }
      draw();
      assert.deepEqual([api.meshes.length, api.updates.length], [uploads, updates]);
    }
  }), propertyOptions);
});

it("property: body and gear share only their own palette after arbitrary failures and visibility edits", () => {
  const actor = fc.record({
    joints: fc.oneof(fc.constantFrom(1, 26, 64), fc.integer({ min: 1, max: 64 })),
    hidden: fc.boolean(), gear: fc.boolean(),
  });
  fc.assert(fc.property(fc.array(actor, { minLength: 2, maxLength: 14 }), fc.nat(3), (actors, failed) => {
    const { scene, api, draw, renderer } = fixture();
    const g = new PlaneGeometry(), n = g.getAttribute("position").count;
    g.setAttribute("skinIndex", new Float32BufferAttribute(new Float32Array(n * 4), 4));
    g.setAttribute("skinWeight", new Float32BufferAttribute(Array(n).fill([1, 0, 0, 0]).flat(), 4));
    g.morphAttributes.position = Array.from({ length: 4 }, () => g.getAttribute("position").clone());
    const parts = actors.map(({ joints }, i) => {
      const bones = Array.from({ length: joints }, (_, j) => {
        const bone = new Bone();
        bone.position.x = i * 100 + j + 1;
        scene.add(bone);
        return bone;
      });
      const rig = new Skeleton(bones, bones.map(() => new Matrix4()));
      return [0, 1].map(() => {
        const mesh = new SkinnedMesh(g, new Material());
        mesh.bind(rig, new Matrix4());
        scene.add(mesh);
        return mesh;
      });
    });
    const shape = api.shape.bind(api);
    let index = 0;
    api.shape = id => {
      if (index++ === failed) throw new Error("upload interrupted");
      shape(id);
    };
    assert.throws(draw, /upload interrupted/);
    assert.equal(api.weights.length, 0);
    assert.equal(api.palettes.length, 0);
    api.shapes.length = 0;
    const batches: { counts: number[], data: Float32Array }[] = [];
    Object.assign(api, {
      skin_batch(counts: Uint8Array, data: Float32Array) {
        batches.push({ counts: [...counts], data: data.slice() });
      },
    });
    for (const all of [true, false, true]) {
      const slots: number[] = [], counts: number[] = [], translations: number[] = [];
      parts.forEach(([body, gear], i) => {
        const actor = actors[i]!;
        body!.visible = all || !actor.hidden;
        gear!.visible = all || actor.gear;
        if (!body!.visible && !gear!.visible) return;
        counts.push(actor.joints);
        for (let j = 0; j < actor.joints; j++) translations.push(i * 100 + j + 1);
        if (body!.visible) slots.push(counts.length);
        if (gear!.visible) slots.push(counts.length);
      });
      draw();
      assert.deepEqual(api.rows.map(row => row[2]), slots);
      if (counts.length) {
        const batch = batches.shift()!;
        assert.deepEqual(batch.counts, counts);
        assert.equal(batch.data.length, translations.length * 16);
        translations.forEach((x, i) => assert.equal(batch.data[i * 16 + 12], x));
      }
      assert.equal(batches.length, 0);
      assert.equal(api.shapes.length, 4);
    }
    renderer.dispose();
  }), propertyOptions);
});

it("property: conflicting texture coordinates never commit a partially valid mesh", () => {
  fc.assert(fc.property(fc.constantFrom("normalMap", "ormMap", "emissiveMap", "roughnessMap"),
    fc.integer({ min: 1, max: 255 }), (channel, offset) => {
      const { scene, api, draw } = fixture();
      const base = texture(), other = texture();
      const material = new Material({ map: base });
      material[channel] = other;
      scene.add(new Mesh(new PlaneGeometry(), material));
      other.offset.x = offset / 256;
      other.needsUpdate = true;
      assert.throws(draw, /UV transform/);
      assert.equal(api.meshes.length, 0);
      base.offset.x = other.offset.x;
      base.needsUpdate = true;
      assert.equal(draw(), 1);
      other.flipY = !base.flipY;
      other.needsUpdate = true;
      assert.throws(draw, /UV transform/);
      assert.equal(api.meshes.length, 1);
    }), propertyOptions);
});

it("property: per-instance linear tints and texture revisions match independent material uploads", () => {
  const linear = fc.integer({ min: 128, max: 16256 });
  fc.assert(fc.property(linear, fc.integer({ min: 1, max: 4 }), fc.nat(255), (start, shift, red) => {
    const { scene, api, draw } = fixture();
    const map = texture(), material = new Material({ map });
    const batch = new InstancedMesh(new PlaneGeometry(), material, 3);
    scene.add(batch);
    for (let i = 0; i < 3; i++) batch.setMatrixAt(i, new Matrix4());
    const check = (values: number[], byte: number) => {
      values.forEach((value, i) => batch.setColorAt(i, new Color(value, 1, 1)));
      draw();
      const surfaces = api.rows.map(row => api.materials[row[1]! - 1]!);
      assert.deepEqual(surfaces.map(row => row[0]), values.map(v => Math.fround(v * material.color.r)));
      assert.ok(surfaces.every(row => api.textures[row[9]! - 1]!.bytes[0] === byte));
      assert.equal(api.rows[0]![1], api.rows[2]![1]);
    };
    const a = start / 16384, b = (start + shift) / 16384;
    check([a, b, a], 10);
    material.color.setRGB(0.5, 1, 1);
    map.image.data[0] = red;
    map.needsUpdate = true;
    check([b, a, b], red);
  }), propertyOptions);
});

it("property: animated linear tints reuse bounded slots without recoloring a cached neighbour", () => {
  class MutableDevice extends Device {
    update_material(id: number, params: Float32Array) { this.materials[id - 1] = [...params]; }
  }
  fc.assert(fc.property(fc.integer({ min: 1, max: 16 }), fc.boolean(), (step, dynamic) => {
    const api = new MutableDevice(), renderer = new ProceduralRenderer(api);
    const scene = new Scene(), camera = new PerspectiveCamera(90, 1, 0.25, 100);
    camera.position.z = 5;
    const material = new Material(), geometry = new PlaneGeometry();
    const fixed = new InstancedMesh(geometry, material, 1);
    const moving = new InstancedMesh(geometry, material, 3);
    scene.add(fixed, moving);
    fixed.setMatrixAt(0, new Matrix4());
    fixed.setColorAt(0, new Color(0.5, 1, 1));
    for (let i = 0; i < 3; i++) moving.setMatrixAt(i, new Matrix4());
    moving.setMatrixAt(0, new Matrix4().makeTranslation(-2, 0, 0));
    if (dynamic) moving.instanceMatrix.setUsage(DynamicDrawUsage);
    const read = () => api.rows.map(row => api.materials[row[1]! - 1]![0]);
    try {
      for (let frame = 0; frame < 32; frame++) {
        const r = 0.5 + frame * step / 1048576, s = r + 1 / 1048576;
        [r, s, r].forEach((value, i) => moving.setColorAt(i, new Color(value, 1, 1)));
        renderer.render(scene, camera);
        assert.deepEqual(read(), [0.5, r, s, r]);
        assert.equal(api.rows[1]![1], api.rows[3]![1]);
        assert.ok(api.materials.length <= 3);
      }
      // Clipping the first tint changes the order of visible slots. Switching
      // back to cached rows must recover the original order.
      moving.instanceMatrix.setUsage(DynamicDrawUsage);
      camera.position.x = 5;
      renderer.render(scene, camera);
      assert.equal(api.rows.length, 3);
      camera.position.x = 0;
      moving.instanceMatrix.setUsage(0);
      renderer.render(scene, camera);
      const r = 0.5 + 31 * step / 1048576;
      assert.deepEqual(read(), [0.5, r, r + 1 / 1048576, r]);
      assert.ok(api.materials.length <= 3);
    } finally {
      renderer.dispose();
    }
  }), propertyOptions);
});
