// CPU mesh builders for the OgreWM streaming renderer. Attributes stay in their
// source precision until the application prepares the final interleaved upload.
import { Matrix3, Matrix4, Sphere, Vector3 } from "./math.js";

type Storage = Float32Array | Uint8Array | Uint16Array | Uint32Array | Int8Array | Int16Array | Int32Array;
export const DynamicDrawUsage = 1;

function unitScale(array: Storage): number {
  if (array instanceof Float32Array) return 1;
  const signed = array instanceof Int8Array || array instanceof Int16Array || array instanceof Int32Array;
  return 2 ** (8 * array.BYTES_PER_ELEMENT - Number(signed)) - 1;
}

export class BufferAttribute {
  readonly count: number;
  private readonly unit: number;
  usage = 0;
  version = 0;
  name = "";

  constructor(readonly array: Storage, readonly itemSize: number, readonly normalized = false) {
    if (!Number.isInteger(itemSize) || itemSize <= 0 || array.length % itemSize) {
      throw new RangeError("Attribute contains incomplete vertices");
    }
    this.count = array.length / itemSize;
    this.unit = normalized ? unitScale(array) : 1;
  }

  setUsage(usage: number): this { this.usage = usage; return this; }
  set needsUpdate(changed: boolean) { if (changed) this.version++; }

  getComponent(i: number, channel: number): number {
    const raw = this.array[i * this.itemSize + channel]!;
    return this.unit === 1 ? raw : Math.max(-1, raw / this.unit);
  }

  private put(i: number, channel: number, value: number): this {
    this.array[i * this.itemSize + channel] = this.unit === 1 ? value : Math.round(value * this.unit);
    return this;
  }

  getX(i: number): number { return this.getComponent(i, 0); }
  getY(i: number): number { return this.getComponent(i, 1); }
  getZ(i: number): number { return this.getComponent(i, 2); }
  getW(i: number): number { return this.getComponent(i, 3); }
  setX(i: number, x: number): this { return this.put(i, 0, x); }
  setY(i: number, y: number): this { return this.put(i, 1, y); }
  setZ(i: number, z: number): this { return this.put(i, 2, z); }
  setW(i: number, w: number): this { return this.put(i, 3, w); }
  setXY(i: number, x: number, y: number): this { return this.setX(i, x).setY(i, y); }
  setXYZ(i: number, x: number, y: number, z: number): this { return this.setXY(i, x, y).setZ(i, z); }
  setXYZW(i: number, x: number, y: number, z: number, w: number): this {
    return this.setXYZ(i, x, y, z).setW(i, w);
  }

  clone(): BufferAttribute {
    const copy = new BufferAttribute(this.array.slice(), this.itemSize, this.normalized);
    copy.name = this.name;
    return copy.setUsage(this.usage);
  }
}

export class Float32BufferAttribute extends BufferAttribute {
  constructor(data: ArrayLike<number>, width: number, normalized = false) {
    super(data instanceof Float32Array ? data : Float32Array.from(data), width, normalized);
  }
}

export class Uint16BufferAttribute extends BufferAttribute {
  constructor(data: ArrayLike<number>, width: number, normalized = false) {
    super(data instanceof Uint16Array ? data : Uint16Array.from(data), width, normalized);
  }
}

export class BufferGeometry {
  name = "";
  index: BufferAttribute | null = null;
  attributes: Record<string, BufferAttribute> = {};
  morphAttributes: Record<string, BufferAttribute[]> = {};
  morphTargetsRelative = false;
  boundingSphere: Sphere | null = null;
  private boundAttributes: { attribute: BufferAttribute; version: number }[] = [];
  private boundRelative = false;

  private currentBoundAttributes() {
    return [this.getAttribute("position"), ...(this.morphAttributes.position ?? [])];
  }
  /** Recompute the default bound after replacing or editing positions or morph targets. */
  ensureBoundingSphere(): void {
    const attrs = this.currentBoundAttributes();
    if (!this.boundingSphere || this.boundRelative !== this.morphTargetsRelative ||
        attrs.length !== this.boundAttributes.length ||
        attrs.some((a, i) => a !== this.boundAttributes[i]?.attribute ||
          a.version !== this.boundAttributes[i]?.version)) this.computeBoundingSphere();
  }

  getAttribute(name: string): BufferAttribute {
    const a = this.attributes[name];
    if (!a) throw new RangeError("Missing vertex attribute " + name);
    return a;
  }

  setAttribute(name: string, a: BufferAttribute): this {
    this.attributes[name] = a;
    if (name === "position") this.boundingSphere = null;
    return this;
  }

  setIndex(indices: number[] | Uint32Array | Uint16Array | BufferAttribute | null): this {
    if (indices === null || indices instanceof BufferAttribute) {
      if (indices && indices.itemSize !== 1) throw new RangeError("Indices must be scalar");
      this.index = indices;
    } else {
      this.index = new BufferAttribute(Array.isArray(indices) ? Uint32Array.from(indices) : indices, 1);
    }
    return this;
  }

  clone(): BufferGeometry {
    const g = new BufferGeometry();
    g.name = this.name;
    g.setIndex(this.index?.clone() ?? null);
    for (const [key, a] of Object.entries(this.attributes)) g.setAttribute(key, a.clone());
    for (const [key, list] of Object.entries(this.morphAttributes)) {
      g.morphAttributes[key] = list.map(a => a.clone());
    }
    g.morphTargetsRelative = this.morphTargetsRelative;
    return g;
  }

  /** Area-weighted smoothing respects hard edges represented by duplicated vertices. */
  computeVertexNormals(): void {
    const p = this.getAttribute("position");
    let normal = this.attributes.normal;
    if (!normal || normal.count !== p.count || normal.itemSize !== 3 || !(normal.array instanceof Float32Array)) {
      normal = new Float32BufferAttribute(new Float32Array(p.count * 3), 3);
      this.setAttribute("normal", normal);
    }
    const data = normal.array;
    data.fill(0);
    const order = this.index?.array;
    const end = order?.length ?? p.count;
    const accumulate = (i: number, x: number, y: number, z: number) => {
      const offset = i * 3;
      data[offset] = data[offset]! + x;
      data[offset + 1] = data[offset + 1]! + y;
      data[offset + 2] = data[offset + 2]! + z;
    };
    for (let k = 0; k + 2 < end; k += 3) {
      const a = order ? order[k]! : k;
      const b = order ? order[k + 1]! : k + 1;
      const c = order ? order[k + 2]! : k + 2;
      if (a >= p.count || b >= p.count || c >= p.count) throw new RangeError("Invalid triangle index");
      const ax = p.getX(a), ay = p.getY(a), az = p.getZ(a);
      const bx = p.getX(b) - ax, by = p.getY(b) - ay, bz = p.getZ(b) - az;
      const cx = p.getX(c) - ax, cy = p.getY(c) - ay, cz = p.getZ(c) - az;
      const x = by * cz - bz * cy, y = bz * cx - bx * cz, z = bx * cy - by * cx;
      accumulate(a, x, y, z);
      accumulate(b, x, y, z);
      accumulate(c, x, y, z);
    }
    for (let k = 0; k < data.length; k += 3) {
      const x = data[k]!, y = data[k + 1]!, z = data[k + 2]!;
      const length = Math.sqrt(x * x + y * y + z * z);
      if (length > 0) {
        data[k] = x / length;
        data[k + 1] = y / length;
        data[k + 2] = z / length;
      }
    }
    normal.needsUpdate = true;
  }

  /** Bound the base positions plus the possible displacement of every active shape. */
  computeBoundingSphere(): void {
    this.boundAttributes = this.currentBoundAttributes().map(attribute => ({ attribute, version: attribute.version }));
    this.boundRelative = this.morphTargetsRelative;
    const p = this.getAttribute("position");
    const center = new Vector3();
    if (!p.count) {
      this.boundingSphere = new Sphere(center, 0);
      return;
    }
    let minX = Infinity, minY = Infinity, minZ = Infinity;
    let maxX = -Infinity, maxY = -Infinity, maxZ = -Infinity;
    for (let i = 0; i < p.count; i++) {
      const x = p.getX(i), y = p.getY(i), z = p.getZ(i);
      minX = Math.min(x, minX); maxX = Math.max(x, maxX);
      minY = Math.min(y, minY); maxY = Math.max(y, maxY);
      minZ = Math.min(z, minZ); maxZ = Math.max(z, maxZ);
    }
    center.set((minX + maxX) / 2, (minY + maxY) / 2, (minZ + maxZ) / 2);
    let radius2 = 0;
    const shapes = this.morphAttributes.position;
    for (let i = 0; i < p.count; i++) {
      let x = Math.abs(p.getX(i) - center.x);
      let y = Math.abs(p.getY(i) - center.y);
      let z = Math.abs(p.getZ(i) - center.z);
      if (shapes) {
        for (const shape of shapes) {
          x += Math.abs(shape.getX(i) - (this.morphTargetsRelative ? 0 : p.getX(i)));
          y += Math.abs(shape.getY(i) - (this.morphTargetsRelative ? 0 : p.getY(i)));
          z += Math.abs(shape.getZ(i) - (this.morphTargetsRelative ? 0 : p.getZ(i)));
        }
      }
      radius2 = Math.max(radius2, x * x + y * y + z * z);
    }
    this.boundingSphere = new Sphere(center, Math.sqrt(radius2));
  }

  applyMatrix4(m: Matrix4): this {
    const v = new Vector3();
    const p = this.getAttribute("position");
    const n = this.attributes.normal;
    const normalTransform = n ? new Matrix3().getNormalMatrix(m) : null;
    for (let i = 0; i < p.count; i++) {
      v.fromBufferAttribute(p, i).applyMatrix4(m);
      p.setXYZ(i, v.x, v.y, v.z);
      if (n && normalTransform) {
        v.fromBufferAttribute(n, i).applyMatrix3(normalTransform).normalize();
        n.setXYZ(i, v.x, v.y, v.z);
      }
    }
    this.boundingSphere = null;
    p.needsUpdate = true;
    if (n) n.needsUpdate = true;
    return this;
  }

  translate(x: number, y: number, z: number): this {
    return this.applyMatrix4(new Matrix4().makeTranslation(x, y, z));
  }
  scale(x: number, y: number, z: number): this {
    return this.applyMatrix4(new Matrix4().makeScale(x, y, z));
  }
  rotateX(angle: number): this { return this.applyMatrix4(new Matrix4().makeRotationX(angle)); }
  rotateY(angle: number): this { return this.applyMatrix4(new Matrix4().makeRotationY(angle)); }
  rotateZ(angle: number): this { return this.applyMatrix4(new Matrix4().makeRotationZ(angle)); }
}

/** Combine rigid pieces in input order, preserving vertex IDs within each piece. */
export function mergeGeometries(parts: readonly BufferGeometry[]): BufferGeometry {
  const result = new BufferGeometry();
  const first = parts[0];
  if (!first) return result;
  const names = Object.keys(first.attributes);
  let vertices = 0, elements = 0;
  for (const g of parts) {
    if (Object.keys(g.morphAttributes).length || Object.keys(g.attributes).length !== names.length) {
      throw new RangeError("Expected rigid meshes with matching attributes");
    }
    const count = g.getAttribute("position").count;
    vertices += count;
    elements += g.index?.count ?? count;
  }
  for (const name of names) {
    const width = first.getAttribute(name).itemSize;
    const buffer = new Float32Array(vertices * width);
    let at = 0;
    for (const g of parts) {
      const stream = g.getAttribute(name);
      if (stream.itemSize !== width || stream.count !== g.getAttribute("position").count) {
        throw new RangeError("Incompatible attribute " + name);
      }
      if (stream.normalized) {
        for (let i = 0; i < stream.count; i++) {
          for (let j = 0; j < width; j++) buffer[at++] = stream.getComponent(i, j);
        }
      } else {
        buffer.set(stream.array, at);
        at += stream.array.length;
      }
    }
    result.setAttribute(name, new Float32BufferAttribute(buffer, width));
  }
  const indices = new Uint32Array(elements);
  let cursor = 0, base = 0;
  for (const g of parts) {
    const n = g.getAttribute("position").count;
    const count = g.index?.count ?? n;
    for (let j = 0; j < count; j++) indices[cursor++] = base + (g.index?.getX(j) ?? j);
    base += n;
  }
  return result.setIndex(indices);
}

const circle = Math.PI * 2;
type Triple = [number, number, number];

class Surface {
  position: number[] = [];
  normal: number[] = [];
  uv: number[] = [];
  index: number[] = [];

  vertex(p: Triple, n: Triple, u: number, v: number): number {
    const ix = this.position.length / 3;
    this.position.push(...p);
    this.normal.push(...n);
    this.uv.push(u, v);
    return ix;
  }

  // Duplicate the last row or column at texture seams. Reversing the winding
  // toggles between outward normals along dv cross du and du cross dv.
  grid(cols: number, rows: number, sample: (u: number, v: number) => void,
       reverse = false, poles = false): void {
    const start = this.position.length / 3;
    for (let row = 0; row <= rows; row++) {
      for (let col = 0; col <= cols; col++) {
        sample(col / cols, row / rows);
        if (row === rows || col === cols) continue;
        const a = start + row * (cols + 1) + col, b = a + 1;
        const c = a + cols + 1, d = c + 1;
        if (!poles || row > 0) this.index.push(a, reverse ? b : c, reverse ? c : b);
        if (!poles || row + 1 < rows) this.index.push(d, reverse ? c : b, reverse ? b : c);
      }
    }
  }

  finish(g: BufferGeometry): void {
    g.setAttribute("position", new Float32BufferAttribute(this.position, 3));
    g.setAttribute("normal", new Float32BufferAttribute(this.normal, 3));
    g.setAttribute("uv", new Float32BufferAttribute(this.uv, 2));
    g.setIndex(this.index);
  }
}

function segments(value: number, min: number): number {
  if (!Number.isFinite(value)) throw new RangeError("Expected finite segment count");
  return Math.max(min, Math.floor(value));
}

export class PlaneGeometry extends BufferGeometry {
  constructor(width = 1, height = 1, nx = 1, ny = 1) {
    super();
    const s = new Surface();
    s.grid(segments(nx, 1), segments(ny, 1), (u, v) => {
      s.vertex([(u - 0.5) * width, (0.5 - v) * height, 0], [0, 0, 1], u, 1 - v);
    });
    s.finish(this);
  }
}

export class BoxGeometry extends BufferGeometry {
  constructor(width = 1, height = 1, depth = 1) {
    super();
    const s = new Surface();
    const edges = [width, height, depth];
    // Use a right-handed tangent basis on each of the six faces.
    for (let axis = 0; axis < 3; axis++) {
      const horizontal = axis === 0 ? 2 : 0;
      const vertical = axis === 1 ? 2 : 1;
      for (const sign of [-1, 1]) {
        const n: Triple = [0, 0, 0];
        n[axis] = sign;
        s.grid(1, 1, (u, v) => {
          const p: Triple = [0, 0, 0];
          p[axis] = sign * edges[axis]! * 0.5;
          p[horizontal] = (u - 0.5) * edges[horizontal]! * (axis === 1 ? 1 : axis === 0 ? -sign : sign);
          p[vertical] = (0.5 - v) * edges[vertical]! * (axis === 1 ? -sign : 1);
          s.vertex(p, n, u, 1 - v);
        });
      }
    }
    s.finish(this);
  }
}

export class SphereGeometry extends BufferGeometry {
  constructor(radius = 1, horizontal = 32, vertical = 16) {
    super();
    const s = new Surface();
    s.grid(segments(horizontal, 3), segments(vertical, 2), (u, v) => {
      const angle = u * circle, latitude = v * Math.PI;
      const ring = Math.sin(latitude);
      const x = -ring * Math.cos(angle), y = Math.cos(latitude), z = ring * Math.sin(angle);
      s.vertex([radius * x, radius * y, radius * z], [x, y, z], u, 1 - v);
    }, false, true);
    s.finish(this);
  }
}

export class CylinderGeometry extends BufferGeometry {
  constructor(top = 1, bottom = 1, height = 1, slices = 32, rows = 1, open = false) {
    super();
    const s = new Surface();
    const count = segments(slices, 3);
    const side = Math.hypot(height, bottom - top) || 1;
    s.grid(count, segments(rows, 1), (u, v) => {
      const r = top + v * (bottom - top);
      const x = Math.sin(circle * u), z = Math.cos(circle * u);
      s.vertex([r * x, (0.5 - v) * height, r * z],
        [height * x / side, (bottom - top) / side, height * z / side], u, 1 - v);
    });
    if (!open) {
      for (const sign of [1, -1]) {
        const r = sign > 0 ? top : bottom;
        if (!r) continue;
        const n: Triple = [0, sign, 0], y = sign * height / 2;
        const center = s.vertex([0, y, 0], n, 0.5, 0.5);
        for (let k = 0; k < count; k++) {
          const angle = sign * circle * k / count;
          const x = Math.sin(angle), z = Math.cos(angle);
          const current = s.vertex([x * r, y, z * r], n, (1 + x) / 2, (1 + z * sign) / 2);
          s.index.push(center, current, k + 1 === count ? center + 1 : current + 1);
        }
      }
    }
    s.finish(this);
  }
}

export class TorusGeometry extends BufferGeometry {
  constructor(radius = 1, tube = 0.4, crossSection = 12, slices = 48) {
    super();
    const s = new Surface();
    s.grid(segments(slices, 3), segments(crossSection, 3), (u, v) => {
      const x = Math.cos(circle * u), y = Math.sin(circle * u);
      const width = Math.cos(circle * v), z = Math.sin(circle * v), ring = radius + width * tube;
      s.vertex([x * ring, y * ring, tube * z], [x * width, y * width, z], u, v);
    }, true);
    s.finish(this);
  }
}

function facets(g: BufferGeometry, radius: number, pentagonal: boolean): void {
  const shape = new Surface();
  const north = new Vector3(0, radius, 0), south = new Vector3(0, -radius, 0);
  const n = pentagonal ? 5 : 4;
  const height = pentagonal ? radius / Math.sqrt(5) : 0;
  const r = Math.sqrt(radius * radius - height * height);
  const ring = (y: number, bias: number) => Array.from({ length: n }, (_, i) => {
    const azimuth = (i + bias) * circle / n;
    return new Vector3(r * Math.sin(azimuth), y, r * Math.cos(azimuth));
  });
  const top = ring(height, 0);
  const base = pentagonal ? ring(-height, 0.5) : top;
  const face = (a: Vector3, b: Vector3, c: Vector3) => {
    const normal = new Vector3().subVectors(b, a).cross(new Vector3().subVectors(c, a)).normalize();
    if (normal.dot(a) < 0) {
      [b, c] = [c, b];
      normal.multiplyScalar(-1);
    }
    for (const p of [a, b, c]) {
      const u = 0.5 + Math.atan2(p.x, p.z) / circle;
      shape.index.push(shape.vertex([p.x, p.y, p.z], [normal.x, normal.y, normal.z], u, 0.5 + p.y / (2 * radius || 1)));
    }
  };
  for (let i = 0; i < n; i++) {
    const j = (i + 1) % n;
    face(north, top[i]!, top[j]!);
    face(south, base[j]!, base[i]!);
    if (pentagonal) {
      face(top[i]!, base[i]!, top[j]!);
      face(base[i]!, base[j]!, top[j]!);
    }
  }
  shape.finish(g);
}

export class IcosahedronGeometry extends BufferGeometry {
  constructor(radius = 1) { super(); facets(this, radius, true); }
}

export class OctahedronGeometry extends BufferGeometry {
  constructor(radius = 1) { super(); facets(this, radius, false); }
}

interface SampledPath {
  points: Vector3[];
  tangents: Vector3[];
}

/** Centripetal Catmull-Rom spans sampled by arc length. Construct a new curve after editing knots. */
export class CatmullRomCurve3 {
  private readonly points: Vector3[] = [];
  private readonly derivatives: Vector3[] = [];
  private readonly duration: number[] = [];
  private readonly distance: Float64Array;
  private readonly steps = 16;
  private cached?: SampledPath;

  constructor(guide: readonly Vector3[]) {
    for (const p of guide) {
      const prev = this.points[this.points.length - 1];
      if (!prev || prev.distanceToSquared(p) > 1e-18) this.points.push(p.clone());
    }
    if (this.points.length < 2) throw new RangeError("Curve needs two distinct points");
    const end = this.points.length - 1;
    const slopes: Vector3[] = [];
    for (let i = 0; i < end; i++) {
      const edge = new Vector3().subVectors(this.points[i + 1]!, this.points[i]!);
      const width = Math.sqrt(edge.length());
      this.duration.push(width);
      slopes.push(edge.multiplyScalar(1 / width));
    }
    this.derivatives.push(slopes[0]!);
    for (let i = 1; i < end; i++) {
      const left = this.duration[i - 1]!, right = this.duration[i]!;
      this.derivatives.push(slopes[i - 1]!.clone().lerp(slopes[i]!, left / (left + right)));
    }
    this.derivatives.push(slopes[end - 1]!);
    this.distance = new Float64Array(end * this.steps + 1);
    const current = new Vector3(), previous = this.points[0]!.clone();
    for (let i = 1; i < this.distance.length; i++) {
      this.evaluate(i / this.steps, current);
      this.distance[i] = this.distance[i - 1]! + previous.distanceTo(current);
      previous.copy(current);
    }
  }

  private evaluate(t: number, output: Vector3, tangent?: Vector3): void {
    const i = Math.min(this.duration.length - 1, Math.floor(t));
    const x = t - i, y = 1 - x, span = this.duration[i]!;
    const delta = this.points[i + 1]!, start = this.points[i]!;
    const a = this.derivatives[i]!, b = this.derivatives[i + 1]!;
    output.copy(start).lerp(delta, x * x * (1 + 2 * y))
      .addScaledVector(a, x * y * y * span).addScaledVector(b, -y * x * x * span);
    if (tangent) {
      tangent.subVectors(delta, start).multiplyScalar(6 * x * y)
        .addScaledVector(a, y * (1 - 3 * x) * span).addScaledVector(b, x * (3 * x - 2) * span);
      if (tangent.lengthSq() < 1e-16) tangent.subVectors(delta, start);
      tangent.normalize();
    }
  }

  private sample(divisions: number): SampledPath {
    if (!Number.isInteger(divisions) || divisions < 1) throw new RangeError("Invalid path subdivisions");
    if (this.cached?.points.length === divisions + 1) return this.cached;
    const points: Vector3[] = [], tangents: Vector3[] = [];
    const end = this.distance.length - 1;
    let upper = 1;
    for (let i = 0; i <= divisions; i++) {
      const arc = this.distance[end]! * (i / divisions);
      while (upper < end && this.distance[upper]! < arc) upper++;
      const previous = this.distance[upper - 1]!;
      const fraction = (arc - previous) / (this.distance[upper]! - previous || 1);
      const point = new Vector3(), tangent = new Vector3();
      this.evaluate((upper - 1 + fraction) / this.steps, point, tangent);
      points.push(point);
      tangents.push(tangent);
    }
    return this.cached = { points, tangents };
  }

  getSpacedPoints(divisions: number): Vector3[] {
    return this.sample(divisions).points.map(p => p.clone());
  }

  /** Parallel transport keeps tube sections stable across straight segments and inflections. */
  computeFrenetFrames(divisions: number, closed: boolean) {
    const tangents = this.sample(divisions).tangents.map(t => t.clone());
    const normals: Vector3[] = [], binormals: Vector3[] = [];
    const t = tangents[0]!;
    const x = Math.abs(t.x), y = Math.abs(t.y), z = Math.abs(t.z);
    const n = z <= x && z <= y ? new Vector3(0, 0, -1) :
      y <= x ? new Vector3(0, -1, 0) : new Vector3(-1, 0, 0);
    const axis = new Vector3();
    for (let i = 0; i <= divisions; i++) {
      const direction = tangents[i]!;
      if (i > 0) {
        const previous = tangents[i - 1]!;
        axis.crossVectors(previous, direction);
        const sine = axis.length();
        if (sine > 1e-10) n.applyAxisAngle(axis.multiplyScalar(1 / sine), Math.atan2(sine, previous.dot(direction)));
      }
      n.addScaledVector(direction, -n.dot(direction)).normalize();
      normals.push(n.clone());
      binormals.push(new Vector3().crossVectors(direction, n));
    }
    if (closed) {
      const start = normals[0]!;
      const twist = Math.atan2(axis.crossVectors(n, start).dot(t), n.dot(start));
      for (let i = 1; i <= divisions; i++) {
        normals[i]!.applyAxisAngle(tangents[i]!, twist * i / divisions);
        binormals[i]!.crossVectors(tangents[i]!, normals[i]!);
      }
    }
    return { tangents, normals, binormals };
  }
}
