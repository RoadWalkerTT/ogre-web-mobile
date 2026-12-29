// CPU-only microbenchmark. Supply two compiled SDK dist directories.
// Run outside the browser FPS measurements, with no other build in progress.
import assert from "node:assert/strict";
import { resolve } from "node:path";
import { pathToFileURL } from "node:url";
import { performance } from "node:perf_hooks";

const dirs = process.argv.slice(2);
if (dirs.length !== 2) throw Error("Expected previous and current SDK dist directories");

async function fixture(dir) {
  const { Group } = await import(pathToFileURL(resolve(dir, "procedural/scene.js")));
  const root = new Group();
  for (let i = 0; i < 128; i++) {
    const parent = new Group();
    root.add(parent);
    for (let j = 0; j < 32; j++) parent.add(new Group());
  }
  let visits = 0, sum = 0;
  function visit(node) {
    visits++;
    sum += node.worldVersion;
  }
  function block() {
    const start = performance.now();
    for (let frame = 0; frame < 60; frame++) {
      root.updateMatrixWorld();
      root.traverseVisible(visit);
    }
    return (performance.now() - start) / 60;
  }
  block();
  return { block, times: [], checksum: () => ({ visits, sum }) };
}

const samples = await Promise.all(dirs.map(fixture));
for (let i = 0; i < 10; i++) {
  for (const run of i % 2 ? [...samples].reverse() : samples) run.times.push(run.block());
}
assert.deepEqual(samples[0].checksum(), samples[1].checksum());
assert.equal(samples[1].checksum().visits, 4225 * 60 * 11);
function median(times) {
  const sorted = [...times].sort((a, b) => a - b);
  return (sorted[4] + sorted[5]) * 0.5;
}
const [previousMs, currentMs] = samples.map(s => median(s.times));
console.log(JSON.stringify({
  nodes: 4225, framesPerBlock: 60, measuredBlocks: 10,
  previousMs, currentMs, speedup: previousMs / currentMs, samples: samples.map(s => s.times),
}, null, 2));
