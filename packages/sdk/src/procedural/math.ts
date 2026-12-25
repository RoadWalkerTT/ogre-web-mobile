// CPU-side authoring math. Transform matrices are column-major, multiply
// column vectors, and retain double precision up to the final GPU upload.
type Numbers = number[] | Float32Array | Float64Array;
type XYZ = { x: number; y: number; z: number };
type XYZW = XYZ & { w: number };
type Projection = { matrixWorldInverse: Matrix4; projectionMatrix: Matrix4 };
type Attribute3 = { getX(i: number): number; getY(i: number): number; getZ(i: number): number };

function clamp(x: number, lo: number, hi: number): number {
  return x < lo ? lo : x > hi ? hi : x;
}

export const MathUtils = {
  clamp,
  lerp: (a: number, b: number, t: number) => a + (b - a) * t,
  smoothstep(x: number, lo: number, hi: number) {
    if (x <= lo) return 0;
    if (x >= hi) return 1;
    const t = (x - lo) / (hi - lo);
    return t * t * (3 - 2 * t);
  },
  degToRad: (degrees: number) => degrees * (Math.PI / 180),
  radToDeg: (radians: number) => radians * (180 / Math.PI),
};

export class Vector2 {
  constructor(public x = 0, public y = 0) { }
  set(x: number, y: number): this { this.x = x; this.y = y; return this; }
  setScalar(v: number): this { return this.set(v, v); }
  clone(): Vector2 { return new Vector2(this.x, this.y); }
  copy(v: Vector2): this { return this.set(v.x, v.y); }
  applyMatrix3(matrix: Matrix3): this {
    const m = matrix.elements;
    return this.set(m[0] * this.x + m[3] * this.y + m[6], m[1] * this.x + m[4] * this.y + m[7]);
  }
  toArray(): [number, number];
  toArray<T extends Numbers>(out: T, offset?: number): T;
  toArray(out: Numbers = [], i = 0): Numbers {
    out[i] = this.x; out[i + 1] = this.y;
    return out;
  }
}

export class Vector3 {
  constructor(public x = 0, public y = 0, public z = 0) { }
  set(x: number, y: number, z: number): this {
    this.x = x; this.y = y; this.z = z;
    return this;
  }
  setScalar(v: number): this { return this.set(v, v, v); }
  copy(v: XYZ): this { return this.set(v.x, v.y, v.z); }
  clone(): Vector3 { return new Vector3(this.x, this.y, this.z); }
  add(v: XYZ): this { return this.addVectors(this, v); }
  addVectors(a: XYZ, b: XYZ): this { return this.set(a.x + b.x, a.y + b.y, a.z + b.z); }
  sub(v: XYZ): this { return this.subVectors(this, v); }
  subVectors(a: XYZ, b: XYZ): this { return this.set(a.x - b.x, a.y - b.y, a.z - b.z); }
  addScaledVector(v: XYZ, k: number): this {
    return this.set(this.x + k * v.x, this.y + k * v.y, this.z + k * v.z);
  }
  multiplyScalar(k: number): this { return this.set(k * this.x, k * this.y, k * this.z); }
  divideScalar(k: number): this { return this.multiplyScalar(1 / k); }
  multiply(v: XYZ): this { return this.set(this.x * v.x, this.y * v.y, this.z * v.z); }
  negate(): this { return this.multiplyScalar(-1); }
  lerp(v: XYZ, t: number): this { return this.lerpVectors(this, v, t); }
  lerpVectors(a: XYZ, b: XYZ, t: number): this {
    return this.set(a.x + t * (b.x - a.x), a.y + t * (b.y - a.y), a.z + t * (b.z - a.z));
  }
  dot(v: XYZ): number { return this.x * v.x + this.y * v.y + this.z * v.z; }
  cross(v: XYZ): this { return this.crossVectors(this, v); }
  crossVectors(a: XYZ, b: XYZ): this {
    return this.set(a.y * b.z - b.y * a.z, a.z * b.x - b.z * a.x, a.x * b.y - b.x * a.y);
  }
  distanceToSquared(v: XYZ): number {
    const x = this.x - v.x, y = this.y - v.y, z = this.z - v.z;
    return x * x + y * y + z * z;
  }
  distanceTo(v: XYZ): number { return Math.sqrt(this.distanceToSquared(v)); }
  lengthSq(): number { return this.dot(this); }
  length(): number { return Math.sqrt(this.lengthSq()); }
  normalize(): this {
    const d = this.lengthSq();
    return d > 0 ? this.multiplyScalar(1 / Math.sqrt(d)) : this;
  }
  fromBufferAttribute(attr: Attribute3, i: number): this { return this.set(attr.getX(i), attr.getY(i), attr.getZ(i)); }
  fromArray(a: ArrayLike<number>, i = 0): this { return this.set(a[i]!, a[i + 1]!, a[i + 2]!); }
  toArray(): [number, number, number];
  toArray<T extends Numbers>(out: T, offset?: number): T;
  toArray(out: Numbers = [], i = 0): Numbers {
    out[i] = this.x; out[i + 1] = this.y; out[i + 2] = this.z;
    return out;
  }
  setFromMatrixColumn(matrix: Matrix4, i: number): this { return this.fromArray(matrix.elements, i * 4); }
  setFromMatrixPosition(matrix: Matrix4): this { return this.fromArray(matrix.elements, 12); }
  applyAxisAngle(unit: XYZ, radians: number): this {
    const k = Math.cos(radians), s = Math.sin(radians), d = (1 - k) * this.dot(unit);
    const { x, y, z } = this;
    return this.set(k * x + d * unit.x + s * (unit.y * z - unit.z * y),
      k * y + d * unit.y + s * (unit.z * x - unit.x * z),
      k * z + d * unit.z + s * (unit.x * y - unit.y * x));
  }
  applyQuaternion(q: XYZW): this {
    // For a unit quaternion with imaginary part u, v' = v + 2(w + u cross)(u cross v).
    const { x, y, z } = this;
    const a = q.y * z - q.z * y, b = q.z * x - q.x * z, c = q.x * y - q.y * x;
    return this.set(x + 2 * (q.w * a + q.y * c - q.z * b),
      y + 2 * (q.w * b + q.z * a - q.x * c),
      z + 2 * (q.w * c + q.x * b - q.y * a));
  }
  applyMatrix3(matrix: Matrix3): this {
    const m = matrix.elements, { x, y, z } = this;
    return this.set(m[0] * x + m[3] * y + m[6] * z, m[1] * x + m[4] * y + m[7] * z, m[2] * x + m[5] * y + m[8] * z);
  }
  transformDirection(matrix: Matrix4): this {
    const m = matrix.elements, { x, y, z } = this;
    return this.set(m[0] * x + m[4] * y + m[8] * z, m[1] * x + m[5] * y + m[9] * z, m[2] * x + m[6] * y + m[10] * z).normalize();
  }
  applyMatrix4(matrix: Matrix4): this {
    const m = matrix.elements, { x, y, z } = this;
    const s = 1 / (m[3] * x + m[7] * y + m[11] * z + m[15]);
    return this.set((m[0] * x + m[4] * y + m[8] * z + m[12]) * s,
      (m[1] * x + m[5] * y + m[9] * z + m[13]) * s,
      (m[2] * x + m[6] * y + m[10] * z + m[14]) * s);
  }
  project(camera: Projection): this {
    return this.applyMatrix4(camera.matrixWorldInverse).applyMatrix4(camera.projectionMatrix);
  }
}

export class Vector4 {
  constructor(public x = 0, public y = 0, public z = 0, public w = 1) { }
  set(x: number, y: number, z: number, w: number): this {
    this.x = x; this.y = y; this.z = z; this.w = w;
    return this;
  }
  copy(v: XYZW): this { return this.set(v.x, v.y, v.z, v.w); }
  clone(): Vector4 { return new Vector4(this.x, this.y, this.z, this.w); }
  toArray(): [number, number, number, number];
  toArray<T extends Numbers>(out: T, offset?: number): T;
  toArray(out: Numbers = [], i = 0): Numbers {
    out[i] = this.x; out[i + 1] = this.y; out[i + 2] = this.z; out[i + 3] = this.w;
    return out;
  }
}

export class Matrix3 {
  readonly elements: [number, number, number, number, number, number, number, number, number] = [1, 0, 0, 0, 1, 0, 0, 0, 1];
  set(a: number, b: number, c: number, d: number, e: number, f: number, g: number, h: number, i: number): this {
    const m = this.elements;
    m[0] = a; m[1] = d; m[2] = g;
    m[3] = b; m[4] = e; m[5] = h;
    m[6] = c; m[7] = f; m[8] = i;
    return this;
  }
  identity(): this { return this.set(1, 0, 0, 0, 1, 0, 0, 0, 1); }
  copy(matrix: Matrix3): this {
    for (let i = 0; i < 9; i++) this.elements[i] = matrix.elements[i]!;
    return this;
  }
  clone(): Matrix3 { return new Matrix3().copy(this); }
  setUvTransform(tx: number, ty: number, sx: number, sy: number, angle: number, cx: number, cy: number): this {
    const c = Math.cos(angle), s = Math.sin(angle);
    return this.set(sx * c, sx * s, cx + tx - sx * (cx * c + cy * s),
      -sy * s, sy * c, cy + ty - sy * (cy * c - cx * s),
      0, 0, 1);
  }
  getNormalMatrix(matrix: Matrix4): this {
    const m = matrix.elements;
    const a = m[0], b = m[4], c = m[8], d = m[1], e = m[5], f = m[9], g = m[2], h = m[6], i = m[10];
    const x = e * i - f * h, y = f * g - d * i, z = d * h - e * g;
    const det = a * x + b * y + c * z, k = det === 0 ? 0 : 1 / det;
    return this.set(k * x, k * y, k * z, k * (c * h - b * i), k * (a * i - c * g), k * (b * g - a * h), k * (b * f - c * e), k * (c * d - a * f), k * (a * e - b * d));
  }
}

// Axis permutation and handedness for each intrinsic Euler convention.
const axes = {
  XYZ: [0, 1, 2, 1], YZX: [1, 2, 0, 1], ZXY: [2, 0, 1, 1],
  XZY: [0, 2, 1, -1], YXZ: [1, 0, 2, -1], ZYX: [2, 1, 0, -1]
} as const;
export type EulerOrder = keyof typeof axes;

export class Euler {
  private changed = () => { };
  constructor(private rx = 0, private ry = 0, private rz = 0, private sequence: EulerOrder = "XYZ") { }
  get x(): number { return this.rx; }
  set x(v: number) { this.rx = v; this.changed(); }
  get y(): number { return this.ry; }
  set y(v: number) { this.ry = v; this.changed(); }
  get z(): number { return this.rz; }
  set z(v: number) { this.rz = v; this.changed(); }
  get order(): EulerOrder { return this.sequence; }
  set order(v: EulerOrder) { this.sequence = v; this.changed(); }
  _onChange(fn: () => void): this { this.changed = fn; return this; }
  set(x: number, y: number, z: number, order: EulerOrder = this.sequence, update = true): this {
    this.rx = x; this.ry = y; this.rz = z; this.sequence = order;
    if (update) this.changed();
    return this;
  }
  copy(e: Euler): this { return this.set(e.x, e.y, e.z, e.order); }
  clone(): Euler { return new Euler(this.rx, this.ry, this.rz, this.sequence); }
  setFromQuaternion(q: XYZW, order: EulerOrder = this.sequence, update = true): this {
    return this.setFromRotationMatrix(rotation.makeRotationFromQuaternion(q), order, update);
  }
  setFromRotationMatrix(matrix: Matrix4, order: EulerOrder = this.sequence, update = true): this {
    // Relabeling the axes reduces all six orders to XYZ. At gimbal lock
    // fix the last angle at zero and recover the combined angle on the first axis.
    const [a, b, c, sign] = axes[order], m = matrix.elements;
    const sinB = clamp(m[c * 4 + a]!, -1, 1);
    const locked = Math.abs(sinB) > 1 - 1e-12;
    const x = sign * (locked ? Math.atan2(m[b * 4 + c]!, m[b * 4 + b]!) : Math.atan2(-m[c * 4 + b]!, m[c * 4 + c]!));
    const y = sign * Math.asin(sinB);
    const z = locked ? 0 : sign * Math.atan2(-m[b * 4 + a]!, m[a * 4 + a]!);
    return this.set(a === 0 ? x : b === 0 ? y : z, a === 1 ? x : b === 1 ? y : z, a === 2 ? x : b === 2 ? y : z, order, update);
  }
}

export class Quaternion {
  private changed = () => { };
  constructor(private qx = 0, private qy = 0, private qz = 0, private qw = 1) { }
  get x(): number { return this.qx; }
  set x(v: number) { this.qx = v; this.changed(); }
  get y(): number { return this.qy; }
  set y(v: number) { this.qy = v; this.changed(); }
  get z(): number { return this.qz; }
  set z(v: number) { this.qz = v; this.changed(); }
  get w(): number { return this.qw; }
  set w(v: number) { this.qw = v; this.changed(); }
  _onChange(fn: () => void): this { this.changed = fn; return this; }
  set(x: number, y: number, z: number, w: number, update = true): this {
    this.qx = x; this.qy = y; this.qz = z; this.qw = w;
    if (update) this.changed();
    return this;
  }
  copy(q: XYZW): this { return this.set(q.x, q.y, q.z, q.w); }
  clone(): Quaternion { return new Quaternion(this.qx, this.qy, this.qz, this.qw); }
  identity(): this { return this.set(0, 0, 0, 1); }
  invert(): this { return this.set(-this.qx, -this.qy, -this.qz, this.qw); }
  normalize(): this {
    const { qx: x, qy: y, qz: z, qw: w } = this;
    const length = Math.sqrt(x * x + y * y + z * z + w * w);
    return length ? this.set(x / length, y / length, z / length, w / length) : this.identity();
  }
  multiply(q: XYZW): this { return this.multiplyQuaternions(this, q); }
  premultiply(q: XYZW): this { return this.multiplyQuaternions(q, this); }
  multiplyQuaternions(a: XYZW, b: XYZW): this {
    return this.set(a.w * b.x + b.w * a.x + a.y * b.z - a.z * b.y,
      a.w * b.y + b.w * a.y + a.z * b.x - a.x * b.z,
      a.w * b.z + b.w * a.z + a.x * b.y - a.y * b.x,
      a.w * b.w - a.x * b.x - a.y * b.y - a.z * b.z);
  }
  setFromAxisAngle(axis: XYZ, radians: number): this {
    const s = Math.sin(radians / 2);
    return this.set(s * axis.x, s * axis.y, s * axis.z, Math.cos(radians / 2));
  }
  setFromEuler(e: Euler, update = true): this {
    // Components of the ordered product of three half-angle rotors.
    const sx = Math.sin(e.x * .5), cx = Math.cos(e.x * .5);
    const sy = Math.sin(e.y * .5), cy = Math.cos(e.y * .5);
    const sz = Math.sin(e.z * .5), cz = Math.cos(e.z * .5);
    const [, j, , p] = axes[e.order];
    return this.set(sx * cy * cz + (j === 0 ? -p : p) * cx * sy * sz,
      cx * sy * cz + (j === 1 ? -p : p) * sx * cy * sz,
      cx * cy * sz + (j === 2 ? -p : p) * sx * sy * cz,
      cx * cy * cz - p * sx * sy * sz, update);
  }
  setFromUnitVectors(from: XYZ, to: XYZ): this {
    let x = from.y * to.z - from.z * to.y;
    let y = from.z * to.x - from.x * to.z;
    let z = from.x * to.y - from.y * to.x;
    let w = 1 + from.x * to.x + from.y * to.y + from.z * to.z;
    if (w < 1e-14) {
      // Opposite directions admit infinitely many half turns.
      w = 0;
      if (Math.abs(from.y) < 0.9) { x = -from.z; y = 0; z = from.x; }
      else { x = 0; y = from.z; z = -from.y; }
    }
    const k = 1 / Math.sqrt(x * x + y * y + z * z + w * w);
    return this.set(x * k, y * k, z * k, w * k);
  }
  setFromRotationMatrix(matrix: Matrix4, update = true): this {
    // Recover the largest quaternion component first to avoid small divisors.
    const m = matrix.elements;
    const a = m[0], b = m[5], c = m[10], trace = a + b + c;
    if (trace > 0) {
      const d = Math.sqrt(1 + trace) * 2;
      return this.set((m[6] - m[9]) / d, (m[8] - m[2]) / d, (m[1] - m[4]) / d, d / 4, update);
    }
    if (a >= b && a >= c) {
      const d = Math.sqrt(1 + a - b - c) * 2;
      return this.set(d / 4, (m[1] + m[4]) / d, (m[2] + m[8]) / d, (m[6] - m[9]) / d, update);
    }
    if (b >= c) {
      const d = Math.sqrt(1 + b - a - c) * 2;
      return this.set((m[1] + m[4]) / d, d / 4, (m[6] + m[9]) / d, (m[8] - m[2]) / d, update);
    }
    const d = Math.sqrt(1 + c - a - b) * 2;
    return this.set((m[2] + m[8]) / d, (m[6] + m[9]) / d, d / 4, (m[1] - m[4]) / d, update);
  }
}

type Elements4 = [
  number, number, number, number,
  number, number, number, number,
  number, number, number, number,
  number, number, number, number
];

export class Matrix4 {
  readonly elements: Elements4 = [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1];
  set(a: number, b: number, c: number, d: number, e: number, f: number, g: number, h: number,
    i: number, j: number, k: number, l: number, m: number, n: number, o: number, p: number): this {
    const out = this.elements;
    out[0] = a; out[1] = e; out[2] = i; out[3] = m;
    out[4] = b; out[5] = f; out[6] = j; out[7] = n;
    out[8] = c; out[9] = g; out[10] = k; out[11] = o;
    out[12] = d; out[13] = h; out[14] = l; out[15] = p;
    return this;
  }
  identity(): this { return this.set(1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1); }
  copy(matrix: Matrix4): this { return this.fromArray(matrix.elements); }
  clone(): Matrix4 { return new Matrix4().copy(this); }
  fromArray(data: ArrayLike<number>, start = 0): this {
    const m = this.elements;
    for (let i = 0; i < 16; i++) m[i] = data[start + i]!;
    return this;
  }
  toArray(): number[];
  toArray<T extends Numbers>(out: T, offset?: number): T;
  toArray(out: Numbers = [], start = 0): Numbers {
    const m = this.elements;
    for (let i = 0; i < 16; i++) out[start + i] = m[i]!;
    return out;
  }
  setPosition(v: XYZ): this;
  setPosition(x: number, y: number, z: number): this;
  setPosition(x: XYZ | number, y?: number, z?: number): this {
    const m = this.elements;
    if (typeof x === "number") { m[12] = x; m[13] = y!; m[14] = z!; }
    else { m[12] = x.x; m[13] = x.y; m[14] = x.z; }
    return this;
  }
  copyPosition(matrix: Matrix4): this {
    const m = matrix.elements;
    return this.setPosition(m[12], m[13], m[14]);
  }
  makeTranslation(v: XYZ): this;
  makeTranslation(x: number, y: number, z: number): this;
  makeTranslation(x: XYZ | number, y?: number, z?: number): this {
    this.identity();
    return typeof x === "number" ? this.setPosition(x, y!, z!) : this.setPosition(x);
  }
  makeScale(x: number, y: number, z: number): this {
    return this.set(x, 0, 0, 0, 0, y, 0, 0, 0, 0, z, 0, 0, 0, 0, 1);
  }
  makeRotationX(r: number): this {
    const c = Math.cos(r), s = Math.sin(r);
    return this.set(1, 0, 0, 0, 0, c, -s, 0, 0, s, c, 0, 0, 0, 0, 1);
  }
  makeRotationY(r: number): this {
    const c = Math.cos(r), s = Math.sin(r);
    return this.set(c, 0, s, 0, 0, 1, 0, 0, -s, 0, c, 0, 0, 0, 0, 1);
  }
  makeRotationZ(r: number): this {
    const c = Math.cos(r), s = Math.sin(r);
    return this.set(c, -s, 0, 0, s, c, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1);
  }
  makeRotationFromQuaternion(q: XYZW): this { return this.compose(origin, q, unitScale); }
  makeRotationFromEuler(e: Euler): this { return this.makeRotationFromQuaternion(rotor.setFromEuler(e, false)); }
  compose(position: XYZ, q: XYZW, scale: XYZ): this {
    const { x, y, z, w } = q, a = scale.x, b = scale.y, c = scale.z;
    const xx = x * x, yy = y * y, zz = z * z, xy = x * y, xz = x * z, yz = y * z, wx = w * x, wy = w * y, wz = w * z;
    return this.set(
      a * (1 - 2 * (yy + zz)), b * 2 * (xy - wz), c * 2 * (xz + wy), position.x,
      a * 2 * (xy + wz), b * (1 - 2 * (xx + zz)), c * 2 * (yz - wx), position.y,
      a * 2 * (xz - wy), b * 2 * (yz + wx), c * (1 - 2 * (xx + yy)), position.z,
      0, 0, 0, 1
    );
  }
  decompose(position: Vector3, q: Quaternion, scale: Vector3): this {
    const m = this.elements;
    const sx = Math.hypot(m[0], m[1], m[2]) * (this.determinant() < 0 ? -1 : 1);
    const sy = Math.hypot(m[4], m[5], m[6]), sz = Math.hypot(m[8], m[9], m[10]);
    position.setFromMatrixPosition(this);
    scale.set(sx, sy, sz);
    if (sx * sy * sz === 0) q.identity();
    else q.setFromRotationMatrix(rotation.copy(this).scale(reciprocal.set(1 / sx, 1 / sy, 1 / sz)));
    return this;
  }
  extractRotation(matrix: Matrix4): this {
    const m = matrix.elements;
    const a = 1 / Math.hypot(m[0], m[1], m[2]), b = 1 / Math.hypot(m[4], m[5], m[6]), c = 1 / Math.hypot(m[8], m[9], m[10]);
    return this.set(m[0] * a, m[4] * b, m[8] * c, 0, m[1] * a, m[5] * b, m[9] * c, 0, m[2] * a, m[6] * b, m[10] * c, 0, 0, 0, 0, 1);
  }
  scale(v: XYZ): this {
    const m = this.elements;
    for (let r = 0; r < 4; r++) {
      m[r] = m[r]! * v.x; m[r + 4] = m[r + 4]! * v.y; m[r + 8] = m[r + 8]! * v.z;
    }
    return this;
  }
  getMaxScaleOnAxis(): number {
    const m = this.elements;
    return Math.sqrt(Math.max(m[0] * m[0] + m[1] * m[1] + m[2] * m[2], m[4] * m[4] + m[5] * m[5] + m[6] * m[6], m[8] * m[8] + m[9] * m[9] + m[10] * m[10]));
  }
  multiply(matrix: Matrix4): this { return this.multiplyMatrices(this, matrix); }
  premultiply(matrix: Matrix4): this { return this.multiplyMatrices(matrix, this); }
  multiplyMatrices(left: Matrix4, right: Matrix4): this {
    // Cache the left columns before writing, so both factors can alias the result.
    const a = left.elements, b = right.elements, m = this.elements;
    const ax = a[0], ay = a[1], az = a[2], aw = a[3], bx = a[4], by = a[5], bz = a[6], bw = a[7];
    const cx = a[8], cy = a[9], cz = a[10], cw = a[11], dx = a[12], dy = a[13], dz = a[14], dw = a[15];
    for (let k = 0; k < 16; k += 4) {
      const x = b[k]!, y = b[k + 1]!, z = b[k + 2]!, w = b[k + 3]!;
      m[k] = x * ax + y * bx + z * cx + w * dx;
      m[k + 1] = x * ay + y * by + z * cy + w * dy;
      m[k + 2] = x * az + y * bz + z * cz + w * dz;
      m[k + 3] = x * aw + y * bw + z * cw + w * dw;
    }
    return this;
  }
  determinant(): number {
    const m = this.elements;
    const a = m[0], b = m[4], c = m[8], d = m[12], e = m[1], f = m[5], g = m[9], h = m[13];
    const i = m[2], j = m[6], k = m[10], l = m[14], p = m[3], q = m[7], r = m[11], s = m[15];
    return (a * f - b * e) * (k * s - l * r) - (a * g - c * e) * (j * s - l * q) + (a * h - d * e) * (j * r - k * q)
      + (b * g - c * f) * (i * s - l * p) - (b * h - d * f) * (i * r - k * p) + (c * h - d * g) * (i * q - j * p);
  }
  invert(): this {
    const m = this.elements;
    const a = m[0], b = m[4], c = m[8], d = m[12], e = m[1], f = m[5], g = m[9], h = m[13];
    const i = m[2], j = m[6], k = m[10], l = m[14], p = m[3], q = m[7], r = m[11], s = m[15];
    if (p === 0 && q === 0 && r === 0 && s === 1) {
      const A = f * k - g * j, B = c * j - b * k, C = b * g - c * f;
      const D = g * i - e * k, E = a * k - c * i, F = c * e - a * g;
      const G = e * j - f * i, H = b * i - a * j, I = a * f - b * e;
      const det = a * A + b * D + c * G;
      if (det === 0) { this.elements.fill(0); return this; }
      const v = 1 / det;
      return this.set(A * v, B * v, C * v, -(A * d + B * h + C * l) * v, D * v, E * v, F * v, -(D * d + E * h + F * l) * v,
        G * v, H * v, I * v, -(G * d + H * h + I * l) * v, 0, 0, 0, 1);
    }
    // General projective case, expanding the adjugate in pairs of rows.
    const u = a * f - b * e, v = a * g - c * e, w = a * h - d * e, x = b * g - c * f, y = b * h - d * f, z = c * h - d * g;
    const U = i * q - j * p, V = i * r - k * p, W = i * s - l * p, X = j * r - k * q, Y = j * s - l * q, Z = k * s - l * r;
    const det = u * Z - v * Y + w * X + x * W - y * V + z * U;
    if (det === 0) { this.elements.fill(0); return this; }
    const t = 1 / det;
    return this.set(
      t * (f * Z - g * Y + h * X), -t * (b * Z - c * Y + d * X), t * (q * z - r * y + s * x), -t * (j * z - k * y + l * x),
      -t * (e * Z - g * W + h * V), t * (a * Z - c * W + d * V), -t * (p * z - r * w + s * v), t * (i * z - k * w + l * v),
      t * (e * Y - f * W + h * U), -t * (a * Y - b * W + d * U), t * (p * y - q * w + s * u), -t * (i * y - j * w + l * u),
      -t * (e * X - f * V + g * U), t * (a * X - b * V + c * U), -t * (p * x - q * v + r * u), t * (i * x - j * v + k * u)
    );
  }
  /** Orient local +Z away from the target. Keep translation untouched. */
  lookAt(eye: XYZ, target: XYZ, up: XYZ): this {
    back.subVectors(eye, target);
    if (back.lengthSq() === 0) back.set(0, 0, 1);
    back.normalize();
    right.crossVectors(up, back);
    if (right.lengthSq() < 1e-20) {
      if (Math.abs(back.x) < .9) right.set(0, -back.z, back.y);
      else right.set(back.z, 0, -back.x);
    }
    right.normalize();
    vertical.crossVectors(back, right);
    const m = this.elements;
    right.toArray(m, 0); vertical.toArray(m, 4); back.toArray(m, 8);
    return this;
  }
  /** A right-handed camera looking down -Z with [-1, 1] normalized clip depth. */
  makePerspective(left: number, right: number, top: number, bottom: number, near: number, far: number): this {
    const w = right - left, h = top - bottom;
    const scale = far === Infinity ? 1 : far / (far - near);
    return this.set(2 * near / w, 0, (right + left) / w, 0,
      0, 2 * near / h, (top + bottom) / h, 0,
      0, 0, 1 - 2 * scale, -2 * near * scale,
      0, 0, -1, 0);
  }
}

// Private temporaries avoid per-bone allocation. Callback-bearing setters
// only publish their values after all inputs have been read.
const origin = new Vector3(), unitScale = new Vector3(1, 1, 1), reciprocal = new Vector3();
const rotation = new Matrix4(), rotor = new Quaternion();
const back = new Vector3(), right = new Vector3(), vertical = new Vector3();

export class Sphere {
  constructor(public center = new Vector3(), public radius = -1) { }
  copy(source: Sphere): this {
    this.center.copy(source.center);
    this.radius = source.radius;
    return this;
  }
  clone(): Sphere { return new Sphere(this.center.clone(), this.radius); }
  applyMatrix4(matrix: Matrix4): this {
    this.center.applyMatrix4(matrix);
    this.radius *= matrix.getMaxScaleOnAxis();
    return this;
  }
}
