import { strict as assert } from "node:assert";
import { describe, it } from "node:test";
import { DampedSpring, TwoBoneIK } from "./kinematics.js";
import { Vector3 } from "./math.js";

const close = (a: number, b: number, tolerance = 1e-10) => assert.ok(Math.abs(a - b) < tolerance, a + " vs " + b);

describe("TwoBoneIK", () => {
  it("preserves both lengths and folds towards the pole on either side", () => {
    const root = new Vector3(1, 1, 1), end = new Vector3(4, 5, 1), ik = new TwoBoneIK();
    for (const side of [-1, 1]) {
      assert.equal(ik.solve(root, end, new Vector3(1, 1, 1 + side), 3, 4), true);
      close(ik.joint.distanceTo(root), 3);
      close(ik.joint.distanceTo(end), 4);
      close(ik.end.distanceTo(end), 0);
      assert.ok((ik.joint.z - 1)*side > 0);
    }
  });

  it("clamps short and long reaches and resolves collinear and coincident constraints", () => {
    const root = new Vector3(), ik = new TwoBoneIK();
    for (const x of [0, 0.5, 2, 3, 5, 12]) {
      const end = new Vector3(x, 0, 0);
      assert.equal(ik.solve(root, end, end, 1, 4), x >= 3 && x <= 5);
      close(ik.joint.length(), 1);
      close(ik.joint.distanceTo(ik.end), 4);
      close(ik.end.x, Math.max(3, Math.min(5, x)));
    }
    assert.ok(ik.solve(root, root, root, 2, 2));
    close(ik.joint.length(), 2);
    close(ik.end.length(), 0);
    assert.throws(() => ik.solve(root, root, root, 0, 1));
  });
});

describe("DampedSpring", () => {
  it("has equivalent one-step and sub-stepped solutions for a constant target", () => {
    for (const damping of [0, 0.4, 1, 2, 20]) {
      const direct = new DampedSpring(3, damping), split = new DampedSpring(3, damping);
      direct.step(0.1, 2);
      for (let i = 0; i < 20; i++) split.step(0.005, 2);
      close(split.value, direct.value);
      close(split.velocity, direct.velocity);
      if (damping) close(direct.step(100, 2), 2);
    }
  });

  it("bakes a periodic, seekable lagging response without changing live state", () => {
    const spring = new DampedSpring(2, 0.7);
    spring.step(0.1, 0.5);
    const original = spring.value;
    let count = 0;
    const track = spring.cycle(1, 120, t => { count++; return Math.sin(t*2*Math.PI); });
    assert.ok(track(0) < -0.3);
    close(track(-0.125), track(3.875));
    close(track(1e-8), track(-1e-8), 1e-6);
    close(spring.value, original);
    assert.equal(count, 120);
    close(spring.cycle(1, 60, () => 4)(0.598), 4);
  });

  it("rejects nonphysical inputs and singular loops", () => {
    const spring = new DampedSpring(1, 0);
    assert.throws(() => new DampedSpring(-2));
    assert.throws(() => spring.step(-0.1, 1));
    assert.throws(() => spring.cycle(0, 1, () => 1));
    assert.throws(() => spring.cycle(1, 30, () => 1));
  });
});
