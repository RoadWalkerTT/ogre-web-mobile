import { Matrix4, Vector3 } from "./math.js";
import { Group, type PerspectiveCamera } from "./scene.js";

export interface ParadeOptions {
  /** Horizontal gap and setback per place in world units. */
  spacing?: number;
  depth?: number;
  /** Model yaw in radians at the centre, relative to looking down +Z. */
  yaw?: number;
  /** Visible places either side of centre. */
  sides?: number;
  /** Time in seconds to bring a neighbouring place to centre. */
  duration?: number;
}

/**
 * A rotating display of grounded models, presented along the front arc of a ring.
 * Parent one -Z facing model under each slot. The ring controls the slots only,
 * leaving skeletons, materials and local animation under the caller's control.
 * The camera looks towards -Z. Positions are relative to the centre place.
 */
export class ParadeRing {
  readonly root = new Group();
  readonly slots: readonly Group[];
  private readonly depth: number;
  private readonly yaw: number;
  private sides: number;
  private readonly duration: number;
  private gap: number;
  private start = 0;
  private target = 0;
  private cursor = 0;
  private elapsed = 0;
  private travelTime = 0;
  private slope = 0;
  private turn = 0;
  private readonly inverse = new Matrix4();
  private readonly eye = new Vector3();
  private readonly ray = new Vector3();
  private readonly world = new Vector3();

  constructor(count: number, options: ParadeOptions = {}) {
    if (!Number.isSafeInteger(count) || count < 1 || count > 1024) throw new RangeError("Invalid parade size");
    this.depth = options.depth ?? 2.6;
    this.gap = options.spacing ?? 2.5;
    this.yaw = options.yaw ?? -0.78;
    this.sides = options.sides ?? Math.floor((count - 1) / 2);
    this.duration = options.duration ?? 0.42;
    if (![this.gap, this.depth, this.yaw, this.duration].every(Number.isFinite) ||
        this.gap <= 0 || this.depth < 0 || this.duration < 0 ||
        !Number.isSafeInteger(this.sides) || this.sides < 0 || this.sides > Math.floor(count / 2))
      throw new RangeError("Invalid parade dimensions");
    this.slots = Array.from({length:count}, () => new Group());
    this.root.add(...this.slots);
    this.layout();
  }

  get selected(): number { return this.wrap(this.target); }
  get moving(): boolean { return this.target !== this.cursor; }

  private wrap(n: number): number {
    const count = this.slots.length;
    return ((n % count) + count) % count;
  }

  /** Signed distance in places from the current centre, including during a turn. */
  offset(index: number): number {
    const half = this.slots.length / 2;
    return this.wrap(index - this.cursor + half) - half;
  }

  /** Follow the shortest arc, even when a previous transition is still running. */
  focus(index: number, immediate = false): void {
    if (!Number.isSafeInteger(index)) throw new RangeError("Invalid parade index");
    this.moveTo(Math.round(this.cursor + this.offset(this.wrap(index))), immediate, 0);
  }

  /** Move one place left (-1) or right (+1). Unlike focus(), consecutive steps
   * extend the unwrapped target, so a rapid full lap still animates in order. */
  step(direction: number, immediate = false): void {
    if (direction !== -1 && direction !== 1) throw new RangeError("Invalid parade direction");
    // Preserve the derivative of the current curve. Restarting at zero speed
    // on each input can leave the ring nearly stationary during a burst.
    let speed = 0;
    if (this.moving) {
      const t = this.elapsed / this.travelTime;
      speed = (this.target - this.start) / this.travelTime *
        (1 - t) * (6 * t + this.slope * (1 - 3 * t));
    }
    this.moveTo(this.target + (this.slots.length > 1 ? direction : 0), immediate, speed);
  }

  private moveTo(target: number, immediate: boolean, speed: number): void {
    this.turn = 0;
    this.start = this.cursor;
    this.target = target;
    this.elapsed = 0;
    const distance = target - this.start;
    this.travelTime = this.duration * Math.max(1, Math.sqrt(Math.abs(distance)));
    // Cubic Hermite interpolation with a stationary endpoint is monotonic
    // for a normalized starting slope in [0, 3], even when reversing.
    this.slope = distance && speed ? Math.min(3, Math.max(0, speed * this.travelTime / distance)) : 0;
    if (immediate || !this.duration) this.cursor = this.target;
    this.layout();
  }

  /** Rotate the centred model for inspection. No accumulated drift on other slots. */
  inspect(radians: number): void {
    if (!Number.isFinite(radians)) throw new RangeError("Invalid inspection angle");
    this.turn = radians;
    this.layout();
  }

  /** Reframe the same ring, for example when rotating a phone to portrait. */
  setLayout(gap: number, sides = this.sides): void {
    if (!Number.isFinite(gap) || gap <= 0) throw new RangeError("Invalid parade spacing");
    if (!Number.isSafeInteger(sides) || sides < 0 || sides > Math.floor(this.slots.length / 2))
      throw new RangeError("Invalid number of side slots");
    if (gap !== this.gap || sides !== this.sides) {
      this.sides = sides;
      this.gap = gap;
      this.layout();
    }
  }

  advance(seconds: number): void {
    if (!Number.isFinite(seconds) || seconds < 0) throw new RangeError("Invalid time step");
    if (!this.moving) return;
    this.elapsed += seconds;
    const t = Math.min(1, this.elapsed / this.travelTime);
    const progress = t*t*(3 - 2*t) + this.slope*t*(1 - t)*(1 - t);
    this.cursor = t === 1 ? this.target : this.start + (this.target - this.start) * progress;
    this.layout();
  }

  private layout(): void {
    for (let i = 0; i < this.slots.length; ++i) {
      const slot = this.slots[i]!;
      const d = this.offset(i), a = Math.abs(d);
      // Curve away from the camera, opening the spacing towards the far edges.
      slot.visible = a <= this.sides + 0.5;
      const f = Math.min(1, a);
      const blend = f*f*(3 - 2*f);
      // Send departing models past the edge of the view before wrapping.
      const outward = Math.max(0, a - this.sides);
      const spread = 1 + 0.19 * Math.max(0, a - 1) + 2.4 * outward * outward;
      slot.position.set(d * this.gap * spread, 0, -this.depth * a * f);
      slot.rotation.y = Math.PI + (1 - blend) * (this.yaw + this.turn) + blend * Math.sign(d) * 0.28;
    }
  }

  /** Project a slot-local point to normalized viewport coordinates, top-left origin.
   * Update the scene and camera world matrices before projection and picking. */
  project(index: number, local: Vector3, camera: PerspectiveCamera, out: Vector3): Vector3 {
    const slot = this.slots[index];
    if (!slot) throw new RangeError("Invalid parade slot");
    out.copy(local).applyMatrix4(slot.matrixWorld).project(camera);
    return out.set((1 + out.x) / 2, (1 - out.y) / 2, out.z);
  }

  /** Pick the nearest oriented model envelope, without reading skinned vertices
   * or stalling for a GPU pixel. Size is full width, height and length from the floor. */
  pick(u: number, v: number, camera: PerspectiveCamera, size: Vector3): number | null {
    if (!(u >= 0 && u <= 1 && v >= 0 && v <= 1)) return null;
    if (![size.x,size.y,size.z].every(n => n > 0 && Number.isFinite(n))) throw new RangeError("Invalid pick size");
    this.inverse.copy(camera.projectionMatrix).invert();
    this.world.set(2*u - 1, 1 - 2*v, -1).applyMatrix4(this.inverse).applyMatrix4(camera.matrixWorld);
    let best = Infinity, hit: number | null = null;
    for (let i = 0; i < this.slots.length; ++i) {
      const slot = this.slots[i]!;
      if (!slot.visible) continue;
      this.inverse.copy(slot.matrixWorld).invert();
      this.eye.setFromMatrixPosition(camera.matrixWorld).applyMatrix4(this.inverse);
      this.ray.copy(this.world).applyMatrix4(this.inverse).sub(this.eye);
      // Ray units are multiples of the distance to the near plane. Keeping the
      // ray unnormalised makes hit distances comparable across scaled slots.
      let enter = 1, exit = camera.far / camera.near;
      for (const axis of ["x", "y", "z"] as const) {
        const origin = this.eye[axis], step = this.ray[axis];
        const min = axis === "y" ? 0 : -size[axis]/2, max = min + size[axis];
        if (Math.abs(step) < 1e-12) {
          if (origin < min || origin > max) { exit = -1; break; }
        } else {
          const a = (min-origin)/step, b = (max-origin)/step;
          enter = Math.max(enter, Math.min(a,b));
          exit = Math.min(exit, Math.max(a,b));
        }
      }
      if (enter <= exit && enter < best) { best = enter; hit = i; }
    }
    return hit;
  }
}
