import { SceneNode } from "./scene-node.js";
import type { WasmEngineBridge } from "./types.js";

/**
 * Classic OGRE SceneManager facade managing scene hierarchy and asset ingestion.
 */
export class SceneManager {
  readonly name: string;
  private readonly bridge: WasmEngineBridge;
  private readonly rootNode: SceneNode;

  constructor(bridge: WasmEngineBridge, name: string) {
    this.bridge = bridge;
    this.name = name;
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

  /**
   * Decodes a browser ImageBitmap via OffscreenCanvas / 2D Canvas and uploads RGBA8 pixels to GPU
   * without shipping software PNG/JPEG decoders inside WASM.
   */
  uploadImageBitmap(name: string, bitmap: ImageBitmap, srgb = true): number {
    const canvas = document.createElement("canvas");
    canvas.width = bitmap.width;
    canvas.height = bitmap.height;
    const ctx = canvas.getContext("2d");
    if (!ctx) {
      throw new Error("2D canvas context unavailable for ImageBitmap readback");
    }
    ctx.drawImage(bitmap, 0, 0);
    const imgData = ctx.getImageData(0, 0, bitmap.width, bitmap.height);
    return this.uploadTextureRgba(
      name,
      bitmap.width,
      bitmap.height,
      new Uint8Array(imgData.data.buffer),
      srgb
    );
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

  spawnInstancedGrid(
    side: number,
    spacing = 0.75,
    materialId = 0,
    parent: SceneNode = this.rootNode
  ): number {
    return this.bridge.spawn_instanced_grid(parent.handle, side, spacing, materialId);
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
