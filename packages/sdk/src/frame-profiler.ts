import type { GpuProfileDetails } from "./types.js";

/** @internal Decode the extension shared by both WASM renderers. */
export function gpuDetails(sample: Float64Array): GpuProfileDetails | undefined {
  if (sample.length !== 10) return undefined;
  return {
    mainMs: sample[5]!,
    visibilityMs: sample[6] === -1 ? null : sample[6]!,
    bloomMs: sample[7] === -1 ? null : sample[7]!,
    preSkinRecorded: sample[8] === 1,
    skippedFrames: sample[9]!,
  };
}

/** Host stages only. GPU completion is asynchronous and measured separately. */
const stages = ["simulation", "prepare", "submit", "overlay", "hud", "save", "deferred"] as const;
export type HostStage = typeof stages[number];
export type FrameSample = Record<HostStage, number> & {
  frame: number;
  interval: number;
  outside: number;
};
const width = stages.length + 2;

/**
 * Records adjacent callback starts and the work between them. The final
 * frame stays pending until the next callback. No storage or network I/O.
 * Long-run counters cover the whole session, percentiles the retained window.
 */
export class FrameProfiler {
  private readonly rows: Float64Array;
  private readonly work = new Float64Array(stages.length);
  private start = -1;
  private last = -1;
  private total = 0;
  private elapsed = 0;
  private over25 = 0;
  private over50 = 0;
  private peak = 0;

  constructor(readonly capacity = 8192, private readonly clock = () => performance.now()) {
    if (!Number.isInteger(capacity) || capacity < 1 || capacity > 65536) {
      throw new RangeError("Frame history capacity must be between 1 and 65536");
    }
    this.rows = new Float64Array(capacity * width);
  }

  beginFrame(now = this.clock()): void {
    if (!Number.isFinite(now) || now < 0 || now < this.last) throw new RangeError("Non-monotonic frame clock");
    if (this.start >= 0) {
      const interval = now - this.start;
      const offset = this.total % this.capacity * width;
      this.rows[offset] = interval;
      this.rows[offset+1] = now - this.last;
      this.rows.set(this.work, offset+2);
      this.total++;
      this.elapsed += interval;
      this.peak = Math.max(this.peak, interval);
      if (interval > 25) this.over25++;
      if (interval > 50) this.over50++;
    }
    this.start = this.last = now;
    this.work.fill(0);
  }

  /** Attribute time since the last boundary to the stage just completed. */
  mark(stage: HostStage, now = this.clock()): void {
    if (this.start < 0) return;
    const index = stages.indexOf(stage);
    if (index < 0 || !Number.isFinite(now) || now < this.last) throw new RangeError("Invalid stage or frame clock");
    this.work[index] = this.work[index]! + now - this.last;
    this.last = now;
  }

  /** Discard the incomplete sample on suspension without counting the pause. */
  interrupt(): void { this.start = this.last = -1; }

  snapshot() {
    const frames: FrameSample[] = [];
    for (let i = Math.max(0, this.total - this.capacity); i < this.total; i++) {
      const offset = i % this.capacity * width;
      const row = { frame: i+1, interval: this.rows[offset]!, outside: this.rows[offset+1]! } as FrameSample;
      for (let j=0; j<stages.length; j++) row[stages[j]!] = this.rows[offset+j+2]!;
      frames.push(row);
    }
    const sorted = frames.map(f=>f.interval).sort((a,b)=>a-b);
    const percentile = (q: number) => sorted[Math.ceil(sorted.length*q)-1] ?? null;
    return {
      total: this.total, elapsedMs: this.elapsed, over25: this.over25, over50: this.over50,
      peakMs: this.peak, p95: percentile(.95), p99: percentile(.99), frames,
    };
  }
}
