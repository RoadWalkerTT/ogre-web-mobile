import type { OgreRoot } from "./engine.js";

export interface OrbitCameraOptions {
  yaw?: number;
  pitch?: number;
  distance?: number;
  target?: [number, number, number];
  minDistance?: number;
  maxDistance?: number;
}

/**
 * Mouse drag, scroll wheel, and mobile touch (1-finger orbit + 2-finger pinch) camera controller.
 */
export class OrbitCameraController {
  private readonly root: OgreRoot;
  private readonly element: HTMLElement;
  private yaw: number;
  private pitch: number;
  private distance: number;
  private readonly target: [number, number, number];
  private readonly minDistance: number;
  private readonly maxDistance: number;

  private dragging = false;
  private activePointers = 0;
  private lastX = 0;
  private lastY = 0;
  private lastPinchDist = 0;

  constructor(root: OgreRoot, element: HTMLElement, options: OrbitCameraOptions = {}) {
    this.root = root;
    this.element = element;
    this.yaw = options.yaw ?? 0.45;
    this.pitch = options.pitch ?? 0.35;
    this.distance = options.distance ?? 5.6;
    this.target = options.target ?? [0, 0, 0];
    this.minDistance = options.minDistance ?? 1.5;
    this.maxDistance = options.maxDistance ?? 35.0;

    this.apply();
    this.attachEvents();
  }

  reset(yaw = 0.45, pitch = 0.35, distance = 5.6): void {
    this.yaw = yaw;
    this.pitch = pitch;
    this.distance = distance;
    this.apply();
  }

  orbit(deltaYaw: number, deltaPitch: number, deltaZoom = 0): void {
    this.yaw += deltaYaw;
    this.pitch = Math.max(-1.42, Math.min(1.42, this.pitch + deltaPitch));
    this.distance = Math.max(this.minDistance, Math.min(this.maxDistance, this.distance + deltaZoom));
    this.apply();
  }

  private apply(): void {
    const cosP = Math.cos(this.pitch);
    const x = this.target[0] + this.distance * cosP * Math.sin(this.yaw);
    const y = this.target[1] + this.distance * Math.sin(this.pitch);
    const z = this.target[2] + this.distance * cosP * Math.cos(this.yaw);
    this.root.setCameraPosition(x, y, z).setCameraTarget(this.target[0], this.target[1], this.target[2]);
  }

  private readonly onPointerDown = (ev: PointerEvent) => {
    this.activePointers += 1;
    if (this.activePointers > 1) {
      this.dragging = false;
      return;
    }
    this.dragging = true;
    this.lastX = ev.clientX;
    this.lastY = ev.clientY;
    try {
      this.element.setPointerCapture?.(ev.pointerId);
    } catch {
      // Synthetic PointerEvents or detached elements may not have an active pointer ID.
    }
  };

  private readonly onPointerMove = (ev: PointerEvent) => {
    if (!this.dragging || this.activePointers > 1) return;
    const dx = ev.clientX - this.lastX;
    const dy = ev.clientY - this.lastY;
    this.lastX = ev.clientX;
    this.lastY = ev.clientY;
    this.orbit(-dx * 0.007, dy * 0.007, 0);
  };

  private readonly onPointerUp = (ev: PointerEvent) => {
    this.activePointers = Math.max(0, this.activePointers - 1);
    this.dragging = false;
    try {
      if (this.element.hasPointerCapture?.(ev.pointerId)) {
        this.element.releasePointerCapture(ev.pointerId);
      }
    } catch {
      // Ignore if element was detached or pointer capture was already released.
    }
  };

  private readonly onWheel = (ev: WheelEvent) => {
    ev.preventDefault();
    this.orbit(0, 0, ev.deltaY * 0.005);
  };

  private readonly onTouchMove = (ev: TouchEvent) => {
    if (ev.touches.length === 2) {
      ev.preventDefault();
      const t0 = ev.touches[0];
      const t1 = ev.touches[1];
      if (!t0 || !t1) return;
      const dist = Math.hypot(t1.clientX - t0.clientX, t1.clientY - t0.clientY);
      if (this.lastPinchDist > 0) {
        const delta = (this.lastPinchDist - dist) * 0.02;
        this.orbit(0, 0, delta);
      }
      this.lastPinchDist = dist;
    }
  };

  private readonly onTouchEnd = () => {
    this.lastPinchDist = 0;
  };

  private attachEvents(): void {
    this.element.addEventListener("pointerdown", this.onPointerDown);
    this.element.addEventListener("pointermove", this.onPointerMove);
    this.element.addEventListener("pointerup", this.onPointerUp);
    this.element.addEventListener("pointercancel", this.onPointerUp);
    this.element.addEventListener("wheel", this.onWheel, { passive: false });
    this.element.addEventListener("touchmove", this.onTouchMove, { passive: false });
    this.element.addEventListener("touchend", this.onTouchEnd);
    this.element.addEventListener("touchcancel", this.onTouchEnd);
  }

  dispose(): void {
    this.element.removeEventListener("pointerdown", this.onPointerDown);
    this.element.removeEventListener("pointermove", this.onPointerMove);
    this.element.removeEventListener("pointerup", this.onPointerUp);
    this.element.removeEventListener("pointercancel", this.onPointerUp);
    this.element.removeEventListener("wheel", this.onWheel);
    this.element.removeEventListener("touchmove", this.onTouchMove);
    this.element.removeEventListener("touchend", this.onTouchEnd);
    this.element.removeEventListener("touchcancel", this.onTouchEnd);
  }
}
