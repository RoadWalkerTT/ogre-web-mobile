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
  private refSpace: unknown = null;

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
    const supported = await WebXrController.isSupported(mode);
    if (!supported) {
      return false;
    }
    if (this.session) {
      await this.endSession();
    }
    const session = await nav.xr.requestSession(mode);
    this.session = session;
    session.addEventListener?.("end", () => {
      if (this.session === session) {
        this.session = null;
        this.refSpace = null;
      }
    });
    this.refSpace = await session.requestReferenceSpace("local");
    this.root.stopRenderingLoop();

    const onXrFrame = (_time: number, frame: MinimalXrFrame) => {
      if (!this.session) return;
      const pose = frame.getViewerPose(this.refSpace);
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
      this.session.requestAnimationFrame(onXrFrame);
    };
    this.session.requestAnimationFrame(onXrFrame);
    return true;
  }

  async endSession(): Promise<void> {
    if (this.session) {
      const s = this.session;
      this.session = null;
      await s.end();
    }
  }
}
