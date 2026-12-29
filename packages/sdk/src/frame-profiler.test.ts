import assert from "node:assert/strict";
import { it } from "node:test";
import { FrameProfiler } from "./frame-profiler.js";
import { FrameBudget } from "./frame-budget.js";

it("attributes callback delays to the preceding frame and keeps a bounded window", () => {
  const trace = new FrameProfiler(2);
  trace.beginFrame(0);
  trace.mark("save", 40);
  trace.beginFrame(70);
  trace.mark("prepare", 72);
  trace.mark("submit", 75);
  trace.mark("prepare", 78);
  trace.beginFrame(96);
  trace.beginFrame(112);
  const r = trace.snapshot();
  assert.deepEqual([r.total,r.elapsedMs,r.over25,r.over50,r.peakMs,r.p99],[3,112,2,1,70,26]);
  assert.deepEqual(r.frames.map(f=>[f.frame,f.prepare,f.submit,f.outside]),[[2,5,3,18],[3,0,0,16]]);
  assert.throws(()=>trace.beginFrame(0));
  assert.throws(()=>trace.mark("save",NaN));
  for (const n of [0,0.5,65537,Infinity]) assert.throws(()=>new FrameProfiler(n));
});

it("tracks deferred work and drops partial frames across pauses", () => {
  let now = 100;
  const budget = new FrameBudget(()=>now);
  assert.equal(budget.profiler,undefined);
  const profile = budget.startProfiling();
  budget.beginFrame();
  profile.mark("hud",now+=2);
  budget.enqueue("panel",()=>{now+=5;});
  budget.finishFrame();
  budget.beginFrame(now+=10);
  budget.reset();
  budget.beginFrame(now+=30000);
  budget.beginFrame(now+=25);
  budget.stopProfiling();
  budget.beginFrame(now+=30000);
  const r = profile.snapshot();
  assert.deepEqual([r.total,r.over25,r.frames[0]?.deferred,r.frames[0]?.outside],[2,0,5,10]);
});
