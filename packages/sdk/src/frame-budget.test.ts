import assert from "node:assert/strict";
import { it } from "node:test";
import { FrameBudget } from "./frame-budget.js";

it("runs the newest update once and leaves required work outside the budget", () => {
  let now = 10;
  const tasks: string[] = [];
  const q = new FrameBudget(() => now);
  q.beginFrame();
  q.enqueue("a", () => tasks.push("old"));
  q.enqueue("b", () => tasks.push("b"));
  now += 14;
  assert.equal(q.finishFrame(), false);
  q.enqueue("a", () => tasks.push("new"));
  q.beginFrame();
  assert.equal(q.finishFrame(), true);
  assert.equal(q.finishFrame(), false);
  assert.deepEqual(tasks, ["new"]);
  assert.equal(q.stats.deferred, 1);
  q.beginFrame();
  assert(q.cancel("b"));
  assert.equal(q.finishFrame(), false);
  q.enqueue("x", () => assert.fail("stale job"));
  q.reset();
  assert.equal(q.stats.pending, 0);
  assert.throws(() => q.beginFrame(NaN));
});

it("adapts to 120 Hz and makes progress under sustained pressure without recursion", () => {
  let now = 0;
  const q = new FrameBudget(() => now);
  for (let i = 0; i < 20; i++) {
    q.beginFrame(now += 1000 / 120);
    q.finishFrame();
  }
  assert(q.stats.intervalMs < 9);
  now += 5000;
  for (let i = 0; i < 4; i++) {
    q.beginFrame(now);
    q.enqueue("panel", () => q.enqueue("nested", () => assert.fail()));
    now += 10;
    assert.equal(q.finishFrame(), i === 3);
  }
  assert.equal(q.stats.completed, 1);
  assert.equal(q.stats.pending, 1);
});

it("filters an isolated missed tick but follows a sustained refresh change", () => {
  let now = 0;
  const budget = new FrameBudget(() => now);
  function tick(hz: number) {
    budget.beginFrame(now += 1000 / hz);
    budget.finishFrame();
  }
  for (let i = 0; i < 20; i++) tick(120);
  const stable = budget.stats.intervalMs;
  tick(60);
  assert.equal(budget.stats.intervalMs, stable);
  for (let i = 0; i < 40; i++) tick(60);
  assert(budget.stats.intervalMs > 16);
});
