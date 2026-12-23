import { SceneNode } from "./scene-node.js";
import type { GltfTextureLoadOptions, RayPickHit, WasmEngineBridge } from "./types.js";

interface DrainedEmbeddedImage {
  readonly texId: number;
  readonly mime: string;
  readonly srgb: boolean;
  readonly encoded: Uint8Array;
}

/**
 * Classic OGRE SceneManager facade managing scene hierarchy and asset ingestion.
 */
export class SceneManager {
  readonly name: string;
  private readonly bridge: WasmEngineBridge;
  private readonly rootNode: SceneNode;
  private readonly isDisposed: () => boolean;

  constructor(
    bridge: WasmEngineBridge,
    name: string,
    isDisposed: () => boolean = () => false
  ) {
    this.bridge = bridge;
    this.name = name;
    this.isDisposed = isDisposed;
    this.rootNode = new SceneNode(bridge, bridge.root_scene_node(), "RootSceneNode");
  }

  getRootSceneNode(): SceneNode {
    return this.rootNode;
  }

  loadOgreMaterialScript(script: string): number {
    return this.bridge.load_ogre_material_script(script);
  }

  loadOgreMeshXml(xml: string): number {
    return this.bridge.load_ogre_mesh_xml(xml);
  }

  loadOgreBinaryMesh(bytes: Uint8Array): number {
    return this.bridge.load_ogre_binary_mesh(bytes);
  }

  uploadTextureRgba(
    name: string,
    width: number,
    height: number,
    rgbaBytes: Uint8Array,
    srgb = true
  ): number {
    return this.bridge.upload_texture_rgba(name, width, height, rgbaBytes, srgb);
  }

  private readImageBitmapRgba(bitmap: ImageBitmap): Uint8Array | null {
    if (typeof document !== "undefined") {
      const canvas = document.createElement("canvas");
      canvas.width = bitmap.width;
      canvas.height = bitmap.height;
      const ctx = canvas.getContext("2d");
      if (!ctx) return null;
      ctx.drawImage(bitmap, 0, 0);
      const imgData = ctx.getImageData(0, 0, bitmap.width, bitmap.height);
      return new Uint8Array(imgData.data.buffer);
    }
    if (typeof OffscreenCanvas !== "undefined") {
      const canvas = new OffscreenCanvas(bitmap.width, bitmap.height);
      const ctx = canvas.getContext("2d");
      if (!ctx) return null;
      ctx.drawImage(bitmap, 0, 0);
      const imgData = ctx.getImageData(0, 0, bitmap.width, bitmap.height);
      return new Uint8Array(imgData.data.buffer);
    }
    return null;
  }

  /**
   * Decodes a browser ImageBitmap via OffscreenCanvas / 2D Canvas and uploads RGBA8 pixels to GPU
   * without shipping software PNG/JPEG decoders inside WASM.
   */
  uploadImageBitmap(name: string, bitmap: ImageBitmap, srgb = true): number {
    const rgba = this.readImageBitmapRgba(bitmap);
    if (!rgba) {
      throw new Error("2D canvas context unavailable for ImageBitmap readback");
    }
    return this.uploadTextureRgba(name, bitmap.width, bitmap.height, rgba, srgb);
  }

  async loadTextureFromUrl(url: string, srgb = true): Promise<number> {
    const res = await fetch(url);
    if (!res.ok) {
      throw new Error(`Failed to fetch texture '${url}': HTTP ${res.status}`);
    }
    const blob = await res.blob();
    const bitmap = await createImageBitmap(blob);
    try {
      return this.uploadImageBitmap(url, bitmap, srgb);
    } finally {
      bitmap.close();
    }
  }

  bindMaterialTextures(
    materialId: number,
    slots: { albedo?: number; normal?: number; orm?: number; emissive?: number }
  ): void {
    this.bridge.bind_material_textures(
      materialId,
      slots.albedo ?? -1,
      slots.normal ?? -1,
      slots.orm ?? -1,
      slots.emissive ?? -1
    );
  }

  loadOgreDotSceneXml(xml: string, parent: SceneNode = this.rootNode): number {
    return this.bridge.load_ogre_dotscene_xml(parent.handle, xml);
  }

  loadGltf(bytes: Uint8Array, parent: SceneNode = this.rootNode): number {
    return this.bridge.instantiate_gltf_bytes(parent.handle, bytes);
  }

  /**
   * Loads a `.glb` asset and automatically decodes all embedded PNG/JPEG/WebP textures via
   * native browser `createImageBitmap`, uploading them directly to their reserved GPU texture slots.
   *
   * Safe for concurrent `Promise.all` calls: drains and clears the WASM pending-image queue
   * synchronously before yielding to async image decoding so parallel imports never collide.
   */
  async loadGltfWithTextures(
    bytes: Uint8Array,
    parent: SceneNode = this.rootNode,
    options: GltfTextureLoadOptions = {}
  ): Promise<number> {
    if (this.isDisposed()) {
      throw new Error("Cannot load glTF asset into a disposed OgreRoot");
    }

    const meshCount = this.bridge.instantiate_gltf_bytes(parent.handle, bytes);
    const pending = this.bridge.pending_embedded_image_count();
    const batch: DrainedEmbeddedImage[] = [];

    if (pending > 0) {
      try {
        for (let i = 0; i < pending; i++) {
          const meta = this.bridge.pending_embedded_image_meta(i);
          const firstSep = meta.indexOf("|");
          const lastSep = meta.lastIndexOf("|");
          if (firstSep < 0 || lastSep <= firstSep) continue;
          const texId = Number(meta.slice(0, firstSep));
          const mime = meta.slice(firstSep + 1, lastSep);
          const srgb = meta.slice(lastSep + 1) !== "0";
          const encoded = this.bridge.pending_embedded_image_bytes(i);
          if (!Number.isFinite(texId) || encoded.byteLength === 0) continue;
          batch.push({ texId, mime, srgb, encoded: new Uint8Array(encoded) });
        }
      } finally {
        // Synchronously clear the shared WASM queue before any `await` so overlapping
        // `loadGltfWithTextures` calls receive strictly isolated batches.
        this.bridge.clear_pending_embedded_images();
      }
    }

    const canDecode =
      batch.length > 0 &&
      typeof createImageBitmap === "function" &&
      (typeof document !== "undefined" || typeof OffscreenCanvas !== "undefined");
    if (!canDecode) {
      return meshCount;
    }

    const decodeErrors: { texId: number; error: unknown }[] = [];
    for (const item of batch) {
      if (this.isDisposed()) {
        break;
      }
      try {
        const safeCopy = new Uint8Array(item.encoded);
        const blob = new Blob([safeCopy], { type: item.mime || "image/png" });
        const bitmap = await createImageBitmap(blob);
        try {
          if (this.isDisposed()) {
            break;
          }
          const rgba = this.readImageBitmapRgba(bitmap);
          if (!rgba) {
            throw new Error(`Failed to extract RGBA pixels for texture #${item.texId}`);
          }
          this.bridge.replace_texture_rgba(
            item.texId,
            bitmap.width,
            bitmap.height,
            rgba,
            item.srgb
          );
        } finally {
          bitmap.close();
        }
      } catch (err) {
        decodeErrors.push({ texId: item.texId, error: err });
        options.onTextureError?.(item.texId, err);
      }
    }

    if (decodeErrors.length > 0 && options.strictTextures) {
      const summary = decodeErrors
        .map((d) => `#${d.texId} (${d.error instanceof Error ? d.error.message : String(d.error)})`)
        .join(", ");
      throw new Error(`Failed to decode embedded glTF textures: ${summary}`);
    }

    return meshCount;
  }

  setEntityCastShadows(entityHandle: bigint, castShadows: boolean): boolean {
    return this.bridge.set_entity_cast_shadows(entityHandle, castShadows);
  }

  spawnInstancedGrid(
    side: number,
    spacing = 0.75,
    materialId = 0,
    parent: SceneNode = this.rootNode
  ): number {
    return this.bridge.spawn_instanced_grid(parent.handle, side, spacing, materialId);
  }

  spawnSkinnedBeam(
    x: number,
    y: number,
    z: number,
    materialId = 0,
    parent: SceneNode = this.rootNode
  ): SceneNode {
    const handle = this.bridge.spawn_skinned_beam(parent.handle, x, y, z, materialId);
    return new SceneNode(this.bridge, handle, "SkinnedBeamNode");
  }

  playAnimation(clipIndex: number, blendDurationSec = 0.35): boolean {
    return this.bridge.play_animation(clipIndex, blendDurationSec);
  }

  stepAnimation(dtSec: number): number {
    return this.bridge.step_animation(dtSec);
  }

  loadKtx2Texture(name: string, bytes: Uint8Array): number {
    return this.bridge.load_ktx2_texture(name, bytes);
  }

  pickEntityAtScreen(normX: number, normY: number): RayPickHit | null {
    const raw = this.bridge.pick_entity_at_screen(normX, normY);
    if (!raw) return null;
    try {
      const parsed = JSON.parse(raw) as {
        name?: unknown;
        entity?: unknown;
        distance?: unknown;
      };
      if (
        typeof parsed !== "object" ||
        parsed === null ||
        typeof parsed.name !== "string" ||
        typeof parsed.entity !== "string" ||
        !/^\d+$/.test(parsed.entity) ||
        typeof parsed.distance !== "number" ||
        !Number.isFinite(parsed.distance)
      ) {
        return null;
      }
      return {
        name: parsed.name,
        entityHandle: BigInt(parsed.entity),
        distance: parsed.distance,
      };
    } catch {
      return null;
    }
  }

  loadOgreCompositorScript(script: string): string {
    return this.bridge.load_ogre_compositor_script(script);
  }

  loadOgreSkeletonXml(xml: string): number {
    return this.bridge.load_ogre_skeleton_xml(xml);
  }

  loadOgreParticleScript(
    script: string,
    x = 0,
    y = 0,
    z = 0,
    materialId = 0
  ): number {
    return this.bridge.load_ogre_particle_script(script, x, y, z, materialId);
  }

  stepParticles(dtSec: number): number {
    return this.bridge.step_particles(dtSec);
  }

  addPhysicsBody(node: SceneNode, y: number, halfHeight = 0.5): number {
    return this.bridge.add_physics_body(node.handle, y, halfHeight);
  }

  stepPhysics(dtSec: number): void {
    this.bridge.step_physics(dtSec);
  }

  gcUnusedGpuResources(): number {
    return this.bridge.gc_unused_gpu_resources();
  }

  setEntityMaterial(entityHandle: bigint, materialId: number): void {
    this.bridge.set_entity_material(entityHandle, materialId);
  }

  getMaterialCount(): number {
    return this.bridge.material_count();
  }

  getActiveNodeCount(): number {
    return this.bridge.active_node_count();
  }

  getSceneTreeText(maxLines = 28): string {
    return this.bridge.scene_tree_text(maxLines);
  }
}
