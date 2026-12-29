/** A completion notification for the WebGPU queue driving a canvas. */
export interface SubmissionQueue {
  onSubmittedWorkDone(): Promise<void>;
}

type Surface = {
  getConfiguration?(): { device?: { queue?: SubmissionQueue } } | null;
};

/**
 * One producer per queue. Call submitted() once after each frame's final submit,
 * then requestFrame() once, even on ticks which did not draw. When the pipeline
 * is full we yield to the oldest GPU completion before requesting another tick.
 * No polling, presentation delay, dropped callbacks or fabricated timestamps.
 */
export class FramePacer {
  private readonly pending: Promise<void>[] = [];
  private outstanding = 0;
  private untracked = 0;

  /** For offline playback, group up to stride frames per GPU notification.
   * Interactive clients keep stride 1 for immediate completion accounting. */
  constructor(private readonly queue: SubmissionQueue, readonly capacity = 2, readonly stride = 1) {
    if (!Number.isSafeInteger(capacity) || capacity <= 0) throw new RangeError("Invalid frame capacity");
    if (!Number.isSafeInteger(stride) || stride < 1 || stride > capacity) throw new RangeError("Invalid frame stride");
  }

  /** Call after surface configuration, on WebGPU only. Recreate on device replacement. */
  static forCanvas(canvas: HTMLCanvasElement | OffscreenCanvas, capacity = 2, stride = 1): FramePacer | undefined {
    const surface = (canvas as unknown as { getContext(kind: string): Surface | null }).getContext("webgpu");
    const queue = surface?.getConfiguration?.()?.device?.queue;
    return typeof queue?.onSubmittedWorkDone === "function" ? new FramePacer(queue, capacity, stride) : undefined;
  }

  /** Conservative count, including a partial group until it is fenced. */
  get inFlight(): number { return this.outstanding; }

  submitted(): void {
    this.outstanding++;
    if (++this.untracked === this.stride) this.flush();
  }

  private flush(): void {
    if (!this.untracked) return;
    const count = this.untracked;
    const complete = () => {
      // Device loss can also reject a fence. Release the slot in both cases
      // so that resource recovery and error reporting can still run.
      const i = this.pending.indexOf(fence);
      if (i !== -1) {
        this.pending.splice(i, 1);
        this.outstanding -= count;
      }
    };
    const fence = this.queue.onSubmittedWorkDone().then(complete, complete);
    this.untracked = 0;
    this.pending.push(fence);
  }

  /** A tighter per-request limit can reduce latency in interactive views.
   * Keep the same queue so in-flight submissions still count across a switch. */
  requestFrame(callback: FrameRequestCallback, limit = this.capacity): void {
    if (!Number.isSafeInteger(limit) || limit < 1 || limit > this.capacity)
      throw new RangeError("Invalid frame limit");
    if (this.outstanding >= limit) {
      // The caller may tighten its budget mid-group. Make sure there is
      // always a real completion to wait on, even below the normal stride.
      if (!this.pending.length) this.flush();
      const oldest = this.pending[0]!;
      void oldest.then(() => this.requestFrame(callback, limit));
    } else {
      requestAnimationFrame(callback);
    }
  }

  /** Wait for everything submitted before this call, for teardown or timing. */
  async drain(): Promise<void> {
    this.flush();
    await Promise.all(this.pending);
  }
}
