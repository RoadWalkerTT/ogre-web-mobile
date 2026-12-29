import { Euler, Matrix4, Quaternion, Sphere, Vector3 } from "./math.js";
import { BufferAttribute, BufferGeometry } from "./geometry.js";
import { Color, type ColorValue, Material, SpriteMaterial } from "./surface.js";

const MAX_SCENE_NODES = 65_536;
const MAX_SCENE_DEPTH = 16_384;

// The common path only needs two depth stacks. A visitor can start another
// traversal, so nested walks use their own state without touching outer marks.
let walking = false;
const ancestors: Spatial[] = [];
const indices: number[] = [];

/** A pose in a parent-relative coordinate system. Hidden joints still contribute to skins. */
export class Spatial {
  name = "";
  readonly position = new Vector3();
  readonly scale = new Vector3(1, 1, 1);
  readonly quaternion = new Quaternion();
  readonly rotation = new Euler();
  readonly matrix = new Matrix4();
  readonly matrixWorld = new Matrix4();
  readonly children: Spatial[] = [];
  parent: Spatial | null = null;
  visible = true;
  frustumCulled = true;
  castShadow = false;
  receiveShadow = false;
  renderOrder = 0;
  userData: Record<string, unknown> = {};
  worldVersion = 0;
  #walkMark?: object;
  private dirty = true;
  private parentVersion = -1;
  private sx = NaN;
  private sy = NaN;
  private sz = NaN;

  constructor() {
    this.rotation._onChange(() => {
      this.quaternion.setFromEuler(this.rotation, false);
      this.dirty = true;
    });
    this.quaternion._onChange(() => {
      this.rotation.setFromQuaternion(this.quaternion, this.rotation.order, false);
      this.dirty = true;
    });
  }

  add(...items: Spatial[]): this {
    for (const item of items) {
      let depth = 0;
      for (let p: Spatial | null = this; p; p = p.parent) {
        if (p === item) throw new Error("Cyclic scene hierarchy");
        if (++depth >= MAX_SCENE_DEPTH) throw new RangeError("Scene hierarchy depth limit");
      }
      item.removeFromParent();
      item.parent = this;
      item.parentVersion = -1;
      this.children.push(item);
    }
    return this;
  }

  remove(item: Spatial): this {
    if (item.parent === this) {
      this.children.splice(this.children.indexOf(item), 1);
      item.parent = null;
      item.parentVersion = -1;
    }
    return this;
  }

  removeFromParent(): this { this.parent?.remove(this); return this; }

  private walk(visit: (node: Spatial) => void, visibleOnly = false): void {
    const nested = walking;
    const parents = nested ? [] : ancestors;
    const next = nested ? [] : indices;
    const seen = nested ? new Set<Spatial>() : null;
    const token = {};
    let count = 0;
    let depth = 0;
    let node: Spatial = this;
    walking = true;
    try {
      for (;;) {
        if (seen ? seen.has(node) : node.#walkMark === token)
          throw new Error("Cyclic or shared scene hierarchy");
        if (++count > MAX_SCENE_NODES || depth >= MAX_SCENE_DEPTH)
          throw new RangeError("Scene hierarchy limit");
        if (seen) seen.add(node);
        else node.#walkMark = token;
        if (!visibleOnly || node.visible) {
          visit(node);
          if (node.children.length) {
            parents[depth] = node;
            next[depth++] = 0;
          }
        }
        // A visitor may shorten an ancestor's child list. Inspect live
        // lengths on ascent, just as on descent.
        while (depth && next[depth - 1]! >= parents[depth - 1]!.children.length) depth--;
        if (!depth) return;
        const parent = parents[depth - 1]!;
        const i = next[depth - 1]!;
        next[depth - 1] = i + 1;
        node = parent.children[i]!;
        if (node.parent !== parent) throw new Error("Invalid scene parent");
      }
    } finally {
      walking = nested;
      // Do not retain user scenes between frames, including on a thrown visit.
      parents.length = 0;
      next.length = 0;
    }
  }

  traverse(visit: (node: Spatial) => void): void { this.walk(visit); }
  traverseVisible(visit: (node: Spatial) => void): void { this.walk(visit, true); }

  updateMatrix(): void {
    this.matrix.compose(this.position, this.quaternion, this.scale);
    this.sx = this.scale.x; this.sy = this.scale.y; this.sz = this.scale.z;
    this.dirty = false;
    this.parentVersion = -1;
  }

  updateMatrixWorld(force = false): void {
    this.walk(node => node.updateOwnMatrixWorld(force));
  }

  protected updateOwnMatrixWorld(force: boolean): void {
    const e = this.matrix.elements, t = this.position, s = this.scale;
    if (this.dirty || e[12] !== t.x || e[13] !== t.y || e[14] !== t.z ||
        s.x !== this.sx || s.y !== this.sy || s.z !== this.sz) this.updateMatrix();
    const version = this.parent?.worldVersion ?? 0;
    if (force || version !== this.parentVersion) {
      this.parentVersion = version;
      if (this.parent) this.matrixWorld.multiplyMatrices(this.parent.matrixWorld, this.matrix);
      else this.matrixWorld.copy(this.matrix);
      this.worldVersion++;
    }
  }

  protected duplicate(): Spatial { return new Spatial(); }

  /** Duplicate a rigid subtree. Mesh geometry and surface resources remain shared. */
  private cloneOwn(): Spatial {
    const copy = this.duplicate();
    copy.name = this.name;
    copy.position.copy(this.position);
    copy.quaternion.copy(this.quaternion);
    copy.scale.copy(this.scale);
    copy.visible = this.visible;
    copy.frustumCulled = this.frustumCulled;
    copy.castShadow = this.castShadow;
    copy.receiveShadow = this.receiveShadow;
    copy.renderOrder = this.renderOrder;
    copy.userData = { ...this.userData };
    return copy;
  }

  clone(): this {
    const copies = new Map<Spatial, Spatial>();
    this.walk(node => {
      const copy = node.cloneOwn();
      copies.set(node, copy);
      if (node !== this) {
        const parent = copies.get(node.parent!)!;
        copy.parent = parent;
        parent.children.push(copy);
      }
    });
    return copies.get(this) as this;
  }
}

export class Group extends Spatial {
  protected override duplicate(): Group { return new Group(); }
}
export class Scene extends Group {}
export class Bone extends Spatial {}

export class Mesh<G extends BufferGeometry = BufferGeometry, M extends Material = Material> extends Spatial {
  readonly isMesh = true;
  boundingSphere: Sphere | null = null;
  morphTargetInfluences: number[] = [];
  constructor(public geometry: G, public material: M) {
    super();
    this.updateMorphTargets();
  }

  updateMorphTargets(): void {
    this.morphTargetInfluences = new Array(this.geometry.morphAttributes.position?.length ?? 0).fill(0);
  }

  getVertexPosition(index: number, out: Vector3): Vector3 {
    const a = this.geometry.attributes.position!;
    out.set(a.getX(index), a.getY(index), a.getZ(index));
    const targets = this.geometry.morphAttributes.position;
    if (!targets) return out;
    for (let i = 0; i < targets.length; ++i) {
      const w = this.morphTargetInfluences[i]!, target = targets[i]!;
      if (!w) continue;
      out.x += w * (target.getX(index) - (this.geometry.morphTargetsRelative ? 0 : a.getX(index)));
      out.y += w * (target.getY(index) - (this.geometry.morphTargetsRelative ? 0 : a.getY(index)));
      out.z += w * (target.getZ(index) - (this.geometry.morphTargetsRelative ? 0 : a.getZ(index)));
    }
    return out;
  }
  protected override duplicate(): Mesh<G, M> {
    const copy = new Mesh(this.geometry, this.material);
    copy.morphTargetInfluences = this.morphTargetInfluences.slice();
    return copy;
  }
}

export class Skeleton {
  readonly palette: Matrix4[];
  private readonly versions: number[];
  constructor(readonly bones: Spatial[], readonly boneInverses: Matrix4[]) {
    if (boneInverses.length !== bones.length) throw new Error("Incomplete inverse bind pose");
    this.palette = bones.map(() => new Matrix4());
    this.versions = bones.map(() => -1);
  }
  update(): void {
    for (let i = 0; i < this.bones.length; i++) {
      const bone = this.bones[i]!;
      if (this.versions[i] === bone.worldVersion) continue;
      this.palette[i]!.multiplyMatrices(bone.matrixWorld, this.boneInverses[i]!);
      this.versions[i] = bone.worldVersion;
    }
  }
}

export class SkinnedMesh extends Mesh {
  readonly isSkinnedMesh = true;
  readonly bindMatrix = new Matrix4();
  readonly bindMatrixInverse = new Matrix4();
  private readonly point = new Vector3();
  private readonly transformed = new Vector3();
  skeleton!: Skeleton;

  bind(rig: Skeleton, rest: Matrix4): void {
    this.skeleton = rig;
    this.bindMatrix.copy(rest);
    this.bindMatrixInverse.copy(rest).invert();
  }
  protected override updateOwnMatrixWorld(force: boolean): void {
    const previous = this.worldVersion;
    super.updateOwnMatrixWorld(force);
    if (this.worldVersion !== previous) this.bindMatrixInverse.copy(this.matrixWorld).invert();
  }
  override getVertexPosition(index: number, out: Vector3): Vector3 {
    const a = this.geometry.attributes;
    super.getVertexPosition(index, this.point).applyMatrix4(this.bindMatrix);
    out.set(0, 0, 0);
    for (let i = 0; i < 4; i++) {
      const w = a.skinWeight!.getComponent(index, i);
      if (w === 0) continue;
      const joint = a.skinIndex!.getComponent(index, i);
      out.addScaledVector(this.transformed.copy(this.point).applyMatrix4(this.skeleton.palette[joint]!), w);
    }
    return out.applyMatrix4(this.bindMatrixInverse);
  }
}

export class InstancedMesh extends Mesh {
  readonly instanceMatrix: BufferAttribute;
  instanceColor: BufferAttribute | null = null;
  private readonly capacity: number;
  constructor(g: BufferGeometry, m: Material, public count: number) {
    super(g, m);
    this.capacity = count;
    this.instanceMatrix = new BufferAttribute(new Float32Array(count * 16), 16);
  }
  setMatrixAt(i: number, m: Matrix4): void {
    this.instanceMatrix.array.set(m.elements, i * 16);
    this.instanceMatrix.needsUpdate = true;
  }
  getMatrixAt(i: number, m: Matrix4): void {
    const a = this.instanceMatrix.array;
    for (let j = 0; j < 16; ++j) m.elements[j] = a[i * 16 + j]!;
  }
  setColorAt(i: number, color: Color): void {
    this.instanceColor ??= new BufferAttribute(new Float32Array(3 * this.capacity).fill(1), 3);
    this.instanceColor.setXYZ(i, color.r, color.g, color.b);
    this.instanceColor.needsUpdate = true;
  }
  getColorAt(i: number, out: Color): void {
    const a = this.instanceColor?.array;
    if (a) out.setRGB(a[3 * i]!, a[3 * i + 1]!, a[3 * i + 2]!);
    else out.setRGB(1,1,1);
  }
}

export class Sprite extends Spatial {
  constructor(public material: SpriteMaterial) { super(); }
  protected override duplicate(): Sprite { return new Sprite(this.material); }
}

export class DirectionalLight extends Spatial {
  readonly color: Color;
  readonly target = new Spatial();
  constructor(rgb: ColorValue, public intensity = 1) {
    super(); this.color = new Color(rgb);
  }
}
export class PointLight extends Spatial {
  readonly color: Color;
  constructor(rgb: ColorValue, public intensity = 1, public distance = 0) {
    super(); this.color = new Color(rgb);
  }
}

/** Vertical field of view in degrees. Lens offsets are in viewport pixels. */
export class PerspectiveCamera extends Spatial {
  readonly projectionMatrix = new Matrix4();
  readonly matrixWorldInverse = new Matrix4();
  readonly up = new Vector3(0,1,0);
  private readonly basis = new Matrix4();
  private readonly target = new Vector3();
  private left = -1;
  private right = 1;
  private top = 1;
  private bottom = -1;
  constructor(public fov: number, public aspect: number, public near: number, public far: number) {
    super();
    this.updateProjectionMatrix();
  }
  clearViewOffset(): void {
    this.left = this.bottom = -1;
    this.right = this.top = 1;
  }
  /** Select a pixel rectangle from the full view before calling updateProjectionMatrix(). */
  setViewOffset(width: number, height: number, x: number, y: number, w: number, h: number): void {
    this.aspect = width / height;
    this.left = 2 * x / width - 1;
    this.right = 2 * (x + w) / width - 1;
    this.top = 1 - 2 * y / height;
    this.bottom = 1 - 2 * (y + h) / height;
  }
  updateProjectionMatrix(): void {
    const y = Math.tan(this.fov * Math.PI / 360) * this.near, x = y * this.aspect;
    this.projectionMatrix.makePerspective(this.left * x, this.right * x, this.top * y, this.bottom * y, this.near, this.far);
  }
  lookAt(x: number, y: number, z: number): void {
    this.basis.lookAt(this.position, this.target.set(x,y,z), this.up);
    this.quaternion.setFromRotationMatrix(this.basis);
  }
  protected override updateOwnMatrixWorld(force: boolean): void {
    const previous = this.worldVersion;
    super.updateOwnMatrixWorld(force);
    if (previous !== this.worldVersion) this.matrixWorldInverse.copy(this.matrixWorld).invert();
  }
  getWorldDirection(out: Vector3): Vector3 {
    return out.setFromMatrixColumn(this.matrixWorld, 2).multiplyScalar(-1).normalize();
  }
}

/** Plane equations from a column-major view projection. Inside points have positive distance. */
export class Frustum {
  private readonly planes = new Float64Array(24);
  private readonly test = new Sphere(new Vector3(),0);

  setFromProjectionMatrix(m: Matrix4): void {
    const e = m.elements;
    for (let i = 0; i < 6; i++) {
      const sign = i % 2 ? -1 : 1, axis = i >> 1, row = i * 4;
      const a = e[3]! + sign * e[axis]!, b = e[7]! + sign * e[axis+4]!, c = e[11]! + sign * e[axis+8]!;
      const norm = 1 / Math.hypot(a,b,c);
      this.planes[row] = a * norm;
      this.planes[row+1] = b * norm;
      this.planes[row+2] = c * norm;
      this.planes[row+3] = (e[15]! + sign * e[axis+12]!) * norm;
    }
  }
  containsVolume(x: number, y: number, z: number, r: number): boolean {
    const p = this.planes;
    for (let i = 0; i < 24; i += 4) {
      if (p[i]! * x + p[i+1]! * y + p[i+2]! * z + p[i+3]! < -r) return false;
    }
    return true;
  }
  intersectsSphere(s: Sphere): boolean {
    return this.containsVolume(s.center.x, s.center.y, s.center.z, s.radius);
  }
  intersectsObject(mesh: Mesh): boolean {
    const g = mesh.geometry;
    if (!mesh.boundingSphere) g.ensureBoundingSphere();
    return this.intersectsSphere(this.test.copy(mesh.boundingSphere ?? g.boundingSphere!).applyMatrix4(mesh.matrixWorld));
  }
  intersectsSprite(sprite: Sprite): boolean {
    const m = sprite.matrixWorld;
    return this.containsVolume(m.elements[12]!,m.elements[13]!,m.elements[14]!,m.getMaxScaleOnAxis() * Math.SQRT1_2);
  }
}

/** Nearest double-sided hit on rigid triangle meshes in world space.
 * Call updateMatrixWorld() on the root before projecting a batch of points. */
export function projectSurface(meshes: readonly Spatial[], origin: Vector3, direction: Vector3): Vector3 | null {
  const a = new Vector3(), edge1 = new Vector3(), edge2 = new Vector3();
  const p = new Vector3(), q = new Vector3(), offset = new Vector3();
  let closest = Infinity;
  for (const mesh of meshes) {
    if (!(mesh instanceof Mesh)) continue;
    const g: BufferGeometry = mesh.geometry;
    const pos = g.attributes.position;
    if (!pos) continue;
    const count = g.index?.count ?? pos.count;
    const read = (out: Vector3, i: number) => {
      const j = g.index?.getX(i) ?? i;
      return out.set(pos.getX(j), pos.getY(j), pos.getZ(j)).applyMatrix4(mesh.matrixWorld);
    };
    for (let i = 0; i + 2 < count; i += 3) {
      read(a, i);
      read(edge1, i + 1).sub(a);
      read(edge2, i + 2).sub(a);
      p.crossVectors(direction, edge2);
      const det = edge1.dot(p);
      if (Math.abs(det) < 1e-12) continue;
      offset.subVectors(origin, a);
      const u = offset.dot(p) / det;
      if (u < 0 || u > 1) continue;
      q.crossVectors(offset, edge1);
      const v = direction.dot(q) / det;
      if (v < 0 || u + v > 1) continue;
      const t = edge2.dot(q) / det;
      if (t >= 0 && t < closest) closest = t;
    }
  }
  return closest === Infinity ? null : origin.clone().addScaledVector(direction, closest);
}
