import { strict as assert } from "node:assert";
import { describe, it } from "node:test";
import { ParadeRing } from "./parade-ring.js";
import { Group, PerspectiveCamera } from "./scene.js";
import { Vector3 } from "./math.js";

describe("ParadeRing", () => {
  it("grounds five of six models and leaves their rigs untouched", () => {
    const ring = new ParadeRing(6);
    const model = new Group();
    model.position.y = 1;
    ring.slots[0]!.add(model);
    assert.equal(ring.slots.filter(s => s.visible).length, 5);
    assert.equal(ring.slots[3]!.visible, false);
    assert.ok(ring.slots[1]!.position.z < 0);
    assert.ok(ring.slots[5]!.position.x < 0);
    const angle = ring.slots[0]!.rotation.y;
    ring.inspect(1.75);
    assert.equal(ring.slots[0]!.rotation.y, angle + 1.75);
    ring.focus(3,true);
    assert.equal(ring.slots[3]!.rotation.y, angle);
    assert.ok(ring.slots.every(s => s.position.y === 0));
    assert.equal(model.position.y, 1);
    assert.equal(model.parent, ring.slots[0]);
  });

  it("wraps by one place and interpolates continuously when retargeted", () => {
    const ring = new ParadeRing(6,{duration:1});
    ring.focus(-1);
    assert.equal(ring.selected, 5);
    ring.advance(0.5);
    assert.equal(ring.offset(5), -0.5);
    const mid = ring.slots[5]!.position.clone();
    ring.focus(7);
    assert.equal(mid.distanceTo(ring.slots[5]!.position), 0);
    ring.advance(2);
    assert.equal(ring.offset(1), 0);
    assert.equal(ring.moving, false);
    ring.focus(4,true);
    assert.equal(ring.offset(4), 0);
    ring.setLayout(1.8,1);
    assert.equal(ring.slots.filter(s=>s.visible).length, 3);
    assert.equal(ring.slots[5]!.position.x, 1.8);
  });

  it("travels a full lap in press order even when all six steps precede the first frame", () => {
    for (const direction of [-1, 1]) {
      const ring = new ParadeRing(6);
      ring.focus(4, true);
      for (let i = 1; i <= 6; ++i) {
        ring.step(direction);
        assert.equal(ring.selected, (4 + direction * i + 6) % 6);
      }
      assert.ok(ring.moving);
      let travel = 0;
      for (let frame = 0; frame < 120 && ring.moving; ++frame) {
        const before = ring.offset(4);
        ring.advance(1 / 60);
        // Unwrap this frame's small displacement across the +/-3 boundary.
        const delta = ((before - ring.offset(4) + 9) % 6 - 3) * direction;
        assert.ok(delta > 0 && delta < 1);
        travel += delta;
      }
      assert.ok(Math.abs(travel - 6) < 1e-9);
      assert.equal(ring.moving, false);
      assert.equal(ring.offset(4), 0);
    }
  });

  it("keeps speed through repeated steps and abandons queued laps on direct selection", () => {
    const ring = new ParadeRing(6, {duration:1});
    const dt = 1e-5;
    ring.step(1);
    ring.advance(.5 - dt);
    const before = ring.offset(0);
    ring.advance(dt);
    const middle = ring.offset(0);
    ring.step(1);
    assert.equal(ring.offset(0), middle);
    ring.advance(dt);
    const after = ring.offset(0);
    assert.ok(Math.abs((before - middle) / dt - 1.5) < .001);
    assert.ok(Math.abs((middle - after) / dt - 1.5) < .001);
    for (let i = 0; i < 10; ++i) {
      ring.step(1);
      ring.advance(.01);
    }
    assert.ok(ring.offset(0) < -.64);
    const start = ring.offset(0);
    ring.focus(5);
    assert.equal(ring.offset(0), start);
    ring.advance(.2);
    assert.ok(ring.offset(0) > start);
    ring.advance(2);
    assert.equal(ring.offset(5), 0);
    assert.equal(ring.moving, false);
  });

  it("reverses without overshoot and supports instant steps", () => {
    const ring = new ParadeRing(6, {duration:1});
    ring.step(1);
    ring.advance(.5);
    ring.step(-1);
    ring.advance(.1);
    assert.ok(ring.offset(0) > -.5 && ring.offset(0) < 0);
    ring.step(-1, true);
    assert.equal(ring.selected, 5);
    assert.equal(ring.offset(5), 0);
    assert.equal(ring.moving, false);
    const instant = new ParadeRing(6, {duration:0});
    instant.step(-1);
    assert.equal(instant.offset(5), 0);
    assert.equal(instant.moving, false);
    const single = new ParadeRing(1);
    single.step(1);
    assert.equal(single.moving, false);
    for (const direction of [0, 2, .5, NaN]) assert.throws(() => ring.step(direction), RangeError);
  });

  it("picks projected points with a shifted lens, rotated parent and scaled models", () => {
    const camera = new PerspectiveCamera(48,1.5,.1,45);
    camera.position.set(0,1.35,8.5);
    camera.lookAt(0,1,0);
    camera.setViewOffset(900,600,32,-30,900,600);
    camera.updateProjectionMatrix();
    camera.updateMatrixWorld();
    const ring = new ParadeRing(6);
    ring.root.position.x = .37;
    ring.root.rotation.y = .14;
    ring.slots[1]!.scale.setScalar(.72);
    ring.root.updateMatrixWorld();
    const size = new Vector3(.82,2.18,2.84);
    for (const i of [0,1,2,4,5]) {
      const p = ring.project(i,new Vector3(0,1.1,0),camera,new Vector3());
      assert.equal(ring.pick(p.x,p.y,camera,size),i);
    }
    assert.equal(ring.pick(.5,.01,camera,size),null);
    assert.equal(ring.pick(-1,.5,camera,size),null);
  });

  it("validates configuration, handles a single model and instant changes", () => {
    assert.throws(()=>new ParadeRing(0),RangeError);
    assert.throws(()=>new ParadeRing(4,{depth:NaN}),RangeError);
    const ring = new ParadeRing(1,{duration:0});
    ring.focus(-19);
    assert.equal(ring.selected,0);
    assert.equal(ring.slots[0]!.visible,true);
    assert.throws(()=>ring.advance(-1),RangeError);
    assert.throws(()=>ring.setLayout(0),RangeError);
    assert.throws(()=>ring.focus(.5),RangeError);
    assert.throws(()=>ring.inspect(Infinity),RangeError);
  });
});
