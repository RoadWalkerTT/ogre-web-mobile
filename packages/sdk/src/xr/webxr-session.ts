import type { OgreRoot } from "../engine.js";

export type WebXrSessionMode = "immersive-vr" | "immersive-ar" | "inline";

interface MinimalXrSystem {
  isSessionSupported(mode: WebXrSessionMode): Promise<boolean>;
  requestSession(mode: WebXrSessionMode): Promise<MinimalXrSession>;
}

interface MinimalXrSession {
  requestReferenceSpace(type: string): Promise<unknown>;
  requestAnimationFrame(cb: (time: number, frame: MinimalXrFrame) => void): number;
  addEventListener?(type: "end", listener: () => void): void;
  end(): Promise<void>;
}

interface MinimalXrFrame {
  getViewerPose(refSpace: unknown): {
    transform: {
      position: { x: number; y: number; z: number };
      orientation: { x: number; y: number; z: number; w: number };
    };
  } | null;
}

/**
 * WebXR viewport session bridge synchronizing XR viewer head pose to [`OgreRoot`].
 */
export class WebXrController {
  private readonly root: OgreRoot;
  private session: MinimalXrSession | null = null;
  private startup = 0;

  constructor(root: OgreRoot) {
    this.root = root;
  }

  static async isSupported(mode: WebXrSessionMode = "immersive-vr"): Promise<boolean> {
    const nav = typeof navigator !== "undefined" ? (navigator as Navigator & { xr?: MinimalXrSystem }) : undefined;
    if (!nav?.xr) {
      return false;
    }
    try {
      return await nav.xr.isSessionSupported(mode);
    } catch {
      return false;
    }
  }

  async startSession(mode: WebXrSessionMode = "immersive-vr"): Promise<boolean> {
    const nav = typeof navigator !== "undefined" ? (navigator as Navigator & { xr?: MinimalXrSystem }) : undefined;
    if (!nav?.xr) {
      return false;
    }
    // Browser startup promises cannot be cancelled. Only the most recent
    // start may adopt a session, and an explicit stop invalidates it too.
    const attempt = ++this.startup;
    const supported = await WebXrController.isSupported(mode);
    if (!supported || attempt !== this.startup) return false;
    if (this.session) {
      await this.closeCurrent();
      if (attempt !== this.startup) return false;
    }
    let session: MinimalXrSession;
    try {
      session = await nav.xr.requestSession(mode);
    } catch (error) {
      if (attempt !== this.startup) return false;
      throw error;
    }
    if (attempt !== this.startup) {
      await session.end();
      return false;
    }
    this.session = session;
    session.addEventListener?.("end", () => {
      if (this.session === session) this.session = null;
    });
    let refSpace: unknown;
    try {
      refSpace = await session.requestReferenceSpace("local");
    } catch (error) {
      if (this.session !== session) return false;
      await this.closeCurrent();
      if (attempt !== this.startup) return false;
      throw error;
    }
    if (this.session !== session) return false;
    // A replacement may still be probing support and thus have left this
    // pending session installed. Retire it before touching the normal loop.
    if (attempt !== this.startup) {
      await this.closeCurrent();
      return false;
    }
    this.root.stopRenderingLoop();

    const onXrFrame = (_time: number, frame: MinimalXrFrame) => {
      if (this.session !== session) return;
      const pose = frame.getViewerPose(refSpace);
      if (pose) {
        const p = pose.transform.position;
        const q = pose.transform.orientation;
        // Forward vector (-Z) rotated by viewer quaternion q
        const fx = -2 * (q.x * q.z + q.w * q.y);
        const fy = -2 * (q.y * q.z - q.w * q.x);
        const fz = -(1 - 2 * (q.x * q.x + q.y * q.y));
        this.root.setCameraPosition(p.x, p.y, p.z);
        this.root.setCameraTarget(p.x + fx, p.y + fy, p.z + fz);
      }
      this.root.renderOneFrame();
      if (this.session === session) session.requestAnimationFrame(onXrFrame);
    };
    session.requestAnimationFrame(onXrFrame);
    return true;
  }

  endSession(): Promise<void> {
    this.startup++;
    return this.closeCurrent();
  }

  private async closeCurrent(): Promise<void> {
    if (this.session) {
      const s = this.session;
      this.session = null;
      await s.end();
    }
  }
}
