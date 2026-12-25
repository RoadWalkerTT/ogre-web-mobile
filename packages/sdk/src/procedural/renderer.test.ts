import { strict as assert } from "node:assert";
import { describe, it } from "node:test";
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
