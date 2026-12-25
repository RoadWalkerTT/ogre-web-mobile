import { MathUtils, Vector3 } from "./math.js";

/** Two rigid segments in a common coordinate space. The pole is a point
 * towards which the elbow or knee bends. Results are reused on each call. */
export class TwoBoneIK {
  readonly joint = new Vector3();
  readonly end = new Vector3();
  private readonly axis = new Vector3();
  private readonly bend = new Vector3();

  /** Returns true when the target was reachable without stretching. */
  solve(root: Vector3, target: Vector3, pole: Vector3, upper: number, lower: number): boolean {
    const axis = this.axis.subVectors(target, root), bend = this.bend.subVectors(pole, root);
    const distance = axis.length();
    if (!(upper > 0 && lower > 0) || !Number.isFinite(upper + lower + distance + bend.lengthSq()))
      throw new RangeError("Invalid IK chain or target");
    const span = MathUtils.clamp(distance, Math.abs(upper - lower), upper + lower);
    if (distance > 0) axis.divideScalar(distance);
    else axis.set(1, 0, 0);
    if (span === 0) {
      // Coincident endpoints and equal lengths. Fold towards the pole.
      if (!bend.lengthSq()) bend.set(0, 1, 0);
      this.joint.copy(root).addScaledVector(bend.normalize(), upper);
    } else {
      bend.addScaledVector(axis, -bend.dot(axis));
      if (bend.lengthSq() < 1e-20) {
        // A collinear pole has no preferred plane. Pick a stable perpendicular.
        if (Math.abs(axis.x) > Math.abs(axis.z)) bend.set(-axis.y, axis.x, 0);
        else bend.set(0, -axis.z, axis.y);
      }
      const along = MathUtils.clamp((span*span + upper*upper - lower*lower) / (2*span), -upper, upper);
      const height = Math.sqrt(Math.max(0, upper*upper - along*along));
      this.joint.copy(root).addScaledVector(axis, along).addScaledVector(bend.normalize(), height);
    }
    this.end.copy(root).addScaledVector(axis, span);
    return span === distance;
  }
}

/** Exact scalar damped oscillator with a piecewise constant target. Use one
 * per animated coordinate, in any consistent distance or angular units. */
export class DampedSpring {
  value = 0;
  velocity = 0;
  private readonly omega: number;

  constructor(frequencyHz: number, readonly dampingRatio = 0.8) {
    this.omega = 2 * Math.PI * frequencyHz;
    if (!(frequencyHz > 0 && dampingRatio >= 0) || !Number.isFinite(this.omega + dampingRatio))
      throw new RangeError("Invalid spring parameters");
  }

  step(seconds: number, target: number): number {
    if (!Number.isFinite(seconds) || seconds < 0 || !Number.isFinite(target))
      throw new RangeError("Invalid spring sample");
    if (!seconds) return this.value;
    const w = this.omega, a = w * this.dampingRatio;
    let c: number, s: number;
    if (a > w) {
      // The two decaying exponentials avoid overflow in cosh for long steps.
      const b = Math.sqrt((a-w)*(a+w));
      const slow = Math.exp(-w*w/(a+b)*seconds), fast = Math.exp(-(a+b)*seconds);
      c = (slow + fast) / 2;
      s = (slow - fast) / (2*b);
    } else {
      const b = Math.sqrt((w-a)*(w+a)), decay = Math.exp(-a*seconds);
      c = decay * Math.cos(b*seconds);
      s = decay * (b ? Math.sin(b*seconds) / b : seconds);
    }
    const x = this.value - target, v = this.velocity;
    this.value = target + x*c + (v + a*x)*s;
    this.velocity = v*c - (w*w*x + a*v)*s;
    return this.value;
  }

  /** Bake a looping target into a seekable secondary track. Solve the
   * periodic boundary condition on both position and velocity, independent
   * of the live spring state. Samples are evaluated once at bin centres. */
  cycle(period: number, samples: number, target: (seconds: number) => number): (seconds: number) => number {
    if (!(period > 0) || !Number.isFinite(period) || !Number.isSafeInteger(samples) || samples < 2 || samples > 1_000_000)
      throw new RangeError("Invalid spring cycle");
    const spring = new DampedSpring(this.omega / (2*Math.PI), this.dampingRatio);
    const dt = period/samples;
    const input = Float64Array.from({ length: samples }, (_, i) => target((i + 0.5)*dt));
    // One period maps the initial state u to F*u+b. Find (I-F)^-1*b.
    spring.value = 1;
    const a = 1 - spring.step(period, 0), c = -spring.velocity;
    spring.value = 0;
    spring.velocity = 1;
    const b = -spring.step(period, 0), d = 1 - spring.velocity;
    const determinant = a*d - b*c;
    if (Math.abs(determinant) < 1e-12) throw new RangeError("Spring cycle has no unique steady state");
    spring.value = spring.velocity = 0;
    for (const v of input) spring.step(dt, v);
    const x = spring.value, y = spring.velocity;
    spring.value = (d*x - b*y) / determinant;
    spring.velocity = (a*y - c*x) / determinant;
    const values = new Float64Array(samples), slopes = new Float64Array(samples);
    for (let i = 0; i < samples; i++) {
      values[i] = spring.value;
      slopes[i] = spring.velocity*dt;
      spring.step(dt, input[i]!);
    }
    return (seconds: number) => {
      if (!Number.isFinite(seconds)) throw new RangeError("Invalid sample time");
      const index = (seconds % period)/dt, base = Math.floor(index), t = index - base;
      const i = (base + samples) % samples, j = (i + 1) % samples;
      const delta = values[j]! - values[i]!;
      return values[i]! + t*(slopes[i]! + t*(3*delta - 2*slopes[i]! - slopes[j]! +
        t*(slopes[i]! + slopes[j]! - 2*delta)));
    };
  }
}
