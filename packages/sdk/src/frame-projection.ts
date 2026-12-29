import type { RayPickHit, Vec3Tuple } from "./types.js";

export interface FrameViewport {
  /** Backing framebuffer dimensions in physical pixels. */
  readonly width: number;
  readonly height: number;
  readonly cssWidth: number;
  readonly cssHeight: number;
  /** Backing pixels per CSS pixel, including any render scale or rounding. */
  readonly pixelRatioX: number;
  readonly pixelRatioY: number;
}

export interface ProjectedPoint {
  readonly frameId: number;
  readonly x: number;
  readonly y: number;
  /** Positive camera-space depth in world units. */
  readonly depth: number;
  /** GPU depth, in [0, 1] between the near and far planes. */
  readonly ndcDepth: number;
  /** Vertical CSS pixels per world unit parallel to the image plane. */
  readonly scale: number;
  readonly clipped: boolean;
}

export interface ScreenRay {
  readonly frameId: number;
  /** World-space point on the near plane. */
  readonly origin: Vec3Tuple;
  readonly direction: Vec3Tuple;
}

export interface EntityQuery {
  /** Defaults to layer 1. Zero disables picking without hiding the entity. */
  readonly mask?: number;
  /** Stable application ID. Defaults to the decimal entity handle. */
  readonly id?: string;
}

export interface ScreenPickOptions {
  /** Reject stale or foreign frames. Defaults to the latest completed frame. */
  readonly frame?: FrameProjection;
  /** Any common layer bit matches. Defaults to all layers. */
  readonly mask?: number;
  /** Maximum number of distinct entities to return. Defaults to 32. */
  readonly limit?: number;
  /** Maximum distance in CSS pixels from the pointer. Defaults to zero. */
  readonly radius?: number;
}

export interface ScreenPickHit extends RayPickHit {
  readonly entity: bigint;
  readonly id: string;
  readonly frameId: number;
  readonly triangle: number;
  readonly point: Vec3Tuple;
  readonly normal: Vec3Tuple;
  readonly depth: number;
  readonly pointerDistance: number;
  readonly direct: boolean;
}

/**
 * Camera snapshot for one completed frame. Matrices are column-major with a
 * right-handed view. Canvas-local CSS coordinates start at the top left,
 * increasing right and down. Divide by cssWidth and cssHeight for normalized
 * canvas coordinates, or multiply by pixelRatioX and pixelRatioY for backing
 * pixels. Use withViewport for canvases displayed at a different CSS size.
 */
export class FrameProjection {
  readonly view: readonly number[];
  readonly projection: readonly number[];
  readonly viewProjection: readonly number[];
  readonly viewport: FrameViewport;
  readonly #data: Float32Array;

  /** @internal */
  constructor(data: Float32Array, readonly frameId: number, cssWidth = data[48]!, cssHeight = data[49]!) {
    if (!(cssWidth > 0 && cssHeight > 0 && Number.isFinite(cssWidth) && Number.isFinite(cssHeight))) {
      throw new RangeError("Expected a positive, finite viewport");
    }
    this.#data = data;
    this.view = Object.freeze(Array.from(data.subarray(0, 16)));
    this.projection = Object.freeze(Array.from(data.subarray(16, 32)));
    this.viewProjection = Object.freeze(Array.from(data.subarray(32, 48)));
    const width = data[48]!, height = data[49]!;
    this.viewport = Object.freeze({
      width, height, cssWidth, cssHeight, pixelRatioX: width / cssWidth, pixelRatioY: height / cssHeight,
    });
    Object.freeze(this);
  }

  withViewport(cssWidth: number, cssHeight: number): FrameProjection {
    return cssWidth === this.viewport.cssWidth && cssHeight === this.viewport.cssHeight
      ? this : new FrameProjection(this.#data, this.frameId, cssWidth, cssHeight);
  }

  sameFrame(other: FrameProjection): boolean {
    return this.frameId === other.frameId && this.#data === other.#data;
  }

  /** Returns null for non-finite input or points behind the camera. */
  worldToScreen({ x, y, z }: Vec3Tuple): ProjectedPoint | null {
    const m = this.viewProjection, v = this.view;
    const depth = -(v[2]! * x + v[6]! * y + v[10]! * z + v[14]!);
    const w = m[3]! * x + m[7]! * y + m[11]! * z + m[15]!;
    if (!(depth >= 0 && w > 0 && Number.isFinite(w))) return null;
    const ndcX = (m[0]! * x + m[4]! * y + m[8]! * z + m[12]!) / w;
    const ndcY = (m[1]! * x + m[5]! * y + m[9]! * z + m[13]!) / w;
    const ndcDepth = (m[2]! * x + m[6]! * y + m[10]! * z + m[14]!) / w;
    const { cssWidth, cssHeight } = this.viewport;
    return {
      frameId: this.frameId, x: (1 + ndcX) * cssWidth / 2, y: (1 - ndcY) * cssHeight / 2,
      depth, ndcDepth, scale: Math.abs(this.projection[5]!) * cssHeight / (2 * w),
      clipped: Math.abs(ndcX) > 1 || Math.abs(ndcY) > 1 || ndcDepth < 0 || ndcDepth > 1,
    };
  }

  /**
   * Translation to add to both eye and target to place anchor at (x,y).
   * Intersects the pointer ray with the plane through anchor, horizontal by
   * default. Use the camera after zoom or rotation. No DOM listeners are
   * installed. Returns null for a parallel ray or an intersection behind it.
   */
  panToAnchor(anchor: Vec3Tuple, x: number, y: number, normal: Vec3Tuple = {x: 0, y: 1, z: 0}): Vec3Tuple | null {
    const { origin, direction } = this.screenToRay(x, y);
    const dot = (v: Vec3Tuple) => normal.x * v.x + normal.y * v.y + normal.z * v.z;
    const delta = { x: anchor.x - origin.x, y: anchor.y - origin.y, z: anchor.z - origin.z };
    const divisor = dot(direction);
    if (Math.abs(divisor) <= 1e-8 * Math.hypot(normal.x, normal.y, normal.z)) return null;
    const t = dot(delta) / divisor;
    if (!Number.isFinite(t) || t < 0) return null;
    return { x: delta.x - t * direction.x, y: delta.y - t * direction.y, z: delta.z - t * direction.z };
  }

  /** Invert the lens and rigid view directly, avoiding far-plane precision loss. */
  screenToRay(x: number, y: number): ScreenRay {
    if (!Number.isFinite(x) || !Number.isFinite(y)) throw new RangeError("Expected finite CSS coordinates");
    const p = this.projection, v = this.view;
    const ortho = p[15] === 1;
    const near = p[14]! / p[10]!;
    const nx = 2 * x / this.viewport.cssWidth - 1;
    const ny = 1 - 2 * y / this.viewport.cssHeight;
    const sx = (nx + (ortho ? -p[12]! : p[8]!)) / p[0]!;
    const sy = (ny + (ortho ? -p[13]! : p[9]!)) / p[5]!;
    const rotate = (a: number, b: number, c: number) => ({
      x: a * v[0]! + b * v[1]! + c * v[2]!,
      y: a * v[4]! + b * v[5]! + c * v[6]!,
      z: a * v[8]! + b * v[9]! + c * v[10]!,
    });
    const d = ortho ? 1 : near;
    const origin = rotate(sx * d - v[12]!, sy * d - v[13]!, -near - v[14]!);
    const dir = rotate(ortho ? 0 : sx, ortho ? 0 : sy, -1);
    const length = Math.hypot(dir.x, dir.y, dir.z);
    return {
      frameId: this.frameId, origin,
      direction: { x: dir.x / length, y: dir.y / length, z: dir.z / length },
    };
  }
}
