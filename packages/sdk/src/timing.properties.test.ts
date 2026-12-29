import assert from "node:assert/strict";
import { it } from "node:test";
import { fc, propertyOptions } from "./property.test.helpers.js";
import { FrameBudget } from "./frame-budget.js";
import { FrameProfiler } from "./frame-profiler.js";

it("property: wrapped history preserves complete intervals while excluding interruptions from session totals", () => {
  const time = fc.oneof(fc.constantFrom(0, 1, 25, 26, 50, 51), fc.nat(100));
  fc.assert(fc.property(fc.constantFrom(1, 8, 19, 20, 21, 99, 100, 101, 128),
    fc.array(fc.tuple(time, time, time, fc.boolean()), { minLength: 220, maxLength: 260 }),
    (capacity, sequence) => {
      const trace = new FrameProfiler(capacity);
      const intervals: number[] = [];
      let clock = 0;
      trace.beginFrame(clock);
      for (const [first, second, outside, interrupt] of sequence) {
        trace.mark("submit", clock += first);
        trace.mark("submit", clock += second);
        if (interrupt) {
          trace.interrupt();
          clock += 60_000;
        } else intervals.push(first + second + outside);
        trace.beginFrame(clock += outside);
      }
      const report = trace.snapshot();
      const retained = intervals.slice(-capacity);
      assert.equal(report.total, intervals.length);
      assert.equal(report.elapsedMs, intervals.reduce((a, b) => a + b, 0));
      assert.equal(report.over25, intervals.filter(t => t > 25).length);
      assert.equal(report.over50, intervals.filter(t => t > 50).length);
      assert.equal(report.peakMs, Math.max(0, ...intervals));
      assert.deepEqual(report.frames.map(row => row.interval), retained);
      assert.deepEqual(report.frames.map(row => row.submit + row.outside), retained);
      retained.sort((a, b) => b - a);
      assert.equal(report.p95, retained[Math.floor(retained.length / 20)] ?? null);
      assert.equal(report.p99, retained[Math.floor(retained.length / 100)] ?? null);
    }), propertyOptions);
});

it("property: repeated refreshes coalesce without starving the oldest job or reviving a cancelled view", () => {
  const op = fc.record({ key: fc.nat(4), cancel: fc.boolean(), busy: fc.boolean(), reset: fc.nat(10) });
  fc.assert(fc.property(fc.array(op, { minLength: 5, maxLength: 60 }), actions => {
    let now = 0;
    const budget = new FrameBudget(() => now);
    const queue: { key: number, since: number, value: number }[] = [];
    const completed: number[] = [], expected: number[] = [];
    for (const [tick, action] of actions.entries()) {
      budget.beginFrame(now += 40);
      const at = queue.findIndex(job => job.key === action.key);
      const key = String(action.key);
      if (action.cancel) {
        assert.equal(budget.cancel(key), at >= 0);
        if (at >= 0) queue.splice(at, 1);
      } else {
        budget.enqueue(key, () => completed.push(tick));
        if (at >= 0) queue[at]!.value = tick;
        else queue.push({ key: action.key, since: tick, value: tick });
      }
      if (!action.reset) {
        budget.reset();
        queue.length = 0;
      }
      if (action.busy) now += 30;
      if (queue.length && (!action.busy || tick - queue[0]!.since >= 3)) expected.push(queue.shift()!.value);
      budget.finishFrame();
      assert.equal(budget.finishFrame(), false);
      assert.deepEqual(completed, expected);
      assert.equal(budget.stats.pending, queue.length);
    }
  }), propertyOptions);
});
