import { Color, type ColorValue, type Material } from "./surface.js";
import { Group, type Spatial } from "./scene.js";

export type RegionTint = { color: ColorValue; cutoff?: number };
export type OverlayTint = RegionTint & { opacity?: number };
type Names = readonly string[];
function check(names: Names) {
  if (names.length > 4 || new Set(names).size !== names.length || names.some(n => !n))
    throw new RangeError("Expected up to four unique mask names");
}

/** Bind a private paint slot to a shared atlas. Mask IDs 1..4 are solid
 * markings and 5..8 are translucent overlays. Gradients follow bind space. */
export class CharacterAppearance<M extends Material, R extends Names, L extends Names> {
  readonly material: M;
  constructor(source: M, readonly regions: R, readonly layers: L) {
    check(regions);
    check(layers);
    this.material = source.clone();
    this.material.paint = { regions: new Float32Array(16), layers: new Float32Array(20) };
  }
  /** Apply a complete look atomically. Omitted masks return to the base. */
  set(look: {
    base: ColorValue;
    regions?: Partial<Record<R[number], RegionTint>>;
    layers?: Partial<Record<L[number], OverlayTint>>;
  }): this {
    const base = new Color(look.base);
    if (![base.r, base.g, base.b].every(Number.isFinite)) throw new RangeError("Invalid base");
    const pack = (names: Names, masks: Record<string, OverlayTint | undefined>, overlay: boolean) => {
      const values = new Float32Array(overlay ? 20 : 16);
      for (const [name, mask] of Object.entries(masks)) {
        const i = names.indexOf(name);
        if (i < 0 || !mask) throw new RangeError("Unknown mask");
        const c = new Color(mask.color);
        const cutoff = mask.cutoff ?? 1;
        const opacity = mask.opacity ?? 1;
        if (![c.r,c.g,c.b].every(v => v >= 0 && v <= 4) ||
            ![cutoff,opacity].every(v => v >= 0 && v <= 1) || (!overlay && opacity !== 1))
          throw new RangeError("Invalid mask colour, cutoff or opacity");
        values.set([c.r,c.g,c.b,cutoff], 4*i);
        if (overlay) values[16+i] = opacity;
      }
      return values;
    };
    const regions = pack(this.regions, look.regions ?? {}, false);
    const layers = pack(this.layers, look.layers ?? {}, true);
    this.material.color.copy(base);
    this.material.paint = { regions, layers };
    this.material.needsUpdate = true;
    return this;
  }
}

/** Each named fitting owns one socket, parented to a moving joint. Swap
 * objects without disturbing other joint children or the skeleton palette. */
export class EquipmentSlots<K extends string> {
  private sockets = new Map<K, { anchor: Group; item?: Spatial }>();
  constructor(joints: Record<K, Spatial>) {
    for (const name of Object.keys(joints) as K[]) {
      const anchor = new Group();
      anchor.name = name;
      joints[name].add(anchor);
      this.sockets.set(name, { anchor });
    }
  }
  private slot(name: K) {
    const slot = this.sockets.get(name);
    if (!slot) throw new RangeError("Unknown equipment socket");
    return slot;
  }
  anchor(name: K) { return this.slot(name).anchor; }
  current(name: K) { return this.slot(name).item; }
  attach(name: K, item: Spatial) {
    const s = this.slot(name);
    if (s.item === item) return this;
    if (item.parent) throw new Error("Equipment already attached");
    s.anchor.add(item);
    s.item?.removeFromParent();
    s.item = item;
    return this;
  }
  detach(name: K) {
    const s = this.slot(name);
    const item = s.item;
    item?.removeFromParent();
    delete s.item;
    return item;
  }
}
