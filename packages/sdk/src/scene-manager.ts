import type { EntityQuery, FrameProjection, ScreenPickHit, ScreenPickOptions } from "./frame-projection.js";
import { SceneNode } from "./scene-node.js";
import type {
  MeshHandle,
  GltfTextureLoadOptions,
  InstancePatch,
  InstanceUploadStats,
  InstanceCopyStats,
  GltfTextureLoadResult,
  RayPickHit,
  WasmEngineBridge,
} from "./types.js";

const NO_TRANSFORMS = new Float32Array(0);
const NO_MATERIALS = new Uint32Array(0);
const NO_VISIBILITY = new Uint8Array(0);

export interface BoxInstance {
  readonly id: string;
  readonly material: number;
  readonly position: readonly [number, number, number];
  readonly scale: readonly [number, number, number];
  /** Pitch, yaw and roll, in radians. */
  readonly rotation?: readonly [number, number, number];
  readonly mask?: number;
}

export interface BoxInstanceGroup {
  readonly handles: BigUint64Array;
  dispose(): void;
}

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
  private inFlightDecodedTextureBytes = 0;
  private fallbackResidentDecodedTextureBytes = 0;

  constructor(
    bridge: WasmEngineBridge,
    name: string,
    isDisposed: () => boolean = () => false,
    private readonly currentFrame: () => FrameProjection | null = () => null
  ) {
    this.bridge = bridge;
    this.name = name;
    this.isDisposed = isDisposed;
    this.rootNode = new SceneNode(bridge, bridge.root_scene_node(), "RootSceneNode");
  }

  private assertParent(parent: SceneNode): void {
    if (this.isDisposed() || !this.rootNode.ownsNode(parent)) throw new Error("Invalid scene parent");
  }

  getRootSceneNode(): SceneNode {
    return this.rootNode;
  }

  /**
   * Populate one removable subtree of pickable unit boxes. Stable IDs are
   * unique within the group. The output handles follow descriptor order.
   * All poses are submitted together. A failed import leaves no partial group.
   */
  createBoxInstances(parent: SceneNode, boxes: readonly BoxInstance[]): BoxInstanceGroup {
    this.assertParent(parent);
    if (!this.bridge.update_instances || !this.bridge.destroy_node_subtree || !this.bridge.set_entity_query) {
      throw new Error("Box instance groups unavailable");
    }
    if (!Array.isArray(boxes) || boxes.length > 65536) throw new RangeError("Invalid box count");
    const materialCount = this.getMaterialCount();
    const transforms = new Float32Array(9 * boxes.length);
    const handles = new BigUint64Array(boxes.length);
    const ids = new Set<string>();
    for (let i = 0; i < boxes.length; i++) {
      const { id, material, mask = 1, position, rotation = [0, 0, 0], scale } = boxes[i]!;
      if (typeof id !== "string" || !id || ids.has(id)) throw new Error("Invalid or duplicate box ID");
      ids.add(id);
      if (!Number.isInteger(material) || material < 0 || material >= materialCount ||
          !Number.isInteger(mask) || mask < 0 || mask > 0xffffffff) throw new RangeError("Invalid box attributes");
      for (const v of [position, rotation, scale]) {
        if (!v || v.length !== 3 || !Number.isFinite(v[0]) || !Number.isFinite(v[1]) || !Number.isFinite(v[2])) {
          throw new RangeError("Invalid box pose");
        }
      }
      transforms.set(position, i * 9);
      transforms.set(rotation, i * 9 + 3);
      transforms.set(scale, i * 9 + 6);
    }
    if (!transforms.every(Number.isFinite)) throw new RangeError("Box pose out of range");
    const group = parent.createChildSceneNode("InstanceGroup");
    const dispose = () => { if (group.isAlive) this.destroyNodeSubtree(group.handle); };
    try {
      for (let i = 0; i < boxes.length; i++) {
        const box = boxes[i]!;
        const node = group.createChildSceneNode("Box");
        const entity = node.attachNewEntity("Box", 0, box.material);
        this.setEntityQuery(entity.handle, box);
        handles[i] = entity.handle;
      }
      if (handles.length) this.updateInstances(handles, { transforms, rotation: "euler" });
      return { handles, dispose };
    } catch (error) {
      dispose();
      throw error;
    }
  }

  /**
   * Atomically update local transforms in one WASM call. Supply ten floats per
   * SceneNode.handle: XYZ position, XYZW quaternion and XYZ scale. Rotations are
   * normalized. Duplicate handles take the final row. Invalid rows fail the batch.
   */
  setNodeTransforms(handles: BigUint64Array, transforms: Float32Array): void {
    if (!this.bridge.set_node_transforms) {
      throw new Error("The engine bridge does not support batched node transforms.");
    }
    this.bridge.set_node_transforms(handles, transforms);
  }

  /**
   * Apply sparse edits in one WASM call, returning the number of changed entities.
   * Use distinct live Entity.handle values from this scene. A pose moves the
   * attached node and its descendants, so each node may have only one pose.
   * Invalid handles, materials or values reject the entire batch.
   */
  updateInstances(handles: BigUint64Array, patch: InstancePatch): number {
    if (this.isDisposed()) throw new Error("Scene disposed");
    if (!this.bridge.update_instances) throw new Error("Instance updates unavailable");
    if (!(handles instanceof BigUint64Array)) throw new TypeError("Expected BigUint64Array handles");
    const { transforms, rotation = "quaternion", materialIds, visibility } = patch;
    const euler = rotation === "euler";
    if (!euler && rotation !== "quaternion") throw new TypeError("Invalid rotation format");
    const count = handles.length;
    if (transforms !== undefined &&
        (!(transforms instanceof Float32Array) || transforms.length !== count * (euler ? 9 : 10))) {
      throw new RangeError("Invalid instance transform column");
    }
    if (materialIds !== undefined &&
        (!(materialIds instanceof Uint32Array) || materialIds.length !== count)) {
      throw new RangeError("Invalid instance material column");
    }
    if (visibility !== undefined &&
        (!(visibility instanceof Uint8Array) || visibility.length !== count)) {
      throw new RangeError("Invalid instance visibility column");
    }
    return this.bridge.update_instances(
      handles, transforms ?? NO_TRANSFORMS, euler, materialIds ?? NO_MATERIALS, visibility ?? NO_VISIBILITY
    );
  }

  /** Show or hide an entity without replacing its handle or detaching its node. */
  setEntityVisible(handle: bigint, visible: boolean): void {
    if (typeof handle !== "bigint" || BigInt.asUintN(64, handle) !== handle) {
      throw new RangeError("Invalid entity handle");
    }
    this.updateInstances(BigUint64Array.of(handle), { visibility: Uint8Array.of(visible ? 1 : 0) });
  }

  /** Last rendered instance-buffer upload. Headless and legacy bridges report zeros. */
  getInstanceUploadStats(): InstanceUploadStats {
    if (this.isDisposed()) throw new Error("Scene disposed");
    const stats = this.bridge.instance_upload_stats?.();
    return { changedInstances: stats?.[0] ?? 0, uploadedBytes: stats?.[1] ?? 0, writes: stats?.[2] ?? 0 };
  }

  /**
   * Opt into copying long shifted instance runs on the GPU. Preserves draw
   * order. Returns false when unsupported. Measure host traffic and copies
   * separately before enabling this for a dynamic scene.
   */
  setInstanceRelocation(enabled: boolean): boolean {
    if (this.isDisposed()) throw new Error("Scene disposed");
    return this.bridge.set_instance_relocation?.(enabled) ?? false;
  }

  /** Last rendered instance-buffer copies, excluding host writes. */
  getInstanceCopyStats(): InstanceCopyStats {
    if (this.isDisposed()) throw new Error("Scene disposed");
    const stats = this.bridge.instance_copy_stats?.();
    return { relocatedInstances: stats?.[0] ?? 0, copiedBytes: stats?.[1] ?? 0, copies: stats?.[2] ?? 0 };
  }

  loadOgreMaterialScript(script: string): number {
    return this.bridge.load_ogre_material_script(script);
  }

  loadOgreMeshXml(xml: string): number {
    return this.bridge.load_ogre_mesh_xml(xml);
  }

  /** Import explicitly managed XML submeshes. Their handles belong to this scene only. */
  loadOgreMeshXmlHandles(xml: string): readonly MeshHandle[] {
    if (this.isDisposed()) throw new Error("Scene disposed");
    if (!this.bridge.load_managed_mesh_xml) throw new Error("Managed mesh import unavailable");
    return Array.from(this.bridge.load_managed_mesh_xml(xml), id => this.rootNode.registerMesh(id));
  }

  /** Release only an unreferenced managed mesh. Shared or stale handles return false. */
  releaseMesh(mesh: MeshHandle): boolean {
    if (this.isDisposed() || !this.rootNode.ownsMesh(mesh) || !this.bridge.release_managed_mesh?.(mesh.id)) {
      return false;
    }
    this.rootNode.unregisterMesh(mesh);
    return true;
  }

  /** Replace an unreferenced managed mesh atomically. Invalid input leaves the old handle live. */
  replaceMesh(mesh: MeshHandle, xml: string): MeshHandle {
    if (this.isDisposed() || !this.rootNode.ownsMesh(mesh)) throw new Error("Invalid or expired mesh handle");
    if (!this.bridge.replace_managed_mesh_xml) throw new Error("Managed mesh replacement unavailable");
    this.bridge.replace_managed_mesh_xml(mesh.id, xml);
    return this.rootNode.registerMesh(mesh.id);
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
    this.assertParent(parent);
    return this.bridge.load_ogre_dotscene_xml(parent.handle, xml);
  }

  loadGltf(bytes: Uint8Array, parent: SceneNode = this.rootNode): number {
    this.assertParent(parent);
    const meshCount = this.bridge.instantiate_gltf_bytes(parent.handle, bytes);
    // This synchronous API does not decode embedded images. Do not leave its
    // pending queue to be consumed by a later asynchronous import.
    this.bridge.clear_pending_embedded_images();
    return meshCount;
  }

  /**
   * Configures the engine-wide cumulative resident asset budget (in bytes) enforced across repeated
   * and parallel asset imports inside the WASM core.
   */
  setResidentAssetBudgetBytes(maxBytes: number): void {
    this.bridge.set_resident_asset_budget_bytes?.(maxBytes);
  }

  /** Returns the currently accounted cumulative resident asset bytes in the engine instance. */
  getResidentAssetBytes(): number {
    return this.bridge.resident_asset_bytes?.() ?? 0;
  }

  /** Returns the currently resident decoded RGBA texture bytes held in live texture slots. */
  getResidentDecodedTextureBytes(): number {
    if (typeof this.bridge.resident_decoded_texture_bytes === "function") {
      return this.bridge.resident_decoded_texture_bytes();
    }
    return this.fallbackResidentDecodedTextureBytes;
  }

  /** Returns the number of live (non-tombstoned) meshes in the engine pool. */
  getActiveMeshCount(): number {
    return this.bridge.active_mesh_count?.() ?? 0;
  }

  /** Returns the number of live (non-tombstoned) textures in the engine pool. */
  getActiveTextureCount(): number {
    return this.bridge.active_texture_count?.() ?? 0;
  }

  /** Destroys a scene node and its entire descendant subtree (including attached entities). */
  destroyNodeSubtree(nodeHandle: bigint): number {
    if (this.isDisposed() || nodeHandle === this.rootNode.handle) return 0;
    const removed = this.bridge.destroy_node_subtree?.(nodeHandle) ?? 0;
    if (removed > 0) this.rootNode.invalidateSubtree(nodeHandle);
    return removed;
  }

  private getCurrentCommittedAndInFlightTextureBytes(): number {
    const committed =
      typeof this.bridge.resident_decoded_texture_bytes === "function"
        ? this.bridge.resident_decoded_texture_bytes()
        : this.fallbackResidentDecodedTextureBytes;
    return committed + this.inFlightDecodedTextureBytes;
  }

  /**
   * Loads a `.glb` asset and automatically decodes all embedded PNG/JPEG/WebP/GIF textures via
   * native browser `createImageBitmap`, uploading them directly to their reserved GPU texture slots.
   *
   * Safe for concurrent `Promise.all` calls: drains and clears the WASM pending-image queue and
   * spawned root node handles synchronously before yielding to async image decoding.
   * Enforces fail-closed header validation for supported image formats, per-dimension/pixel caps,
   * an engine-wide shared decoded texture residency budget, and automatic subtree rollback on
   * strict texture failure (unless `rollbackOnTextureError: false`).
   */
  async loadGltfWithTextures(
    bytes: Uint8Array,
    parent: SceneNode = this.rootNode,
    options: GltfTextureLoadOptions = {}
  ): Promise<number> {
    const result = await this.loadGltfWithTexturesDetailed(bytes, parent, options);
    return result.meshCount;
  }

  /**
   * Structured variant of `loadGltfWithTextures` returning explicit uploaded/failed texture outcomes,
   * spawned root handles, and rollback status.
   */
  async loadGltfWithTexturesDetailed(
    bytes: Uint8Array,
    parent: SceneNode = this.rootNode,
    options: GltfTextureLoadOptions = {}
  ): Promise<GltfTextureLoadResult> {
    if (this.isDisposed()) {
      throw new Error("Cannot load glTF asset into a disposed OgreRoot");
    }

    this.assertParent(parent);
    const maxTexturePixels = options.maxDecodedTexturePixels ?? 4096 * 4096;
    const maxTextureDimension = options.maxTextureDimension ?? 4096;
    const maxTotalDecodedBytes = options.maxTotalDecodedTextureBytes ?? 128 * 1024 * 1024;
    const shouldRollbackOnFailure =
      options.rollbackOnTextureError ?? Boolean(options.strictTextures);

    // Async loads own only the queue produced by their synchronous instantiation.
    // Discard any previously abandoned queue (e.g. low-level bridge use).
    this.bridge.clear_pending_embedded_images();
    const meshCount = this.bridge.instantiate_gltf_bytes(parent.handle, bytes);
    const importId = this.bridge.take_last_gltf_import_id?.() ?? 0n;
    const spawnedRootNodes = Array.from(
      this.bridge.take_last_gltf_spawned_root_nodes?.() ?? []
    );
    const batch: DrainedEmbeddedImage[] = [];
    const uploadedTextureIds: number[] = [];
    const failedTextures: { textureId: number; error: unknown }[] = [];
    let fallbackImportDecodedBytes = 0;
    const hasNativeTexResidency =
      typeof this.bridge.resident_decoded_texture_bytes === "function";

    let rollbackAttempted = false;
    const rollbackSpawnedImport = (): boolean => {
      if (rollbackAttempted || this.isDisposed()) {
        return false;
      }
      rollbackAttempted = true;
      if (importId > 0n && typeof this.bridge.rollback_gltf_import === "function") {
        const reclaimed = this.bridge.rollback_gltf_import(importId);
        if (!hasNativeTexResidency && fallbackImportDecodedBytes > 0) {
          this.fallbackResidentDecodedTextureBytes = Math.max(
            0,
            this.fallbackResidentDecodedTextureBytes - fallbackImportDecodedBytes
          );
          fallbackImportDecodedBytes = 0;
        }
        return reclaimed > 0 || spawnedRootNodes.length === 0;
      }
      let anyRemoved = false;
      for (const rootHandle of spawnedRootNodes) {
        const removed = this.destroyNodeSubtree(rootHandle);
        if (removed > 0) {
          anyRemoved = true;
        }
      }
      if (!hasNativeTexResidency && fallbackImportDecodedBytes > 0) {
        this.fallbackResidentDecodedTextureBytes = Math.max(
          0,
          this.fallbackResidentDecodedTextureBytes - fallbackImportDecodedBytes
        );
        fallbackImportDecodedBytes = 0;
      }
      return anyRemoved || spawnedRootNodes.length === 0;
    };

    try {
      const pending = this.bridge.pending_embedded_image_count();
      try {
        for (let i = 0; i < pending; i++) {
          const meta = this.bridge.pending_embedded_image_meta(i);
          const firstSep = meta.indexOf("|");
          const lastSep = meta.lastIndexOf("|");
          if (firstSep < 0 || lastSep <= firstSep) {
            const err = new Error(`Malformed embedded image metadata at index ${i}: '${meta}'`);
            failedTextures.push({ textureId: -1, error: err });
            continue;
          }
          const texId = Number(meta.slice(0, firstSep));
          const mime = meta.slice(firstSep + 1, lastSep);
          const srgb = meta.slice(lastSep + 1) !== "0";
          const encoded = this.bridge.pending_embedded_image_bytes(i);
          if (!Number.isSafeInteger(texId) || texId < 0 || encoded.byteLength === 0) {
            const safeTexId = Number.isSafeInteger(texId) && texId >= 0 ? texId : -1;
            const err = new Error(
              `Empty or invalid embedded image entry for texture #${safeTexId}`
            );
            failedTextures.push({ textureId: safeTexId, error: err });
            continue;
          }
          batch.push({ texId, mime, srgb, encoded: new Uint8Array(encoded) });
        }
      } finally {
        // Drain synchronously before yielding. In particular, never invoke
        // user callbacks while the shared WASM queue is still populated.
        this.bridge.clear_pending_embedded_images();
      }

      const canDecode =
        typeof createImageBitmap === "function" &&
        (typeof document !== "undefined" || typeof OffscreenCanvas !== "undefined");

      if (batch.length > 0 && !canDecode) {
        const unavailableErr = new Error(
          "Embedded glTF texture decoding is unavailable in this runtime (missing createImageBitmap or Canvas2D)"
        );
        for (const item of batch) {
          failedTextures.push({ textureId: item.texId, error: unavailableErr });
        }
      } else {
        for (const item of batch) {
          if (this.isDisposed()) {
            throw new Error("glTF texture loading aborted because OgreRoot was disposed");
          }
          let reservedBytes = 0;
          try {
            const preflight = probeEncodedImageDimensions(item.encoded);
            if (!preflight) {
              if (isKnownProbedImageFormat(item.mime, item.encoded)) {
                throw new Error(
                  `Corrupt or truncated image header for texture #${item.texId} (${item.mime || "known image format"}); rejected before decode`
                );
              }
              if (!options.allowUnknownImageFormats) {
                throw new Error(
                  `Unsupported or unprobed image format for texture #${item.texId} (${item.mime || "unknown"}); rejected before decode (set allowUnknownImageFormats: true to opt in)`
                );
              }
            }
            if (preflight) {
              const prePixels = preflight.width * preflight.height;
              const preBytes = prePixels * 4;
              if (
                preflight.width <= 0 ||
                preflight.height <= 0 ||
                preflight.width > maxTextureDimension ||
                preflight.height > maxTextureDimension ||
                prePixels > maxTexturePixels ||
                this.getCurrentCommittedAndInFlightTextureBytes() + preBytes > maxTotalDecodedBytes
              ) {
                throw new Error(
                  `Encoded texture #${item.texId} header (${preflight.width}x${preflight.height}, ${preBytes} decoded bytes) exceeds decoded pixel budget before decode`
                );
              }
              // Reserve bytes across concurrent decodes before awaiting browser image decoding.
              this.inFlightDecodedTextureBytes += preBytes;
              reservedBytes = preBytes;
            }
            const safeCopy = new Uint8Array(item.encoded);
            const blob = new Blob([safeCopy], { type: item.mime || "image/png" });
            const bitmap = await createImageBitmap(blob);
            try {
              if (this.isDisposed()) {
                throw new Error("glTF texture loading aborted because OgreRoot was disposed");
              }
              const pixels = bitmap.width * bitmap.height;
              const decodedBytes = pixels * 4;
              const totalAfterReplace =
                this.getCurrentCommittedAndInFlightTextureBytes() - reservedBytes + decodedBytes;
              if (
                bitmap.width <= 0 ||
                bitmap.height <= 0 ||
                bitmap.width > maxTextureDimension ||
                bitmap.height > maxTextureDimension ||
                pixels > maxTexturePixels ||
                totalAfterReplace > maxTotalDecodedBytes
              ) {
                throw new Error(
                  `Decoded texture #${item.texId} (${bitmap.width}x${bitmap.height}, ${decodedBytes} bytes) exceeds decoded pixel budget`
                );
              }
              const rgba = this.readImageBitmapRgba(bitmap);
              if (!rgba) {
                throw new Error(`Failed to extract RGBA pixels for texture #${item.texId}`);
              }
              if (importId > 0n) {
                if (typeof this.bridge.replace_gltf_import_texture_rgba !== "function") {
                  // v1.0.6 WASM has reusable slots but lacks this ownership guard.
                  // Refuse mixed-version unsafe uploads instead of falling back.
                  throw new Error("glTF import ownership guard unavailable; upgrade the WASM bundle");
                }
                this.bridge.replace_gltf_import_texture_rgba(
                  importId,
                  item.texId,
                  bitmap.width,
                  bitmap.height,
                  rgba,
                  item.srgb
                );
              } else {
                // Legacy bridges without import identities never reclaimed/reused slots.
                this.bridge.replace_texture_rgba(item.texId, bitmap.width, bitmap.height, rgba, item.srgb);
              }
              if (reservedBytes > 0) {
                this.inFlightDecodedTextureBytes = Math.max(
                  0,
                  this.inFlightDecodedTextureBytes - reservedBytes
                );
                reservedBytes = 0;
              }
              if (!hasNativeTexResidency) {
                this.fallbackResidentDecodedTextureBytes += decodedBytes;
                fallbackImportDecodedBytes += decodedBytes;
              }
              uploadedTextureIds.push(item.texId);
            } finally {
              bitmap.close();
            }
          } catch (err) {
            if (reservedBytes > 0) {
              this.inFlightDecodedTextureBytes = Math.max(
                0,
                this.inFlightDecodedTextureBytes - reservedBytes
              );
              reservedBytes = 0;
            }
            if (this.isDisposed()) {
              throw err instanceof Error
                ? err
                : new Error("glTF texture loading aborted because OgreRoot was disposed");
            }
            failedTextures.push({ textureId: item.texId, error: err });
          }
        }
      }
    } catch (err) {
      // Unexpected bridge/decoder exceptions must not bypass strict cleanup.
      if (shouldRollbackOnFailure) {
        rollbackSpawnedImport();
      }
      throw err;
    }

    let rolledBack = false;
    if (failedTextures.length > 0 && shouldRollbackOnFailure) {
      rolledBack = rollbackSpawnedImport();
    }

    // Call external code only once the engine transaction has finished.
    // A throwing callback cannot prevent rollback or corrupt the shared queue.
    for (const failure of failedTextures) {
      options.onTextureError?.(failure.textureId, failure.error);
    }

    if (failedTextures.length > 0 && options.strictTextures) {
      const summary = failedTextures
        .map(
          (d) =>
            `#${d.textureId} (${d.error instanceof Error ? d.error.message : String(d.error)})`
        )
        .join(", ");
      throw new Error(`Failed to decode embedded glTF textures: ${summary}`);
    }

    return {
      meshCount,
      uploadedTextureIds,
      failedTextures,
      rolledBack,
      spawnedRootNodes,
    };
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
    this.assertParent(parent);
    return this.bridge.spawn_instanced_grid(parent.handle, side, spacing, materialId);
  }

  spawnSkinnedBeam(
    x: number,
    y: number,
    z: number,
    materialId = 0,
    parent: SceneNode = this.rootNode
  ): SceneNode {
    this.assertParent(parent);
    const handle = this.bridge.spawn_skinned_beam(parent.handle, x, y, z, materialId);
    return new SceneNode(this.bridge, handle, "SkinnedBeamNode", parent);
  }

  playAnimation(clipIndex: number, blendDurationSec = 0.35): boolean {
    return this.bridge.play_animation(clipIndex, blendDurationSec);
  }

  getSkeletonCount(): number {
    return this.bridge.skeleton_count();
  }

  /**
   * Switches or cross-fades a single skeleton (`skinSlot` is 1-based) to `clipIndex`.
   */
  playSkeletonAnimation(skinSlot: number, clipIndex: number, blendDurationSec = 0.35): boolean {
    return this.bridge.play_skeleton_animation(skinSlot, clipIndex, blendDurationSec);
  }

  /**
   * Sample the active looping clips at an absolute time, cancel cross-fades and update palettes
   * immediately. Omit the 1-based slot to seek every live skeleton. Returns the joint count.
   */
  seekAnimation(timeSec: number, skinSlot?: number): number {
    if (!Number.isFinite(Math.fround(timeSec)) || timeSec < 0) {
      throw new RangeError("Animation time must be finite and non-negative");
    }
    if (skinSlot !== undefined) this.checkSkinSlot(skinSlot);
    if (!this.bridge.seek_animation) throw new Error("This bridge does not support animation seeking");
    return this.bridge.seek_animation(timeSec, skinSlot);
  }

  /** Copy column-major skin matrices for diagnostics. Missing or deleted slots return an empty array. */
  getSkinMatrices(skinSlot: number): Float32Array {
    this.checkSkinSlot(skinSlot);
    if (!this.bridge.skin_matrices) throw new Error("This bridge does not support reading skin matrices");
    return this.bridge.skin_matrices(skinSlot);
  }

  private checkSkinSlot(skinSlot: number): void {
    if (!Number.isInteger(skinSlot) || skinSlot < 1 || skinSlot > 0xffffffff) {
      throw new RangeError("A skin slot must be a positive 32-bit integer");
    }
  }

  stepAnimation(dtSec: number): number {
    return this.bridge.step_animation(dtSec);
  }

  loadKtx2Texture(name: string, bytes: Uint8Array): number {
    return this.bridge.load_ktx2_texture(name, bytes);
  }

  /** Replace query metadata independently of entity visibility. */
  setEntityQuery(entity: bigint, { mask = 1, id = "" }: EntityQuery): void {
    if (this.isDisposed()) throw new Error("Scene disposed");
    if (!this.bridge.set_entity_query) throw new Error("Entity queries require a newer bridge");
    if (!Number.isInteger(mask) || mask < 0 || mask > 0xffffffff || typeof id !== "string") {
      throw new RangeError("Expected a uint32 layer mask and a string ID");
    }
    if (entity < 0n || entity > 0xffffffffffffffffn || !this.bridge.set_entity_query(entity, mask, id)) {
      throw new Error("Invalid or expired entity handle");
    }
  }

  /**
   * Query triangles in the last completed frame at canvas-local CSS coordinates.
   * Returns one contact per entity, ordered by depth. Distance is measured from
   * the near-plane ray origin. Skinned meshes use their undeformed vertices.
   */
  pickEntitiesAtScreen(x: number, y: number, options: ScreenPickOptions = {}): ScreenPickHit[] {
    if (this.isDisposed()) return [];
    if (!this.bridge.pick_entities_at_screen) throw new Error("Screen picking requires a newer bridge");
    const latest = this.currentFrame();
    if (!latest) return [];
    const { frame = latest, mask = 0xffffffff, limit = 32, radius = 0 } = options;
    if (!latest.sameFrame(frame)) return [];
    if (![x, y, radius].every(Number.isFinite) || radius < 0 ||
        ![mask, limit].every(v => Number.isInteger(v) && v >= 0 && v <= 0xffffffff)) {
      throw new RangeError("Expected finite coordinates, nonnegative radius and uint32 mask and limit");
    }
    const { cssWidth, cssHeight } = frame.viewport;
    const raw = this.bridge.pick_entities_at_screen(x, y, cssWidth, cssHeight, radius, mask, limit);
    const hits = JSON.parse(raw) as (Omit<ScreenPickHit, "entity" | "entityHandle" | "frameId"> & {entity: string})[];
    return hits.map(hit => {
      const entity = BigInt(hit.entity);
      return { ...hit, entity, entityHandle: entity, id: hit.id || hit.entity, frameId: frame.frameId };
    });
  }

  /** Legacy single-hit query takes normalized canvas coordinates. */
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
    this.assertParent(node);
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

/**
 * Identifies whether an embedded image declares (or begins with the magic signature of) one of
 * the formats validated fail-closed by `probeEncodedImageDimensions`.
 */
function isKnownProbedImageFormat(mime: string, bytes: Uint8Array): boolean {
  const m = mime.trim().toLowerCase();
  if (
    m === "image/png" ||
    m === "image/jpeg" ||
    m === "image/jpg" ||
    m === "image/webp" ||
    m === "image/gif"
  ) {
    return true;
  }
  if (bytes.byteLength >= 4) {
    // PNG magic
    if (bytes[0] === 0x89 && bytes[1] === 0x50 && bytes[2] === 0x4e && bytes[3] === 0x47) {
      return true;
    }
    // JPEG SOI
    if (bytes[0] === 0xff && bytes[1] === 0xd8) {
      return true;
    }
    // GIF magic
    if (bytes[0] === 0x47 && bytes[1] === 0x49 && bytes[2] === 0x46 && bytes[3] === 0x38) {
      return true;
    }
    // WebP RIFF....WEBP
    if (
      bytes.byteLength >= 12 &&
      bytes[0] === 0x52 &&
      bytes[1] === 0x49 &&
      bytes[2] === 0x46 &&
      bytes[3] === 0x46 &&
      bytes[8] === 0x57 &&
      bytes[9] === 0x45 &&
      bytes[10] === 0x42 &&
      bytes[11] === 0x50
    ) {
      return true;
    }
  }
  return false;
}

/**
 * Lightweight pre-decode image header dimension probe (PNG, JPEG, WebP, GIF)
 * used to reject decompression bombs before `createImageBitmap` allocates pixels.
 */
function probeEncodedImageDimensions(
  bytes: Uint8Array
): { width: number; height: number } | null {
  const len = bytes.byteLength;
  if (len < 10) return null;
  const view = new DataView(bytes.buffer, bytes.byteOffset, len);

  // PNG: 8-byte signature + IHDR chunk (width @ 16, height @ 20)
  if (
    len >= 24 &&
    bytes[0] === 0x89 &&
    bytes[1] === 0x50 &&
    bytes[2] === 0x4e &&
    bytes[3] === 0x47 &&
    bytes[4] === 0x0d &&
    bytes[5] === 0x0a &&
    bytes[6] === 0x1a &&
    bytes[7] === 0x0a &&
    bytes[12] === 0x49 &&
    bytes[13] === 0x48 &&
    bytes[14] === 0x44 &&
    bytes[15] === 0x52
  ) {
    return { width: view.getUint32(16, false), height: view.getUint32(20, false) };
  }

  // GIF87a / GIF89a
  if (
    bytes[0] === 0x47 &&
    bytes[1] === 0x49 &&
    bytes[2] === 0x46 &&
    bytes[3] === 0x38 &&
    (bytes[4] === 0x37 || bytes[4] === 0x39) &&
    bytes[5] === 0x61
  ) {
    return { width: view.getUint16(6, true), height: view.getUint16(8, true) };
  }

  // WebP: RIFF....WEBP (VP8X / VP8L / VP8 )
  if (
    len >= 30 &&
    bytes[0] === 0x52 &&
    bytes[1] === 0x49 &&
    bytes[2] === 0x46 &&
    bytes[3] === 0x46 &&
    bytes[8] === 0x57 &&
    bytes[9] === 0x45 &&
    bytes[10] === 0x42 &&
    bytes[11] === 0x50 &&
    bytes[12] === 0x56 &&
    bytes[13] === 0x50 &&
    bytes[14] === 0x38
  ) {
    if (bytes[15] === 0x58) {
      // VP8X
      const width = 1 + (bytes[24]! | (bytes[25]! << 8) | (bytes[26]! << 16));
      const height = 1 + (bytes[27]! | (bytes[28]! << 8) | (bytes[29]! << 16));
      return { width, height };
    }
    if (bytes[15] === 0x4c && bytes[20] === 0x2f) {
      // VP8L
      const b0 = bytes[21]!;
      const b1 = bytes[22]!;
      const b2 = bytes[23]!;
      const b3 = bytes[24]!;
      const width = 1 + (b0 | ((b1 & 0x3f) << 8));
      const height = 1 + (((b1 & 0xc0) >> 6) | (b2 << 2) | ((b3 & 0x0f) << 10));
      return { width, height };
    }
    if (bytes[15] === 0x20 && bytes[23] === 0x9d && bytes[24] === 0x01 && bytes[25] === 0x2a) {
      // VP8 lossy
      const width = view.getUint16(26, true) & 0x3fff;
      const height = view.getUint16(28, true) & 0x3fff;
      return { width, height };
    }
  }

  // JPEG: SOI (FF D8) followed by SOFn marker segments
  if (bytes[0] === 0xff && bytes[1] === 0xd8) {
    let offset = 2;
    while (offset + 4 <= len) {
      while (offset < len && bytes[offset] === 0xff) {
        offset++;
      }
      if (offset >= len) break;
      const marker = bytes[offset]!;
      offset++;
      if (marker === 0xd9 || marker === 0xda) break; // EOI or SOS
      if (marker === 0x01 || (marker >= 0xd0 && marker <= 0xd8)) continue;
      if (offset + 2 > len) break;
      const segLen = view.getUint16(offset, false);
      if (segLen < 2 || offset + segLen > len) break;
      const isSof =
        (marker >= 0xc0 && marker <= 0xc3) ||
        (marker >= 0xc5 && marker <= 0xc7) ||
        (marker >= 0xc9 && marker <= 0xcb) ||
        (marker >= 0xcd && marker <= 0xcf);
      if (isSof && segLen >= 7) {
        return {
          height: view.getUint16(offset + 3, false),
          width: view.getUint16(offset + 5, false),
        };
      }
      offset += segLen;
    }
  }

  return null;
}
