import { Quaternion } from "./math.js";
import { Spatial } from "./scene.js";

/** A track writes a local transform at an absolute time in seconds. The
 * scratch pose belongs to the controller and must not be retained. */
export type JointTrack = (seconds: number, pose: Pick<Spatial, "position" | "scale" | "rotation" | "quaternion">) => void;
export interface AnimationLayer {
  readonly name: string;
  readonly tracks: Readonly<Record<string, JointTrack>>;
  /** Override starts from the current local pose. Additive starts at identity. */
  readonly mode?: "override" | "additive";
  readonly weight?: number;
  /** Influence per joint, in [0, 1]. An explicit mask excludes unlisted joints. */
  readonly mask?: Readonly<Record<string, number>>;
}

interface Fade { start: number; end: number; from: number; to: number }
interface Layer {
  additive: boolean;
  tracks: { target: Spatial; sample: JointTrack; influence: number }[];
  weight: number;
  fades: Fade[];
}

function weight(value: number): number {
  if (!(value >= 0 && value <= 1)) throw new RangeError("Expected a weight in [0, 1]");
  return value;
}

function at(layer: Layer, seconds: number): number {
  for (let i = layer.fades.length - 1; i >= 0; i--) {
    const f = layer.fades[i]!;
    if (seconds < f.start) continue;
    if (seconds >= f.end) return f.to;
    const t = (seconds - f.start) / (f.end - f.start);
    return f.from + (f.to - f.from) * t*t*(3 - 2*t);
  }
  return layer.weight;
}

// Shortest arc, including equivalent antipodal rotations. Near zero the
// normalized linear limit avoids division by sin(0).
function blend(out: Quaternion, a: Quaternion, b: Quaternion, t: number): void {
  const dot = a.x*b.x + a.y*b.y + a.z*b.z + a.w*b.w;
  let u = 1 - t, v = t;
  if (Math.abs(dot) < 0.9995) {
    const angle = Math.acos(Math.abs(dot)), divisor = Math.sin(angle);
    u = Math.sin(u*angle) / divisor;
    v = Math.sin(v*angle) / divisor;
  }
  if (dot < 0) v = -v;
  out.set(a.x*u + b.x*v, a.y*u + b.y*v, a.z*u + b.z*v, a.w*u + b.w*v, false).normalize();
}

/** Ordered transform layers for procedural rigs. Captures the bound nodes'
 * local rest transforms once. Pure samplers produce identical results on
 * rewind, even after other systems have modified the same nodes. */
export class LayeredAnimationController {
  private readonly joints = new Map<string, Spatial>();
  private readonly rest = new Map<Spatial, Pick<Spatial, "position" | "scale" | "quaternion">>();
  private readonly layers = new Map<string, Layer>();
  private readonly pose = new Spatial();
  private readonly end = new Quaternion();
  private time = 0;

  constructor(bindings: Readonly<Record<string, Spatial>>) {
    for (const [name, node] of Object.entries(bindings)) {
      if (!name || this.rest.has(node)) throw new Error("Expected unique named joints");
      this.joints.set(name, node);
      this.rest.set(node, {
        position: node.position.clone(), scale: node.scale.clone(), quaternion: node.quaternion.clone(),
      });
    }
  }

  add(layer: AnimationLayer): this {
    if (!layer.name || this.layers.has(layer.name)) throw new Error("Expected a unique layer name");
    if (layer.mode !== undefined && layer.mode !== "additive" && layer.mode !== "override")
      throw new Error("Unknown animation blend mode");
    if (layer.mask) for (const [key, influence] of Object.entries(layer.mask)) {
      if (!this.joints.has(key)) throw new Error("Unknown joint in layer mask");
      weight(influence);
    }
    const tracks: Layer["tracks"] = [];
    for (const [name, sample] of Object.entries(layer.tracks)) {
      const target = this.joints.get(name);
      if (!target) throw new Error("Unknown joint in layer track");
      const influence = !layer.mask ? 1 : Object.hasOwn(layer.mask, name) ? layer.mask[name]! : 0;
      if (influence) tracks.push({ target, sample, influence });
    }
    this.layers.set(layer.name, { tracks, additive: layer.mode === "additive", weight: weight(layer.weight ?? 1), fades: [] });
    return this;
  }

  /** Schedule an eased weight change. Later fades may interrupt earlier
   * ones. Keep prior keys so sampling backwards is deterministic. */
  fadeTo(name: string, start: number, duration: number, to: number): this {
    const layer = this.layers.get(name);
    if (!layer) throw new Error("Unknown animation layer");
    if (!Number.isFinite(start) || duration < 0 || !Number.isFinite(start + duration) ||
        start < (layer.fades.at(-1)?.start ?? -Infinity)) throw new RangeError("Invalid fade interval");
    layer.fades.push({ start, end: start + duration, from: at(layer, start), to: weight(to) });
    return this;
  }

  advance(deltaSeconds: number): this { return this.seek(this.time + deltaSeconds); }

  seek(seconds: number): this {
    if (!Number.isFinite(seconds)) throw new RangeError("Invalid animation time");
    this.time = seconds;
    for (const [joint, rest] of this.rest) {
      joint.position.copy(rest.position);
      joint.quaternion.copy(rest.quaternion);
      joint.scale.copy(rest.scale);
    }
    const p = this.pose;
    for (const layer of this.layers.values()) {
      const amount = at(layer, seconds);
      if (amount === 0) continue;
      for (const { target, sample, influence } of layer.tracks) {
        const w = amount * influence;
        p.rotation.set(0, 0, 0, target.rotation.order, false);
        if (layer.additive) {
          p.position.set(0, 0, 0);
          p.scale.set(1, 1, 1);
          p.quaternion.identity();
        } else {
          p.position.copy(target.position);
          p.scale.copy(target.scale);
          p.quaternion.copy(target.quaternion);
        }
        sample(seconds, p);
        if (layer.additive) {
          p.position.add(target.position);
          p.scale.multiply(target.scale);
          this.end.multiplyQuaternions(target.quaternion, p.quaternion);
        } else this.end.copy(p.quaternion);
        target.position.lerp(p.position, w);
        target.scale.lerp(p.scale, w);
        blend(target.quaternion, target.quaternion, this.end, w);
      }
    }
    return this;
  }
}
