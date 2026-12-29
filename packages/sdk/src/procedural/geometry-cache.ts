import { Vector2, Matrix4 } from "./math.js";
import { Mesh, SkinnedMesh, type Skeleton } from "./scene.js";
import { Material, Texture, MirroredRepeatWrapping } from "./surface.js";
import { BufferGeometry, BufferAttribute, DynamicDrawUsage } from "./geometry.js";
import type { RenderDevice } from "./render-device.js";
type AttributeStamp = { attribute: BufferAttribute; version: number; usage: number } | undefined;
const stamp = (a: BufferAttribute | null | undefined): AttributeStamp =>
  a ? { attribute: a, version: a.version, usage: a.usage } : undefined;
const equal = (a: AttributeStamp, b: AttributeStamp): boolean =>
  a?.attribute === b?.attribute && a?.version === b?.version && a?.usage === b?.usage;
const sameLayout = (a: AttributeStamp, b: AttributeStamp): boolean =>
  a?.attribute.count === b?.attribute.count && a?.attribute.itemSize === b?.attribute.itemSize &&
  a?.attribute.normalized === b?.attribute.normalized && a?.usage === b?.usage &&
  a?.attribute.array.constructor === b?.attribute.array.constructor;
function snapshot(g: BufferGeometry) {
  const { position, normal, uv, color, skinIndex, skinWeight } = g.attributes;
  return {
    geometry: g, pos: stamp(position), normal: stamp(normal),
    other: [stamp(uv), stamp(color), stamp(skinIndex), stamp(skinWeight), stamp(g.index),
      ...(g.morphAttributes.position ?? []).map(stamp), ...(g.morphAttributes.normal ?? []).map(stamp)],
    morphCount: g.morphAttributes.position?.length ?? 0,
    hasMorph: !!g.morphAttributes.position,
    relative: g.morphTargetsRelative,
  };
}
type Snapshot = ReturnType<typeof snapshot>;
// Shared characters reference the same streams dozens of times per frame.
// Compare in place on a cache hit, without allocating another set of stamps.
function matches(stored: AttributeStamp, attr?: BufferAttribute | null): boolean {
  return stored?.attribute === (attr ?? undefined) && stored?.usage === attr?.usage &&
    stored?.version === attr?.version;
}
function current(s: Snapshot, g: BufferGeometry): boolean {
  const { position, normal, uv, color, skinIndex, skinWeight } = g.attributes;
  const { position: ps, normal: ns } = g.morphAttributes;
  if (s.geometry !== g || s.relative !== g.morphTargetsRelative ||
      s.hasMorph !== !!ps || s.morphCount !== (ps?.length ?? 0) ||
      s.other.length !== 5 + s.morphCount + (ns?.length ?? 0) ||
      !matches(s.pos, position) || !matches(s.normal, normal) ||
      !matches(s.other[0], uv) || !matches(s.other[1], color) ||
      !matches(s.other[2], skinIndex) || !matches(s.other[3], skinWeight) || !matches(s.other[4], g.index))
    return false;
  let i = 5;
  if (ps) for (const shape of ps) if (!matches(s.other[i++], shape)) return false;
  if (ns) for (const shape of ns) if (!matches(s.other[i++], shape)) return false;
  return true;
}
function sameTopology(a: Snapshot, b: Snapshot): boolean {
  return a.geometry === b.geometry && a.morphCount === b.morphCount && a.hasMorph === b.hasMorph &&
    a.relative === b.relative && a.other.length === b.other.length &&
    a.other.every((v, i) => equal(v, b.other[i]));
}
function unchanged(a: Snapshot, b: Snapshot): boolean {
  return sameTopology(a, b) && equal(a.pos, b.pos) && equal(a.normal, b.normal);
}
type Resident = { id: number; snapshot: Snapshot; slot: number };
type Source = { id: number; snapshot: Snapshot };
const MAX_STREAM_UPLOADS = 65_536; // independent of native resident byte budget
function xyz(attribute: BufferAttribute | undefined, count: number, fallback: boolean): Float32Array {
  if (attribute?.array instanceof Float32Array && attribute.itemSize === 3 && attribute.count === count)
    return attribute.array;
  const out = new Float32Array(count * 3);
  for (let i = 0; i < count; i++) {
    out[3 * i] = attribute?.getX(i) ?? 0;
    out[3 * i + 1] = attribute?.getY(i) ?? (fallback ? 1 : 0);
    out[3 * i + 2] = attribute?.getZ(i) ?? 0;
  }
  return out;
}
const empty = new Float32Array();

// Prepare an indexed stream for either rendering backend. Upload it
// once, expanding normalized UVs and baking the material's UV transform.
function upload(api: RenderDevice, g: BufferGeometry, map: Texture | null | undefined, slot: number) {
  const { position: p, normal: n, uv, color, skinIndex, skinWeight } = g.attributes;
  if (!p) throw new Error("Mesh requires positions");
  if (slot && (!skinIndex || !skinWeight)) throw new Error("Skin weights and indices are required");
  const stride = slot ? 19 : 11;
  const vertices = new Float32Array(stride * p.count);
  const uScale = map?.wrapS === MirroredRepeatWrapping ? 0.5 : 1;
  const vScale = map?.wrapT === MirroredRepeatWrapping ? 0.5 : 1;
  const coord = new Vector2();
  for (let i = 0, j = 0; i < p.count; i++, j += stride) {
    vertices[j] = p.getX(i);
    vertices[j + 1] = p.getY(i);
    vertices[j + 2] = p.getZ(i);
    vertices[j + 3] = n?.getX(i) ?? 0;
    vertices[j + 4] = n?.getY(i) ?? 1;
    vertices[j + 5] = n?.getZ(i) ?? 0;
    if (uv && map) {
      coord.set(uv.getX(i), uv.getY(i)).applyMatrix3(map.matrix);
      vertices[j + 6] = coord.x * uScale;
      vertices[j + 7] = map.flipY ? 1 - coord.y * vScale : coord.y * vScale;
    }
    vertices[j + 8] = color?.getX(i) ?? 1;
    vertices[j + 9] = color?.getY(i) ?? 1;
    vertices[j + 10] = color?.getZ(i) ?? 1;
    if (slot) {
      for (let k = 0; k < 4; k++) {
        vertices[j + 11 + k] = skinIndex!.getComponent(i, k);
        vertices[j + 15 + k] = skinWeight!.getComponent(i, k);
      }
    }
  }
  const indices = g.index
    ? Uint32Array.from(g.index.array)
    : Uint32Array.from({ length: p.count }, (_, i) => i);
  const dynamic = !!g.morphAttributes.position || p.usage === DynamicDrawUsage || n?.usage === DynamicDrawUsage;
  return api.mesh(vertices, indices, !!slot, dynamic, true);
}

const identity = new Matrix4();
function matricesEqual(a: Matrix4, b: Matrix4): boolean {
  for (let i = 0; i < 16; i++) if (a.elements[i] !== b.elements[i]) return false;
  return true;
}

export class GeometryCache {
  private meshes = new WeakMap<Mesh | BufferGeometry, Map<string, Resident>>();
  private transforms = new WeakMap<Texture, { version: number; key: string }>();
  private layout(map: Texture | null | undefined, skinned: boolean) {
    if (!map) return skinned ? "skin" : "plain";
    let entry = this.transforms.get(map);
    if (!entry || entry.version !== map.version) {
      if (map.matrixAutoUpdate) map.updateMatrix();
      const key = [...map.matrix.elements, map.flipY, map.wrapS, map.wrapT].join(",");
      this.transforms.set(map, (entry = { version: map.version, key }));
    }
    return skinned ? "skin" + entry.key : entry.key;
  }
  private sources = new WeakMap<BufferGeometry, Map<string, Source>>();
  private uploads = 0;
  private bones = new Float32Array(64 * 16);
  private local = new Matrix4();
  private counts = new Uint8Array(256);
  private links = new Uint16Array(256);
  private owners: SkinnedMesh[] = [];
  private rigs = new Map<Skeleton, number>();
  private used = 0;
  constructor(private api: RenderDevice) {}

  // Slots live for just one draw list. A character may enter or leave the
  // view without consuming a permanent palette. Discard aborted frames too.
  beginFrame(): void {
    this.owners.length = this.used = 0;
    this.rigs.clear();
  }

  private pose(mesh: SkinnedMesh): number {
    const rig = mesh.skeleton;
    const { bones, boneInverses } = rig;
    if (!bones.length || bones.length > 64 || bones.length !== boneInverses.length)
      throw new RangeError("Expected 1–64 joints per skin and matching inverse bind matrices");
    // A body and its gear may share the pose, but matching bone names alone
    // never justify sharing. Check the exact rig and both mesh transforms.
    const head = this.rigs.get(rig) ?? 0;
    for (let slot = head; slot; slot = this.links[slot - 1]!) {
      const other = this.owners[slot - 1]!;
      if (matricesEqual(mesh.bindMatrix, other.bindMatrix) &&
          matricesEqual(mesh.bindMatrixInverse, other.bindMatrixInverse)) return slot;
    }
    if (this.owners.length >= this.counts.length) throw new RangeError("Skin palette limit reached");
    const slot = this.owners.push(mesh);
    this.links[slot - 1] = head;
    this.rigs.set(rig, slot);
    this.counts[slot - 1] = bones.length;
    const end = this.used + bones.length * 16;
    if (end > this.bones.length) {
      const next = new Float32Array(this.bones.length * 2);
      next.set(this.bones);
      this.bones = next;
    }
    const rest = !matricesEqual(mesh.bindMatrix, identity);
    for (let i = 0; i < bones.length; i++) {
      this.local.multiplyMatrices(mesh.bindMatrixInverse, bones[i]!.matrixWorld).multiply(boneInverses[i]!);
      if (rest) this.local.multiply(mesh.bindMatrix);
      this.local.toArray(this.bones, this.used + 16 * i);
    }
    this.used = end;
    return slot;
  }

  flushSkins(): void {
    const count = this.owners.length;
    if (!count) return;
    try {
      if (this.api.skin_batch) {
        this.api.skin_batch(this.counts.subarray(0, count), this.bones.subarray(0, this.used));
      } else {
        let start = 0;
        for (let i = 0; i < count; i++) {
          const end = start + this.counts[i]! * 16;
          this.api.skin(i + 1, this.bones.subarray(start, end));
          start = end;
        }
      }
    } finally {
      this.beginFrame();
    }
  }

  get(mesh: Mesh, mat: Material): Resident {
    const g = mesh.geometry,
      pos = g.attributes.position as BufferAttribute;
    const isSkinned = mesh instanceof SkinnedMesh;
    // Each animated mesh has its own pose. Immutable geometry shares its upload.
    const dynamic = pos?.usage === DynamicDrawUsage || g.attributes.normal?.usage === DynamicDrawUsage;
    const key = g.morphAttributes.position || (isSkinned && dynamic) ? mesh : g;
    const maps = [mat.map, mat.normalMap, mat.ormMap, mat.roughnessMap, mat.emissiveMap].filter(
      (t): t is Texture => t != null,
    );
    const map = maps[0] ?? null;
    const layout = this.layout(map, isSkinned);
    for (let i = 1; i < maps.length; i++) {
      if (this.layout(maps[i], isSkinned) !== layout) {
        throw new RangeError(
          "All textures on a procedural material must share identical UV transform, flipY, and wrapping settings",
        );
      }
    }
    let variants = this.meshes.get(key);
    let record = variants?.get(layout);
    const next = record && current(record.snapshot, g) ? record.snapshot : snapshot(g);
    if (!pos) throw new Error("Mesh requires positions");
    if (record && record.snapshot !== next &&
        !next.hasMorph && sameTopology(record.snapshot, next) &&
        sameLayout(record.snapshot.pos, next.pos) && sameLayout(record.snapshot.normal, next.normal) &&
        (pos.usage === DynamicDrawUsage || g.attributes.normal?.usage === DynamicDrawUsage)) {
      // In-place update is valid only for unshared, unchanged vertex topology and layout.
      this.api.update(record.id, 0, xyz(pos, pos.count, false), xyz(g.attributes.normal, pos.count, true));
      record.snapshot = next;
    }
    if (!record || record.snapshot !== next) {
      if (isSkinned) {
        const { bones } = mesh.skeleton;
        if (!bones.length || bones.length > 64)
          throw new RangeError("Expected 1–64 joints per skin");
      }
      const slot = Number(isSkinned);
      let sources = this.sources.get(g);
      const previousSource = sources?.get(layout);
      const source = previousSource && unchanged(previousSource.snapshot, next) ? previousSource : undefined;
      // Device API frees streams at reset boundaries only. Bound allocations and
      // let callers explicitly reset instead of silently accumulating forever.
      if (this.uploads >= MAX_STREAM_UPLOADS)
        throw new RangeError("Geometry upload limit reached; reset the renderer");
      this.uploads++;
      const id = source === undefined ? upload(this.api, g, map, slot) : this.api.instance(source.id);
      if (g.morphAttributes.position && source === undefined) {
        for (const [i, shape] of g.morphAttributes.position.entries()) {
          this.api.shape(
            id,
            shape.array as Float32Array,
            (g.morphAttributes.normal?.[i]?.array as Float32Array | undefined) ?? empty,
          );
        }
        if (!sources) this.sources.set(g, (sources = new Map()));
        sources.set(layout, { id, snapshot: next });
      }
      record = { id, snapshot: next, slot };
      if (!variants) this.meshes.set(key, (variants = new Map()));
      variants.set(layout, record);
    }
    if (g.morphAttributes.position) this.api.morph(record.id, mesh.morphTargetInfluences!);
    // Capture the slot immediately in the caller's draw row. A static mesh
    // ID may appear later with another rig and a different frame-local slot.
    if (mesh instanceof SkinnedMesh) record.slot = this.pose(mesh);
    return record;
  }
}
