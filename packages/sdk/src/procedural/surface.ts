import { Matrix3, Vector2 } from "./math.js";

export const SRGBColorSpace = "srgb";
export const LinearColorSpace = "linear";
export const FrontSide = "front";
export const BackSide = "back";
export const DoubleSide = "both";
export const NormalBlending = "alpha";
export const AdditiveBlending = "add";
export const ClampToEdgeWrapping = "clamp";
export const RepeatWrapping = "repeat";
export const MirroredRepeatWrapping = "mirror";
export const LinearFilter = "linear";
export const LinearMipmapLinearFilter = "trilinear";
export const LinearMipMapLinearFilter = LinearMipmapLinearFilter;

type Wrap = typeof ClampToEdgeWrapping | typeof RepeatWrapping | typeof MirroredRepeatWrapping;
type Filter = typeof LinearFilter | typeof LinearMipmapLinearFilter;
type Side = typeof FrontSide | typeof BackSide | typeof DoubleSide;
type Blend = typeof NormalBlending | typeof AdditiveBlending;
type Samples = number[] | Float32Array | Float64Array;

function decode(value: number): number {
  return value <= 0.04045 ? value / 12.92 : ((value + 0.055) / 1.055) ** 2.4;
}

function encode(value: number): number {
  return value <= 0.0031308 ? 12.92 * value : 1.055 * value ** (1 / 2.4) - 0.055;
}

const channels = Float64Array.from({ length: 256 }, (_, i) => decode(i / 255));

// Material batching converts many linear instance tints to 24-bit keys each frame.
// Each interval below spans less than one sRGB step even near black.
const codes = Uint8Array.from({ length: 4096 }, (_, i) => Math.round(encode(i / 4096) * 255));
const thresholds = Float64Array.from({ length: 256 }, (_, i) => decode((i + 0.5) / 255));

function byte(linear: number): number {
  if (linear >= 1) return 255;
  if (!(linear > 0)) return 0;
  const lower = codes[Math.floor(linear * 4096)]!;
  return linear >= thresholds[lower]! ? lower + 1 : lower;
}

function parseRGB(value: string): number {
  const token = value.trim().toLowerCase();
  switch (token) {
    case "white": return 0xffffff;
    case "black": return 0;
    case "red": return 0xff0000;
    case "green": return 0x008000;
    case "blue": return 0x0000ff;
  }
  if (/^#[0-9a-f]{6}$/.test(token)) return parseInt(token.slice(1), 16);
  if (/^#[0-9a-f]{3}$/.test(token)) {
    const rgb = parseInt(token.slice(1), 16);
    return ((rgb >> 8) * 0x110000) + (((rgb >> 4) & 15) * 0x1100) + ((rgb & 15) * 0x11);
  }
  throw new TypeError("Expected a hexadecimal RGB colour or a supported colour name.");
}

export type ColorValue = Color | number | string;

/** Floating-point linear RGB. Packed RGB inputs and outputs use sRGB encoding. */
export class Color {
  r = 1;
  g = 1;
  b = 1;

  constructor(value?: ColorValue);
  constructor(r: number, g: number, b: number);
  constructor(value?: ColorValue, g?: number, b?: number) {
    if (typeof value === "number" && g !== undefined && b !== undefined) this.setRGB(value, g, b);
    else if (value !== undefined) this.set(value);
  }

  set(value: ColorValue): this {
    if (value instanceof Color) return this.copy(value);
    return this.setHex(typeof value === "number" ? value : parseRGB(value));
  }

  setHex(rgb: number): this {
    return this.setRGB(channels[(rgb >>> 16) & 255]!, channels[(rgb >>> 8) & 255]!, channels[rgb & 255]!);
  }

  setRGB(r: number, g: number, b: number): this {
    this.r = r;
    this.g = g;
    this.b = b;
    return this;
  }

  getHex(): number {
    return (byte(this.r) << 16) | (byte(this.g) << 8) | byte(this.b);
  }

  getHexString(): string {
    return this.getHex().toString(16).padStart(6, "0");
  }

  clone(): Color {
    return new Color(this.r, this.g, this.b);
  }

  copy(value: Color): this {
    return this.setRGB(value.r, value.g, value.b);
  }

  convertSRGBToLinear(): this {
    return this.setRGB(decode(this.r), decode(this.g), decode(this.b));
  }

  convertLinearToSRGB(): this {
    return this.setRGB(encode(this.r), encode(this.g), encode(this.b));
  }

  multiply(value: Color): this {
    return this.setRGB(this.r * value.r, this.g * value.g, this.b * value.b);
  }

  multiplyScalar(value: number): this {
    return this.setRGB(this.r * value, this.g * value, this.b * value);
  }

  fromArray(values: ArrayLike<number>, offset = 0): this {
    return this.setRGB(values[offset]!, values[offset + 1]!, values[offset + 2]!);
  }

  toArray(): [number, number, number];
  toArray<T extends Samples>(values: T, offset?: number): T;
  toArray(values: Samples = [], offset = 0): Samples {
    values[offset] = this.r;
    values[offset + 1] = this.g;
    values[offset + 2] = this.b;
    return values;
  }
}

interface RgbaImage {
  width: number;
  height: number;
  data: Uint8Array;
}

type TextureSource = HTMLImageElement | HTMLCanvasElement | RgbaImage | null;

/** CPU-side texture descriptor. Image bytes stay shared across material variants. */
export class Texture {
  name = "";
  colorSpace: typeof SRGBColorSpace | typeof LinearColorSpace = LinearColorSpace;
  wrapS: Wrap = ClampToEdgeWrapping;
  wrapT: Wrap = ClampToEdgeWrapping;
  magFilter: Filter = LinearFilter;
  minFilter: Filter = LinearMipmapLinearFilter;
  generateMipmaps = true;
  flipY = true;
  anisotropy = 1;
  readonly offset = new Vector2();
  readonly repeat = new Vector2(1, 1);
  readonly center = new Vector2();
  rotation = 0;
  matrixAutoUpdate = true;
  readonly matrix = new Matrix3();
  version = 0;

  constructor(public image: TextureSource = null) {}

  set needsUpdate(value: boolean) {
    if (value) this.version++;
  }

  updateMatrix(): void {
    this.matrix.setUvTransform(
      this.offset.x, this.offset.y, this.repeat.x, this.repeat.y,
      this.rotation, this.center.x, this.center.y
    );
  }
}

export class DataTexture extends Texture {
  declare image: RgbaImage;

  constructor(data: Uint8Array, width: number, height: number) {
    if (!Number.isSafeInteger(width) || !Number.isSafeInteger(height) ||
        width <= 0 || height <= 0 || data.byteLength !== width * height * 4) {
      throw new RangeError("Expected a tightly packed RGBA8 image.");
    }
    super({ data, width, height });
    this.flipY = false;
    this.generateMipmaps = false;
    this.minFilter = LinearFilter;
  }
}

export class CanvasTexture extends Texture {
  declare image: HTMLCanvasElement;

  constructor(canvas: HTMLCanvasElement) {
    super(canvas);
    this.needsUpdate = true;
  }
}

export class TextureLoader {
  /** Keep image null while decoding so material caches can distinguish a pending map. */
  load(url: string, done?: (texture: Texture) => void, error?: (reason: Error) => void): Texture {
    const result = new Texture();
    const image = new Image();
    image.onload = () => {
      result.image = image;
      result.needsUpdate = true;
      done?.(result);
    };
    image.onerror = () => error?.(new Error("Unable to load texture image."));
    image.src = url;
    return result;
  }

  loadAsync(url: string): Promise<Texture> {
    return new Promise((resolve, reject) => this.load(url, resolve, reject));
  }
}

export interface MaterialOptions {
  color?: ColorValue;
  emissive?: ColorValue;
  specular?: ColorValue;
  emissiveIntensity?: number;
  shininess?: number;
  roughness?: number;
  metalness?: number;
  opacity?: number;
  transparent?: boolean;
  vertexColors?: boolean;
  colorWrite?: boolean;
  depthWrite?: boolean;
  fog?: boolean;
  toneMapped?: boolean;
  side?: Side;
  blending?: Blend;
  alphaTest?: number;
  map?: Texture | null;
  bumpMap?: Texture | null;
  normalMap?: Texture | null;
  /** Single roughness texture, sampled from G when no packed ORM is present. */
  roughnessMap?: Texture | null;
  /** Linear glTF-style occlusion (R), roughness (G), and metalness (B). */
  ormMap?: Texture | null;
  aoStrength?: number;
  clearcoat?: number;
  clearcoatRoughness?: number;
  emissiveMap?: Texture | null;
  bumpScale?: number;
  size?: number;
}

/** CPU material state consumed by a procedural mesh exporter. */
export class Material {
  readonly kind: string = "surface";
  color: Color;
  emissive: Color;
  specular: Color;
  emissiveIntensity: number;
  shininess: number;
  roughness: number;
  metalness: number;
  opacity: number;
  transparent: boolean;
  vertexColors: boolean;
  colorWrite: boolean;
  depthWrite: boolean;
  fog: boolean;
  toneMapped: boolean;
  side: Side;
  blending: Blend;
  alphaTest: number;
  map: Texture | null;
  bumpMap: Texture | null;
  normalMap: Texture | null;
  roughnessMap: Texture | null;
  ormMap: Texture | null;
  aoStrength: number;
  clearcoat: number;
  clearcoatRoughness: number;
  emissiveMap: Texture | null;
  bumpScale: number;
  size: number;
  readonly normalScale = new Vector2(1, 1);
  userData: Record<string, unknown> = {};
  name = "";
  visible = true;
  forceSinglePass = false;
  /** A live character owns a private slot. All atlas textures remain shared. */
  paint?: { regions: Float32Array; layers: Float32Array };
  version = 0;

  constructor(options: MaterialOptions = {}) {
    this.color = new Color(options.color);
    this.emissive = new Color(options.emissive ?? 0);
    this.specular = new Color(options.specular ?? 0x111111);
    this.emissiveIntensity = options.emissiveIntensity ?? 1;
    this.shininess = options.shininess ?? 30;
    this.roughness = options.roughness ?? 1;
    this.metalness = options.metalness ?? 0;
    this.opacity = options.opacity ?? 1;
    this.transparent = options.transparent ?? false;
    this.vertexColors = options.vertexColors ?? false;
    this.colorWrite = options.colorWrite ?? true;
    this.depthWrite = options.depthWrite ?? true;
    this.fog = options.fog ?? true;
    this.toneMapped = options.toneMapped ?? true;
    this.side = options.side ?? FrontSide;
    this.blending = options.blending ?? NormalBlending;
    this.alphaTest = options.alphaTest ?? 0;
    this.map = options.map ?? null;
    this.bumpMap = options.bumpMap ?? null;
    this.normalMap = options.normalMap ?? null;
    this.roughnessMap = options.roughnessMap ?? null;
    this.ormMap = options.ormMap ?? null;
    this.aoStrength = options.aoStrength ?? 1;
    this.clearcoat = options.clearcoat ?? 0;
    this.clearcoatRoughness = options.clearcoatRoughness ?? 0.15;
    this.emissiveMap = options.emissiveMap ?? null;
    this.bumpScale = options.bumpScale ?? 1;
    this.size = options.size ?? 1;
  }

  set needsUpdate(value: boolean) {
    if (value) this.version++;
  }

  clone(): this {
    const Variant = this.constructor as new (options: MaterialOptions) => this;
    const result = new Variant(this);
    result.normalScale.copy(this.normalScale);
    result.userData = { ...this.userData };
    result.name = this.name;
    result.visible = this.visible;
    result.forceSinglePass = this.forceSinglePass;
    if (this.paint) result.paint = { regions: this.paint.regions.slice(), layers: this.paint.layers.slice() };
    return result;
  }
}

export class MeshBasicMaterial extends Material { override readonly kind = "unlit"; }
export class MeshLambertMaterial extends Material { override readonly kind = "diffuse"; }
export class MeshStandardMaterial extends Material { override readonly kind = "metallic"; }
export class MeshPhongMaterial extends Material { override readonly kind = "gloss"; }
export class SpriteMaterial extends Material { override readonly kind = "sprite"; }
export class PointsMaterial extends Material { override readonly kind = "points"; }

export type PbrTextureUsage = "color" | "normal" | "orm" | "roughness" | "emissive";

export interface PbrOverrides {
  /** Four [linear R, G, B, cutoff] rows. Vertex RGB then encodes shade, region ID and gradient. */
  regions?: Float32Array;
  /** Effective linear RGB after tinting. The source material is never mutated. */
  base?: Color;
  emissive?: Color;
  roughness?: number;
  clearcoat?: number;
  clearcoatRoughness?: number;
  normalScale?: number;
}

/** Prepare a standalone roughness map for the packed ORM sampler. Preserve
 * scalar metallic and neutral occlusion even if its input is grayscale. */
export function preparePbrPixels(rgba: Uint8Array, usage: PbrTextureUsage): Uint8Array {
  if (usage !== "roughness") return rgba;
  if (rgba.length % 4 !== 0) throw new RangeError("Expected RGBA bytes.");
  const packed = new Uint8Array(rgba);
  for (let i = 0; i < packed.length; i += 4) {
    packed[i] = packed[i + 2] = 255;
  }
  return packed;
}

/** Build the MeshRenderer material stream. Supply renderer-local texture handles,
 * uploading normal, roughness and ORM maps as linear data. The shader uses one
 * sampler for all three ORM channels. Call only on a material cache miss. */
export function packPbrMaterial(
  m: Material,
  id: (texture: Texture, usage: PbrTextureUsage) => number,
  overrides: PbrOverrides = {},
): Float32Array {
  const regions = overrides.regions ?? m.paint?.regions;
  const layers = m.paint?.layers;
  if (layers && (layers.length !== 20 || !layers.every((v, i) => v >= 0 && v <= (i >= 16 || i % 4 === 3 ? 1 : 4)))) {
    throw new RangeError("Expected four tints and four layer opacities.");
  }
  if (regions && (regions.length !== 16 || !regions.every((v, i) => v >= 0 && v <= (i % 4 === 3 ? 1 : 4)))) {
    throw new RangeError("Expected four linear RGB (0..4) and cutoff (0..1) rows.");
  }
  const unlit = m instanceof MeshBasicMaterial || m instanceof SpriteMaterial || m instanceof PointsMaterial;
  const color = overrides.base ?? m.color;
  const base = unlit ? new Color(0) : color;
  const light = unlit ? color : overrides.emissive ?? m.emissive.clone().multiplyScalar(m.emissiveIntensity);
  const roughness = overrides.roughness ??
    (m instanceof MeshPhongMaterial ? (2 / (m.shininess + 2)) ** 0.25 : m.roughness);
  const baseMap = m.map ? id(m.map, "color") : -1;
  const normal = !unlit && m.normalMap ? id(m.normalMap, "normal") : -1;
  const emissive = unlit ? baseMap : m.emissiveMap ? id(m.emissiveMap, "emissive") : -1;
  const orm = unlit ? -1 : m.ormMap ? id(m.ormMap, "orm") :
    m.roughnessMap ? id(m.roughnessMap, "roughness") : -1;
  const alpha = m.alphaTest > 0 ? m.alphaTest : m.transparent ? -2 : -1;
  return new Float32Array([
    base.r, base.g, base.b, m.opacity, roughness, unlit ? 1 : m.metalness,
    light.r, light.g, light.b, baseMap, normal, emissive,
    overrides.normalScale ?? m.normalScale.x, Number(m.side !== FrontSide), alpha,
    orm, m.aoStrength, unlit ? 0 : overrides.clearcoat ?? m.clearcoat,
    overrides.clearcoatRoughness ?? m.clearcoatRoughness,
    ...(regions ?? []),
    ...(layers ?? []),
  ]);
}
