import { gpuDetails } from "../frame-profiler.js";
import type { GpuProfileDetails } from "../types.js";
import {
  Color,
  Material,
  Texture,
  SRGBColorSpace,
  MirroredRepeatWrapping,
  packPbrMaterial,
  preparePbrPixels,
  type PbrTextureUsage,
} from "./surface.js";

/** Structural subset shared by both WASM entry points. No WASM or DOM is loaded at import. */
export interface RenderDevice {
  mesh(
    vertices: Float32Array,
    indices: Uint32Array,
    skinned: boolean,
    dynamic: boolean,
    colored: boolean,
  ): number;
  instance(source: number): number;
  shape(id: number, position: Float32Array, normal: Float32Array): void;
  update(id: number, first: number, position: Float32Array, normal: Float32Array): void;
  skin(slot: number, palette: Float32Array): void;
  /** Optional dense atlas. Joint counts for slots 1..N and packed column-major matrices. */
  skin_batch?(counts: Uint8Array, matrices: Float32Array): void;
  morph(id: number, weights: number[]): void;
  material(params: Float32Array): number;
  update_material?(id: number, params: Float32Array): void;
  animated_stats?(): Uint32Array;
  texture(width: number, height: number, rgba: Uint8Array, srgb: boolean): number;
  update_texture?(id: number, width: number, height: number, rgba: Uint8Array, srgb: boolean): void;
  draw(camera: Float32Array, lights: Float32Array, draws: Float32Array): number;
  last_upload_bytes(): number;
  last_vertex_allocations(): number;
  last_index_allocations(): number;
  resource_stats(): Uint32Array;
  index_buffer_stats?(): Float64Array;
  reset_resources(): void;
  profile(enabled: boolean): boolean;
  gpu_times(): Float64Array;
  gpu_profile?(): Float64Array;
  free(): void;
}

export interface MaterialResolver {
  id(material: Material, tint?: Color): number;
  /** Scope mutable tint slots to one set of instance rows when supported. */
  forInstances?(owner: object): MaterialResolver;
}

/** @internal Capture the dependencies shared by cached surfaces and instance rows. */
export function watchSurface(m: Material) {
  const slots = ["map", "normalMap", "ormMap", "roughnessMap", "emissiveMap"] as const;
  const maps = slots.map((k) => m[k]);
  const versions = maps.map((t) => t?.version);
  const images = maps.map((t) => t?.image);
  const { r, g, b } = m.color;
  return () => {
    if (m.color.r !== r || m.color.g !== g || m.color.b !== b) return false;
    for (let i = 0; i < slots.length; i++) {
      const t = m[slots[i]!];
      if (t !== maps[i] || t?.version !== versions[i] || t?.image !== images[i]) return false;
    }
    return true;
  };
}

/** Device-scoped mutable slots for independently dressed characters. A reset
 * creates a fresh resolver, so handles never survive the device they belong to. */
export class MaterialSlots {
  private rows = new WeakMap<Material, { version: number; id: number; current: () => boolean }>();
  resolve(api: Pick<RenderDevice, "material" | "update_material">, m: Material, pack: () => Float32Array) {
    const row = this.rows.get(m);
    if (row && row.version === m.version && row.current()) return row.id;
    const record = pack();
    let id: number;
    if (row && api.update_material) {
      api.update_material(row.id, record);
      id = row.id;
    } else {
      id = api.material(record);
    }
    this.rows.set(m, { version: m.version, id, current: watchSurface(m) });
    return id;
  }
}

interface SurfaceSlot {
  id: number;
  revision: number;
  material: Material;
  tint: Color | undefined;
}

type Variants = Map<number | string, SurfaceSlot>;
interface Palette extends MaterialResolver {
  used: Variants;
  slots: SurfaceSlot[];
}

function matches(slot: SurfaceSlot, tint: Color) {
  return slot.tint?.r === tint.r && slot.tint.g === tint.g && slot.tint.b === tint.b;
}

/** Cache the default PBR stream by material revision, per-instance tint and image usage. */
export class SurfaceCache implements MaterialResolver {
  private readonly slots = new MaterialSlots();
  private readonly palettes = new WeakMap<object, Palette>();
  private readonly surfaces = new WeakMap<
    Material,
    {
      version: number;
      revision: number;
      variants: Variants;
      current: () => boolean;
    }
  >();
  private readonly textures = new WeakMap<
    Texture,
    Map<PbrTextureUsage, { version: number; image: Texture["image"]; id: number }>
  >();
  private paint?: CanvasRenderingContext2D | OffscreenCanvasRenderingContext2D;

  constructor(private readonly api: RenderDevice) {}

  private readonly upload = (texture: Texture, usage: PbrTextureUsage): number => {
    const image = texture.image;
    if (!image) return -1;
    let group = this.textures.get(texture);
    if (!group) this.textures.set(texture, (group = new Map()));
    const entry = group.get(usage);
    if (entry && entry.version === texture.version && entry.image === image) return entry.id;
    const cols = texture.wrapS === MirroredRepeatWrapping ? 2 : 1,
      rows = texture.wrapT === MirroredRepeatWrapping ? 2 : 1;
    const w = image.width,
      h = image.height;
    let bytes: Uint8Array;
    if ("data" in image) {
      bytes = image.data;
      if (cols * rows !== 1) {
        bytes = new Uint8Array(w * cols * h * rows * 4);
        for (let y = 0; y < h * rows; y++) {
          const row = (y < h ? y : 2 * h - y - 1) * w;
          for (let x = 0; x < w * cols; x++) {
            const src = (row + (x < w ? x : 2 * w - x - 1)) * 4;
            const dst = (y * w * cols + x) * 4;
            for (let c = 0; c < 4; c++) bytes[dst + c] = image.data[src + c]!;
          }
        }
      }
    } else {
      const c = (this.paint ??= (
        typeof OffscreenCanvas !== "undefined"
          ? new OffscreenCanvas(w, h).getContext("2d", { willReadFrequently: true })
          : document.createElement("canvas").getContext("2d", { willReadFrequently: true })
      )!);
      c.canvas.width = w * cols;
      c.canvas.height = h * rows;
      for (let y = 0; y < rows; y++)
        for (let x = 0; x < cols; x++) {
          c.setTransform(x ? -1 : 1, 0, 0, y ? -1 : 1, 2 * x * w, 2 * y * h);
          c.drawImage(image, 0, 0, w, h);
        }
      bytes = new Uint8Array(c.getImageData(0, 0, w * cols, h * rows).data.buffer);
    }
    const srgb = (usage === "color" || usage === "emissive") && texture.colorSpace === SRGBColorSpace;
    const prepared = preparePbrPixels(bytes, usage);
    if (entry && this.api.update_texture) {
      this.api.update_texture(entry.id, w * cols, h * rows, prepared, srgb);
      entry.version = texture.version;
      entry.image = image;
      return entry.id;
    }
    const id = this.api.texture(w * cols, h * rows, prepared, srgb);
    group.set(usage, { version: texture.version, image, id });
    return id;
  };

  forInstances(owner: object): MaterialResolver {
    if (!this.api.update_material) return this;
    // Only recycle slots belonging to this batch. Other meshes may still
    // reference their own IDs in cached draw rows for many frames.
    const cached = this.palettes.get(owner);
    if (cached) {
      cached.used.clear();
      return cached;
    }
    const palette: Palette = {
      used: new Map(),
      slots: [],
      id: (material, tint) => this.resolve(material, tint, tint ? palette : undefined),
    };
    this.palettes.set(owner, palette);
    return palette;
  }

  id(material: Material, tint?: Color): number {
    return this.resolve(material, tint);
  }

  private resolve(material: Material, tint?: Color, palette?: Palette): number {
    if (material.paint && !tint)
      return this.slots.resolve(this.api, material, () => packPbrMaterial(material, this.upload));
    let state = this.surfaces.get(material);
    if (!state) {
      const current = watchSurface(material);
      this.surfaces.set(
        material,
        (state = { version: material.version, revision: 0, variants: new Map(), current }),
      );
    } else if (state.version !== material.version || !state.current()) {
      state.version = material.version;
      state.current = watchSurface(material);
      if (this.api.update_material) {
        state.revision += 1;
      } else {
        state.variants.clear();
      }
    }
    // Keep the cheap numeric lookup for common tints. Different linear values can
    // round to the same sRGB byte, so disambiguate those with their exact channels.
    let key: number | string = tint ? tint.getHex() : -1;
    const variants = palette?.used ?? state.variants;
    let slot = variants.get(key);
    if (tint && slot && !matches(slot, tint)) {
      key = [tint.r, tint.g, tint.b].join(",");
      slot = variants.get(key);
    }
    const existing = slot ?? palette?.slots[variants.size];
    if (!existing) {
      const base = tint ? material.color.clone().multiply(tint) : material.color;
      const id = this.api.material(packPbrMaterial(material, this.upload, { base }));
      const created = { id, revision: state.revision, material, tint: tint?.clone() };
      palette?.slots.push(created);
      variants.set(key, created);
      return id;
    }
    if (existing.material !== material || existing.revision !== state.revision ||
        (tint && !matches(existing, tint))) {
      const base = tint ? material.color.clone().multiply(tint) : material.color;
      this.api.update_material!(existing.id, packPbrMaterial(material, this.upload, { base }));
      existing.material = material;
      existing.revision = state.revision;
      if (tint) (existing.tint ??= new Color()).copy(tint);
      else existing.tint = undefined;
    }
    if (!slot) variants.set(key, existing);
    return existing.id;
  }
}

export interface FrameProfile {
  frame: number;
  draws: number;
  instances: number;
  collectMs: number;
  submitMs: number;
  uploadBytes: number;
  newVertexBuffers: number;
  newIndexBuffers: number;
  /** Most recently completed GPU sample. May lag the CPU or be unavailable. */
  gpu: ({
    sequence: number;
    preSkinMs: number;
    shadowsMs: number;
    sceneMs: number;
    postMs: number;
  } & Partial<GpuProfileDetails>) | null;
}

/** Opt-in, no synchronous device readback. Timings cover the renderer, excluding game simulation. */
export class FrameProfiler {
  private enabled = false;
  private sequence = 0;
  private current: FrameProfile | null = null;
  constructor(private readonly api: RenderDevice) {}
  get active() {
    return this.enabled;
  }
  get latest() {
    return this.current;
  }
  enable(enabled = true) {
    this.enabled = enabled;
    this.current = null;
    this.sequence = 0;
    return this.api.profile(enabled);
  }
  /** @internal */
  record(start: number, submit: number, draws: number, instances: number) {
    const end = performance.now();
    const sample = this.api.gpu_profile?.() ?? this.api.gpu_times();
    const details = gpuDetails(sample);
    this.current = {
      frame: ++this.sequence,
      draws,
      instances,
      collectMs: submit - start,
      submitMs: end - submit,
      uploadBytes: this.api.last_upload_bytes(),
      newVertexBuffers: this.api.last_vertex_allocations(),
      newIndexBuffers: this.api.last_index_allocations(),
      gpu:
        details || sample.length === 5
          ? {
              sequence: sample[0]!,
              preSkinMs: sample[1]!,
              shadowsMs: sample[2]!,
              sceneMs: sample[3]!,
              postMs: sample[4]!,
              ...details,
            }
          : null,
    };
  }
}

/** Watch only the current device. Unsubscribe before replacing a renderer.
 * WebGL cannot be recreated until the browser restores its context. */
export function observeSurface(
  canvas: HTMLCanvasElement,
  backend: "webgpu" | "webgl2",
  lost: () => void,
  recreate: () => void,
): () => void {
  let listening = true;
  if (backend === "webgpu") {
    const surface = canvas.getContext("webgpu") as unknown as {
      getConfiguration?(): { device?: { lost?: Promise<unknown> } } | null;
    } | null;
    const notify = () => {
      if (!listening) return;
      lost();
      if (listening) recreate();
    };
    void surface?.getConfiguration?.()?.device?.lost?.then(notify, notify);
    return () => {
      listening = false;
    };
  }
  const interrupt = (event: Event) => {
    event.preventDefault();
    lost();
  };
  canvas.addEventListener("webglcontextlost", interrupt);
  canvas.addEventListener("webglcontextrestored", recreate);
  return () => {
    canvas.removeEventListener("webglcontextlost", interrupt);
    canvas.removeEventListener("webglcontextrestored", recreate);
  };
}
