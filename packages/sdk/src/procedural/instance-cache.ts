import { Matrix4, Sphere } from "./math.js";
import { Frustum, InstancedMesh } from "./scene.js";
import { Color } from "./surface.js";
import { type MaterialResolver, watchSurface } from "./render-device.js";
const blockSize = 32;
export const drawStride = 20;

// Contiguous blocks keep transparent
// draw order intact and let one sphere test reject an entire block.
function bake(obj: InstancedMesh, id: number, materials: MaterialResolver) {
  const { count, worldVersion, material, instanceMatrix, instanceColor, castShadow, geometry } = obj;
  if (instanceColor && materials.forInstances) materials = materials.forInstances(obj);
  const rows = new Float32Array(count * drawStride);
  const spheres = new Float64Array(count * 4);
  const blocks = new Float64Array(Math.ceil(count / blockSize) * 4);
  const local = new Matrix4(),
    world = new Matrix4(),
    sphere = new Sphere(),
    tint = new Color();
  for (let first = 0, b = 0; first < count; first += blockSize, b += 4) {
    let x0 = Infinity,
      y0 = Infinity,
      z0 = Infinity,
      x1 = -Infinity,
      y1 = -Infinity,
      z1 = -Infinity,
      r = 0;
    const end = Math.min(first + blockSize, count);
    for (let i = first; i < end; i++) {
      obj.getMatrixAt(i, local);
      world.multiplyMatrices(obj.matrixWorld, local);
      sphere.copy(geometry.boundingSphere!).applyMatrix4(world);
      const { x, y, z } = sphere.center;
      spheres[4 * i] = x;
      spheres[4 * i + 1] = y;
      spheres[4 * i + 2] = z;
      spheres[4 * i + 3] = sphere.radius;
      x0 = Math.min(x0, x);
      y0 = Math.min(y0, y);
      z0 = Math.min(z0, z);
      x1 = Math.max(x1, x);
      y1 = Math.max(y1, y);
      z1 = Math.max(z1, z);
      r = Math.max(r, sphere.radius);

      if (instanceColor) obj.getColorAt(i, tint);
      const p = i * drawStride;
      rows[p] = id;
      rows[p + 1] = materials.id(material, instanceColor ? tint : undefined);
      rows[p + 2] = 0;
      rows[p + 3] = Number(castShadow);
      world.toArray(rows, p + 4);
    }
    // Half the centre-box diagonal plus the largest radius encloses all members.
    blocks[b] = (x0 + x1) * 0.5;
    blocks[b + 1] = (y0 + y1) * 0.5;
    blocks[b + 2] = (z0 + z1) * 0.5;
    blocks[b + 3] = 0.5 * Math.hypot(x1 - x0, y1 - y0, z1 - z0) + r;
  }
  return {
    rows,
    spheres,
    blocks,
    id,
    count,
    worldVersion,
    castShadow,
    geometry,
    bound: geometry.boundingSphere,
    matrixVersion: instanceMatrix.version,
    instanceColor,
    colorVersion: instanceColor?.version,
    material,
    materialVersion: material.version,
    current: watchSurface(material),
  };
}

export class InstanceCache {
  private batches = new WeakMap<InstancedMesh, ReturnType<typeof bake>>();

  invalidate(obj: InstancedMesh) {
    this.batches.delete(obj);
  }

  append(
    obj: InstancedMesh,
    id: number,
    materials: MaterialResolver,
    frustum: Frustum,
    out: Float32Array,
    offset: number,
  ) {
    const { material, instanceColor } = obj;
    let batch = this.batches.get(obj);
    if (
      !batch ||
      batch.id !== id ||
      batch.count !== obj.count ||
      batch.worldVersion !== obj.worldVersion ||
      batch.geometry !== obj.geometry ||
      batch.bound !== obj.geometry.boundingSphere ||
      batch.castShadow !== obj.castShadow ||
      batch.matrixVersion !== obj.instanceMatrix.version ||
      batch.instanceColor !== instanceColor ||
      batch.colorVersion !== instanceColor?.version ||
      batch.material !== material ||
      batch.materialVersion !== material.version ||
      !batch.current()
    ) {
      if (batch) this.invalidate(obj);
      batch = bake(obj, id, materials);
      this.batches.set(obj, batch);
    }
    const { rows, spheres, blocks, count } = batch;
    for (let first = 0, b = 0; first < count; first += blockSize, b += 4) {
      if (!frustum.containsVolume(blocks[b]!, blocks[b + 1]!, blocks[b + 2]!, blocks[b + 3]!)) continue;
      const end = Math.min(first + blockSize, count);
      for (let i = first; i < end; i++) {
        const s = i * 4;
        if (!frustum.containsVolume(spheres[s]!, spheres[s + 1]!, spheres[s + 2]!, spheres[s + 3]!)) continue;
        // Copy the fixed-size row directly, without allocating a subarray per draw.
        const p = i * drawStride;
        for (let k = 0; k < drawStride; k++) out[offset++] = rows[p + k]!;
      }
    }
    return offset;
  }
}
