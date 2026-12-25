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

  constructor(private readonly queue: SubmissionQueue, readonly capacity = 2) {
    if (!Number.isSafeInteger(capacity) || capacity <= 0) throw new RangeError("Invalid frame capacity");
  }

  /** Call after surface configuration, on WebGPU only. Recreate on device replacement. */
  static forCanvas(canvas: HTMLCanvasElement | OffscreenCanvas, capacity = 2): FramePacer | undefined {
    const surface = (canvas as unknown as { getContext(kind: string): Surface | null }).getContext("webgpu");
    const queue = surface?.getConfiguration?.()?.device?.queue;
    return typeof queue?.onSubmittedWorkDone === "function" ? new FramePacer(queue, capacity) : undefined;
  }

  get inFlight(): number { return this.pending.length; }

  submitted(): void {
    const complete = () => {
      // Device loss can also reject a fence. Release the slot in both cases
      // so that resource recovery and error reporting can still run.
      const i = this.pending.indexOf(fence);
      if (i !== -1) this.pending.splice(i, 1);
    };
    const fence = this.queue.onSubmittedWorkDone().then(complete, complete);
    this.pending.push(fence);
  }

  /** A tighter per-request limit can reduce latency in interactive views.
   * Keep the same queue so in-flight submissions still count across a switch. */
  requestFrame(callback: FrameRequestCallback, limit = this.capacity): void {
    if (!Number.isSafeInteger(limit) || limit < 1 || limit > this.capacity)
      throw new RangeError("Invalid frame limit");
    const oldest = this.pending[0];
    if (oldest && this.pending.length >= limit) {
      void oldest.then(() => this.requestFrame(callback, limit));
    } else {
      requestAnimationFrame(callback);
    }
  }

  /** Wait for everything submitted before this call, for teardown or timing. */
  async drain(): Promise<void> {
    await Promise.all(this.pending);
  }
}
