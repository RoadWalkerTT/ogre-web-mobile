import assert from "node:assert/strict";
import { it } from "node:test";
import { fc, propertyOptions } from "../property.test.helpers.js";
import { FramePacer } from "./frame-pacer.js";
import { Vector3 } from "./math.js";
import { ParadeRing } from "./parade-ring.js";
import { Group, PerspectiveCamera } from "./scene.js";

const direction = fc.constantFrom(-1, 1);
const sizes = fc.oneof(fc.constantFrom(6, 14), fc.integer({ min: 2, max: 32 }));

it("property: rapid arrow presses travel every requested place, including whole laps", () => {
  fc.assert(fc.property(sizes, direction, fc.integer({ min: 1, max: 3 }), fc.nat(31),
    (count, sign, laps, start) => {
      const ring = new ParadeRing(count, { duration: 1 });
      ring.focus(start, true);
      const origin = ring.selected;
      const steps = count * laps;
      for (let i = 1; i <= steps; i++) {
        ring.step(sign);
        assert.equal(ring.selected, (origin + sign * i + steps) % count);
        assert.equal(ring.offset(origin), 0);
      }
      // Accumulate actual motion of the original slot across wrap boundaries.
      let travel = 0;
      for (let i = 0; i < 720 && ring.moving; i++) {
        const before = ring.offset(origin);
        ring.advance(1 / 60);
        let delta = sign * (before - ring.offset(origin));
        if (delta < -count / 2) delta += count;
        assert.ok(delta > 0 && delta < 1);
        travel += delta;
      }
      assert.equal(ring.moving, false);
      assert.ok(Math.abs(travel - steps) < 1e-8);
      assert.equal(ring.offset(origin), 0);
    }), propertyOptions);
});

it("property: interrupted turns, direct picks and phone rotation keep the intended rig centred", () => {
  const action = fc.record({
    turn: fc.oneof(direction, direction, fc.integer({ min: -70, max: 70 })),
    wait: fc.constantFrom(0, 1, 20, 100, 600),
    portrait: fc.boolean(),
    instant: fc.boolean(),
  });
  fc.assert(fc.property(sizes, fc.array(action, { minLength: 2, maxLength: 36 }), (n, actions) => {
    const ring = new ParadeRing(n);
    const rigs = ring.slots.map((slot, i) => {
      const rig = new Group();
      rig.position.y = i + 1;
      slot.add(rig);
      return rig;
    });
    let selected = 0;
    for (const { turn, wait, portrait, instant } of actions) {
      const before = ring.offset(0);
      if (Math.abs(turn) === 1) {
        ring.step(turn, instant);
        selected += turn;
      } else {
        ring.focus(turn, instant);
        selected = turn;
      }
      selected = ((selected % n) + n) % n;
      ring.setLayout(portrait ? 1.5 : 2.5, portrait ? 1 : Math.min(2, Math.floor(n / 2)));
      assert.equal(ring.selected, selected);
      if (!instant) assert.equal(ring.offset(0), before);
      ring.advance(wait / 1000);
    }
    ring.advance(30);
    assert.equal(ring.moving, false);
    assert.equal(ring.offset(selected), 0);
    assert.ok(ring.slots[selected]!.visible);
    const camera = new PerspectiveCamera(48, 1, 0.1, 60);
    camera.position.set(0, 1, 9);
    camera.lookAt(0, 1, 0);
    camera.updateMatrixWorld();
    ring.root.updateMatrixWorld();
    assert.equal(ring.pick(0.5, 0.5, camera, new Vector3(0.7, 2, 1)), selected);
    for (const [i, slot] of ring.slots.entries()) {
      assert.equal(slot.position.y, 0);
      assert.equal(slot.position.x === 0, i === selected);
      assert.ok(rigs[i]!.parent === slot && rigs[i]!.position.y === i + 1);
    }
  }), propertyOptions);
});

it("property: grouped submissions, tighter limits and rejected fences never lose or duplicate a tick", async t => {
  const original = globalThis.requestAnimationFrame;
  t.after(() => {
    if (original) globalThis.requestAnimationFrame = original;
    else Reflect.deleteProperty(globalThis, "requestAnimationFrame");
  });
  const limits = fc.integer({ min: 1, max: 12 });
  const ticks = fc.array(fc.record({ limit: limits, draw: fc.boolean(), loss: fc.boolean() }),
    { minLength: 4, maxLength: 45 });
  await fc.assert(fc.asyncProperty(limits, limits, ticks, async (capacity, group, operations) => {
    const stride = Math.min(capacity, group);
    const frames: FrameRequestCallback[] = [];
    globalThis.requestAnimationFrame = cb => frames.push(cb);
    const fences: Array<(loss: boolean) => void> = [];
    let submitted = 0, covered = 0, completed = 0;
    const pacer = new FramePacer({
      onSubmittedWorkDone() {
        const end = submitted;
        assert.ok(end > covered && end - covered <= stride);
        covered = end;
        return new Promise<void>((resolve, reject) => fences.push(lost => {
          completed = end;
          if (lost) reject(new Error("test device lost"));
          else resolve();
        }));
      },
    }, capacity, stride);
    const settle = async (lost: boolean) => {
      const complete = fences.shift();
      assert.ok(complete, "blocked without a completion");
      complete(lost);
      await Promise.resolve();
      await Promise.resolve();
      assert.equal(pacer.inFlight, submitted - completed);
    };
    for (const [i, tick] of operations.entries()) {
      if (tick.draw) {
        submitted++;
        pacer.submitted();
      }
      assert.equal(pacer.inFlight, submitted - completed);
      assert.ok(pacer.inFlight <= capacity && submitted - covered < stride);
      const limit = Math.min(tick.limit, capacity);
      let stamp = -1;
      pacer.requestFrame(time => { stamp = time; }, limit);
      while (submitted - completed >= limit) {
        assert.equal(frames.length, 0);
        await settle(tick.loss);
      }
      assert.equal(stamp, -1);
      assert.equal(frames.length, 1);
      frames.shift()!(i);
      assert.equal(stamp, i);
    }
    const done = pacer.drain();
    assert.equal(covered, submitted);
    while (fences.length) await settle(false);
    await done;
    assert.equal(pacer.inFlight, 0);
    assert.equal(frames.length, 0);
  }), propertyOptions);
});
