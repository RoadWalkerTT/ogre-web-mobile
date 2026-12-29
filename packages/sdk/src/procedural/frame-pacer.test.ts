import { strict as assert } from "node:assert";
import { it } from "node:test";
import { FramePacer } from "./frame-pacer.js";

it("waits only at capacity, then schedules exactly one real animation callback", async t => {
  const completions: Array<() => void> = [];
  const frames: FrameRequestCallback[] = [];
  const queue = { onSubmittedWorkDone: () => new Promise<void>(done => completions.push(done)) };
  const raf = globalThis.requestAnimationFrame;
  globalThis.requestAnimationFrame = callback => frames.push(callback);
  t.after(() => {
    if (raf) globalThis.requestAnimationFrame = raf;
    else Reflect.deleteProperty(globalThis, "requestAnimationFrame");
  });
  const pacer = new FramePacer(queue, 3);
  assert.throws(() => pacer.requestFrame(() => {}, 4), RangeError);
  assert.throws(() => pacer.requestFrame(() => {}, 0), RangeError);
  let stamp = 0;
  const tick = (time: number) => { stamp = time; };
  pacer.submitted();
  pacer.requestFrame(tick);
  frames.shift()!(9);
  assert.equal(stamp, 9);
  pacer.submitted();
  pacer.requestFrame(tick, 2);
  assert.equal(pacer.inFlight, 2);
  assert.equal(frames.length, 0);
  completions.shift()!();
  await new Promise<void>(done => setImmediate(done));
  assert.equal(pacer.inFlight, 1);
  assert.equal(frames.length, 1);
  frames.shift()!(23);
  assert.equal(stamp, 23);
  completions.shift()!();
  await pacer.drain();
  assert.equal(pacer.inFlight, 0);
});

it("supports unavailable surfaces, releases rejected fences and validates limits", async () => {
  const queue = { onSubmittedWorkDone: () => Promise.reject(new Error("lost")) };
  assert.throws(() => new FramePacer(queue, 0), RangeError);
  const canvas = (ctx: unknown) => ({ getContext: () => ctx }) as unknown as HTMLCanvasElement;
  assert.equal(FramePacer.forCanvas(canvas({})), undefined);
  assert.equal(FramePacer.forCanvas(canvas(null)), undefined);
  const pacer = FramePacer.forCanvas(canvas({ getConfiguration: () => ({ device: { queue } }) }))!;
  pacer.submitted();
  await pacer.drain();
  assert.equal(pacer.inFlight, 0);
});

it("groups completions without losing partial frames or crossing a tighter budget", async t => {
  const completions: Array<() => void> = [];
  const queue = { onSubmittedWorkDone: () => new Promise<void>(done => completions.push(done)) };
  const frames: FrameRequestCallback[] = [];
  const raf = globalThis.requestAnimationFrame;
  globalThis.requestAnimationFrame = callback => frames.push(callback);
  t.after(() => {
    if (raf) globalThis.requestAnimationFrame = raf;
    else Reflect.deleteProperty(globalThis, "requestAnimationFrame");
  });
  const tick = () => new Promise<void>(done => setImmediate(done));
  for (const invalid of [0, 1.5, 6, NaN]) assert.throws(() => new FramePacer(queue, 5, invalid), RangeError);
  const pacer = new FramePacer(queue, 5, 3);
  for (let i = 0; i < 5; i++) pacer.submitted();
  assert.equal(completions.length, 1);
  assert.equal(pacer.inFlight, 5);
  pacer.requestFrame(() => {}, 2);
  assert.equal(frames.length, 0);
  completions.shift()!();
  await tick();
  assert.equal(pacer.inFlight, 2);
  assert.equal(completions.length, 1);
  assert.equal(frames.length, 0);
  completions.shift()!();
  await tick();
  assert.equal(pacer.inFlight, 0);
  assert.equal(frames.length, 1);
  pacer.submitted();
  const drained = pacer.drain();
  pacer.submitted(); // Drain waits only for earlier submissions.
  assert.equal(completions.length, 1);
  completions.shift()!();
  await drained;
  assert.equal(pacer.inFlight, 1);
  const final = pacer.drain();
  completions.shift()!();
  await final;
  assert.equal(pacer.inFlight, 0);
});

it("releases grouped frames after device loss and avoids redundant empty fences", async () => {
  let calls = 0;
  const queue = { onSubmittedWorkDone() { calls++; return Promise.reject(new Error("lost")); } };
  const pacer = new FramePacer(queue, 12, 3);
  for (let i = 0; i < 10; i++) pacer.submitted();
  assert.equal(calls, 3);
  await pacer.drain();
  await pacer.drain();
  assert.equal(calls, 4);
  assert.equal(pacer.inFlight, 0);
});
