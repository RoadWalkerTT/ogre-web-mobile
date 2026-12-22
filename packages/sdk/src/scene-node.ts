import type { WasmEngineBridge } from "./types.js";

/**
 * Classic OGRE Entity proxy backed by a generational handle in the Rust core.
 */
export class Entity {
  readonly handle: bigint;
  readonly name: string;
  readonly meshId: number;
  readonly materialId: number;

  constructor(handle: bigint, name: string, meshId: number, materialId: number) {
    this.handle = handle;
    this.name = name;
    this.meshId = meshId;
    this.materialId = materialId;
  }
}

/**
 * Classic OGRE SceneNode API backed by Rust DOD `TransformStorage`.
 */
export class SceneNode {
  readonly handle: bigint;
  readonly name: string;
  private readonly bridge: WasmEngineBridge;
  private readonly children: SceneNode[] = [];

  constructor(bridge: WasmEngineBridge, handle: bigint, name: string) {
    this.bridge = bridge;
    this.handle = handle;
    this.name = name;
  }

  createChildSceneNode(name: string): SceneNode {
    const childHandle = this.bridge.create_child_scene_node(this.handle, name);
    const child = new SceneNode(this.bridge, childHandle, name);
    this.children.push(child);
    return child;
  }

  setPosition(x: number, y: number, z: number): this {
    this.bridge.set_node_position(this.handle, x, y, z);
    return this;
  }

  translate(dx: number, dy: number, dz: number): this {
    this.bridge.translate_node(this.handle, dx, dy, dz);
    return this;
  }

  setRotationEuler(pitchRad: number, yawRad: number, rollRad: number): this {
    this.bridge.set_node_rotation_euler(this.handle, pitchRad, yawRad, rollRad);
    return this;
  }

  setScale(sx: number, sy: number, sz: number): this {
    this.bridge.set_node_scale(this.handle, sx, sy, sz);
    return this;
  }

  attachNewEntity(name: string, meshId = 0, materialId = 0): Entity {
    const entityHandle = this.bridge.create_entity_and_attach(
      name,
      meshId,
      materialId,
      this.handle
    );
    return new Entity(entityHandle, name, meshId, materialId);
  }

  getChildren(): readonly SceneNode[] {
    return this.children;
  }
}
