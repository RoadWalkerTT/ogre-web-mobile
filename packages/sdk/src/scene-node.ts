import type { MeshHandle, WasmEngineBridge } from "./types.js";

/**
 * Classic OGRE Entity proxy backed by a generational handle in the Rust core.
 */
export class Entity {
  readonly handle: bigint;
  readonly name: string;
  readonly meshId: number;
  readonly materialId: number;

  get isAlive(): boolean { return this.owner?.isAlive ?? true; }

  constructor(handle: bigint, name: string, meshId: number, materialId: number,
    private readonly owner?: SceneNode) {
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

  private registry: Map<bigint, SceneNode> | undefined;
  private meshes: Map<number, MeshHandle> | undefined;
  private parent: SceneNode | undefined;

  constructor(bridge: WasmEngineBridge, handle: bigint, name: string, parent?: SceneNode) {
    this.bridge = bridge;
    this.handle = handle;
    this.name = name;
    this.parent = parent;
    this.registry = parent?.registry ?? new Map();
    this.meshes = parent?.meshes ?? new Map();
    this.registry.set(handle, this);
    parent?.children.push(this);
  }

  get isAlive(): boolean { return Boolean(this.registry); }

  private assertAlive(): void {
    if (!this.registry) throw new Error("Invalid or expired scene node");
  }

  /** @internal Node numbers can overlap between independent scenes. */
  ownsNode(node: SceneNode): boolean {
    return this.registry?.get(node.handle) === node;
  }

  /** @internal Called only after the native subtree has been destroyed. */
  invalidateSubtree(handle: bigint): void {
    const registry = this.registry;
    if (!registry) return;
    const node = registry.get(handle);
    if (!node) return;
    if (node.parent) {
      const siblings = node.parent.children;
      const i = siblings.indexOf(node);
      if (i >= 0) siblings.splice(i, 1);
    } else {
      this.meshes?.clear();
    }
    // Iterative so deeply nested user scenes cannot overflow the JS stack.
    const pending = [node];
    while (pending.length) {
      const current = pending.pop()!;
      registry.delete(current.handle);
      current.registry = undefined;
      current.meshes = undefined;
      current.parent = undefined;
      for (const child of current.children) pending.push(child);
      current.children.length = 0;
    }
  }

  /** @internal Identity, including the owning scene, survives reuse of a numeric mesh slot. */
  registerMesh(id: number): MeshHandle {
    this.assertAlive();
    const mesh = Object.freeze({ id });
    this.meshes!.set(id, mesh);
    return mesh;
  }

  /** @internal */
  ownsMesh(mesh: MeshHandle): boolean {
    return this.meshes?.get(mesh.id) === mesh;
  }

  /** @internal */
  unregisterMesh(mesh: MeshHandle): void {
    if (this.ownsMesh(mesh)) this.meshes?.delete(mesh.id);
  }

  createChildSceneNode(name: string): SceneNode {
    this.assertAlive();
    const childHandle = this.bridge.create_child_scene_node(this.handle, name);
    return new SceneNode(this.bridge, childHandle, name, this);
  }

  // Every write still reaches the bridge, even after physics or batched
  // edits. Preserve the conventional setters for legacy bridges and their
  // detailed invalid-handle errors.
  setPosition(x: number, y: number, z: number): this {
    this.assertAlive();
    if (!this.bridge.try_set_node_component?.(this.handle, 0, x, y, z)) {
      this.bridge.set_node_position(this.handle, x, y, z);
    }
    return this;
  }

  translate(dx: number, dy: number, dz: number): this {
    this.assertAlive();
    this.bridge.translate_node(this.handle, dx, dy, dz);
    return this;
  }

  setRotationEuler(pitchRad: number, yawRad: number, rollRad: number): this {
    this.assertAlive();
    if (!this.bridge.try_set_node_component?.(this.handle, 1, pitchRad, yawRad, rollRad)) {
      this.bridge.set_node_rotation_euler(this.handle, pitchRad, yawRad, rollRad);
    }
    return this;
  }

  setScale(sx: number, sy: number, sz: number): this {
    this.assertAlive();
    if (!this.bridge.try_set_node_component?.(this.handle, 2, sx, sy, sz)) {
      this.bridge.set_node_scale(this.handle, sx, sy, sz);
    }
    return this;
  }

  attachNewEntity(name: string, mesh: number | MeshHandle = 0, materialId = 0): Entity {
    this.assertAlive();
    if (typeof mesh !== "number" && !this.ownsMesh(mesh)) {
      throw new Error("Invalid or expired mesh handle");
    }
    const meshId = typeof mesh === "number" ? mesh : mesh.id;
    const entityHandle = this.bridge.create_entity_and_attach(
      name,
      meshId,
      materialId,
      this.handle
    );
    return new Entity(entityHandle, name, meshId, materialId, this);
  }

  getChildren(): readonly SceneNode[] {
    return this.children;
  }
}
