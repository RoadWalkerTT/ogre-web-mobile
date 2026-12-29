import { FrameProfiler } from "./frame-profiler.js";

/**
 * Budget small, independent refresh jobs around a host's required update
 * and render. Never queues simulation, input, or a frame submission.
 * beginFrame takes the performance.now() value at callback entry, not a
 * compositor timestamp from another time origin.
 */
export class FrameBudget {
  private queue = new Map<string, { run: () => void; since: number }>();
  private frame = 0;
  private last = -1;
  private period = 1000 / 60;
  private deadline = 0;
  private slowIntervals = 0;
  private open = false;
  private missed = 0;
  private completed = 0;

  constructor(private readonly clock: () => number = () => performance.now()) {}

  private activeProfile: FrameProfiler | undefined;
  get profiler(): FrameProfiler | undefined { return this.activeProfile; }

  startProfiling(capacity = 8192): FrameProfiler {
    return this.activeProfile = new FrameProfiler(capacity, this.clock);
  }

  stopProfiling(): void {
    this.activeProfile?.interrupt();
    this.activeProfile = undefined;
  }

  beginFrame(now = this.clock()): void {
    if (!Number.isFinite(now)) throw new RangeError("Invalid frame time");
    this.activeProfile?.beginFrame(now);
    const dt = now - this.last;
    // Do not let a long task or tab suspension inflate next frame's budget.
    if (this.last >= 0 && dt >= 4 && dt <= 34) {
      // Accept persistent rate changes (e.g. a 120 Hz display dropping to
      // 60 Hz), while rejecting a single missed refresh.
      this.slowIntervals = dt >= this.period * 1.6 ? this.slowIntervals + 1 : 0;
      if (this.slowIntervals === 0 || this.slowIntervals >= 4) {
        this.period += (dt - this.period) * (dt < this.period ? 0.35 : 0.08);
      }
    } else {
      this.slowIntervals = 0;
    }
    this.last = now;
    this.frame++;
    this.open = true;
    this.deadline = now + this.period * 0.72;
  }

  /** Coalesce repeated changes without postponing the oldest one's deadline. */
  enqueue(key: string, run: () => void): void {
    const previous = this.queue.get(key);
    if (previous) previous.run = run;
    else this.queue.set(key, { run, since: this.frame });
  }

  cancel(key: string): boolean { return this.queue.delete(key); }

  /** Run at most one refresh. If continuously busy, allow one after three ticks. */
  finishFrame(): boolean {
    if (!this.open) return false;
    this.open = false;
    if (!this.queue.size) return false;
    const [key, job] = this.queue.entries().next().value!;
    if (this.clock() >= this.deadline && this.frame - job.since < 3) {
      this.missed++;
      return false;
    }
    this.queue.delete(key);
    this.completed++;
    job.run();
    this.activeProfile?.mark("deferred");
    return true;
  }

  get stats(): { pending: number; completed: number; deferred: number; intervalMs: number } {
    return { pending: this.queue.size, completed: this.completed, deferred: this.missed, intervalMs: this.period };
  }

  /** Drop closures referring to the old view on loss, stop or disposal. */
  reset(): void {
    this.activeProfile?.interrupt();
    this.queue.clear();
    this.slowIntervals = 0;
    this.period = 1000 / 60;
    this.open = false;
    this.last = -1;
  }
}
