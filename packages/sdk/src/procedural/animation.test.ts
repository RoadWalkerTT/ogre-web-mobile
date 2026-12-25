import { strict as assert } from "node:assert";
import { describe, it } from "node:test";
import { LayeredAnimationController } from "./animation.js";
import { Spatial } from "./scene.js";
import { Vector3 } from "./math.js";

describe("LayeredAnimationController", () => {
  it("combines weighted overrides, masked local rotations and multiplicative scale", () => {
    const head = new Spatial(), leg = new Spatial();
    head.position.x = 1;
    head.scale.setScalar(2);
    const rig = new LayeredAnimationController({ head, leg })
      .add({ name: "base", weight: 0.5, tracks: {
        head: (t, p) => { p.position.x = 3 + t; p.rotation.x = Math.PI; },
        leg: (_, p) => { p.position.y = -1; },
      }})
      .add({ name: "look", mode: "additive", mask: { head: 0.5 }, tracks: {
        head: (_, p) => { p.position.x = 4; p.rotation.y = Math.PI; p.scale.x = 2; },
        leg: () => assert.fail("A masked joint should not be evaluated"),
      }});
    rig.seek(2);
    assert.equal(head.position.x, 5);
    assert.equal(head.scale.x, 3);
    assert.equal(leg.position.y, -0.5);
    const direction = new Vector3(0, 0, 1).applyQuaternion(head.quaternion);
    assert.ok(direction.distanceTo(new Vector3(1, 0, 0)) < 1e-10);
    rig.seek(2);
    assert.equal(head.position.x, 5);
  });

  it("supports interrupted fades, negative time, rewind and replay after external writes", () => {
    const hand = new Spatial();
    const rig = new LayeredAnimationController({ hand })
      .add({ name: "reach", weight: 0, tracks: { hand: (t,p) => { p.position.y = t; } } })
      .fadeTo("reach", 0, 2, 1).fadeTo("reach", 1, 2, 0);
    rig.seek(1);
    assert.equal(hand.position.y, 0.5);
    rig.advance(1);
    assert.equal(hand.position.y, 0.5);
    rig.seek(4);
    assert.equal(hand.position.y, 0);
    hand.position.y = 100;
    rig.seek(0.5);
    assert.equal(hand.position.y, 0.078125);
    rig.seek(-2);
    assert.equal(hand.position.y, 0);
  });

  it("takes the short arc and retains untouched override channels", () => {
    const head = new Spatial();
    head.rotation.y = 0.75;
    const q = head.quaternion.clone();
    new LayeredAnimationController({ head })
      .add({ name: "invert", weight: 0.5, tracks: {
        head: (_, p) => { p.quaternion.set(-q.x, -q.y, -q.z, -q.w); }
      }})
      .add({ name: "move", tracks: { head: (_, p) => { p.position.z = 1; } } })
      .seek(0);
    assert.ok(Math.abs(head.rotation.y - 0.75) < 1e-12);
    assert.equal(head.position.z, 1);
  });

  it("rejects unknown joints, bad weights, duplicate names and invalid time", () => {
    const neck = new Spatial();
    const rig = new LayeredAnimationController({ neck });
    const layer = { name: "aim", tracks: { neck: () => {} } };
    assert.throws(() => rig.add({ ...layer, mask: { neck: -1 } }));
    assert.throws(() => rig.add({ ...layer, tracks: { head: () => {} } }));
    assert.throws(() => rig.add({ ...layer, weight: NaN }));
    rig.add(layer);
    assert.throws(() => rig.add(layer));
    assert.throws(() => rig.seek(Infinity));
    assert.throws(() => rig.fadeTo("aim", 0, -1, 0));
    assert.throws(() => rig.fadeTo("other", 0, 1, 0));
  });
});
