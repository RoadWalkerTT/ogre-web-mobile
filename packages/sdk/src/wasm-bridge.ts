import type { GraphicsBackend, WasmEngineBridge, WasmModuleExports } from "./types.js";

/**
 * Checks whether the current browser exposes the WebGPU API (`navigator.gpu`).
 */
export function hasBrowserWebGpu(): boolean {
  return (
    typeof navigator !== "undefined" &&
    "gpu" in navigator &&
    (navigator as Navigator & { gpu?: unknown }).gpu !== undefined
  );
}

/**
 * Probes whether the current Window or Worker runtime can acquire an actual WebGPU adapter
 * before touching any Canvas or OffscreenCanvas context.
 */
export async function probeBrowserWebGpuAdapter(): Promise<boolean> {
  if (!hasBrowserWebGpu()) {
    return false;
  }
  try {
    const gpu = (
      navigator as Navigator & {
        gpu?: {
          requestAdapter?: (opts?: { powerPreference?: string }) => Promise<unknown | null>;
        };
      }
    ).gpu;
    if (!gpu || typeof gpu.requestAdapter !== "function") {
      return false;
    }
    const adapter = await gpu.requestAdapter({ powerPreference: "high-performance" });
    if (adapter !== null && adapter !== undefined) {
      return true;
    }
    const fallback = await gpu.requestAdapter();
    return fallback !== null && fallback !== undefined;
  } catch {
    return false;
  }
}

export interface WebBackendLoaderStep {
  readonly backend: "webgpu" | "webgl2";
  readonly load: () => Promise<WasmModuleExports>;
}

/**
 * Shared dual-bundle backend selection policy for both `OgreRoot.create` and `attachOgreWorkerHost`.
 *
 * - `"webgpu"`: strictly requires a live WebGPU adapter and `loadWebGpuWasm` (never silently falls back).
 * - `"webgl2"`: strictly requires `loadWebGlWasm`.
 * - `"auto"`: selects `loadWebGpuWasm` when a WebGPU adapter was probed (with optional `loadWebGlWasm`
 *   secondary fallback), or goes directly to `loadWebGlWasm` without touching WebGPU when unavailable.
 */
export function resolveWebBackendPlan(
  preferred: "auto" | "webgpu" | "webgl2",
  hasWebGpuAdapter: boolean,
  loaders: {
    loadWebGpuWasm?: (() => Promise<WasmModuleExports>) | undefined;
    loadWebGlWasm?: (() => Promise<WasmModuleExports>) | undefined;
  }
): WebBackendLoaderStep[] {
  if (preferred === "webgpu") {
    if (!loaders.loadWebGpuWasm) {
      throw new Error("WebGPU backend requested, but loadWebGpuWasm loader was not provided.");
    }
    if (!hasWebGpuAdapter) {
      throw new Error(
        "WebGPU backend requested, but WebGPU is unavailable or no GPU adapter was found in this browser."
      );
    }
    return [{ backend: "webgpu", load: loaders.loadWebGpuWasm }];
  }

  if (preferred === "webgl2") {
    if (!loaders.loadWebGlWasm) {
      throw new Error("WebGL 2 backend requested, but loadWebGlWasm loader was not provided.");
    }
    return [{ backend: "webgl2", load: loaders.loadWebGlWasm }];
  }

  const plan: WebBackendLoaderStep[] = [];
  if (hasWebGpuAdapter && loaders.loadWebGpuWasm) {
    plan.push({ backend: "webgpu", load: loaders.loadWebGpuWasm });
  }
  if (loaders.loadWebGlWasm) {
    plan.push({ backend: "webgl2", load: loaders.loadWebGlWasm });
  }
  if (plan.length === 0) {
    throw new Error(
      "No compatible GPU backend loader is available (WebGPU adapter unavailable and loadWebGlWasm was not provided)."
    );
  }
  return plan;
}

/**
 * Detects browser graphics capability following OgreWM's WebGPU -> WebGL 2 fallback policy.
 * Note: reports detected capability only; active renderer state is always read from the engine bridge.
 */
export function detectWebGraphicsBackend(
  canvas?: HTMLCanvasElement,
  preferred: "auto" | "webgpu" | "webgl2" = "auto"
): GraphicsBackend {
  if (!canvas) {
    return "headless";
  }

  if ((preferred === "auto" || preferred === "webgpu") && hasBrowserWebGpu()) {
    return "webgpu";
  }

  if (preferred === "webgpu") {
    return "headless";
  }

  const gl2 = canvas.getContext("webgl2");
  if (gl2 !== null) {
    return "webgl2";
  }

  return "headless";
}

export function parseBackendKind(raw: string): GraphicsBackend {
  switch (raw) {
    case "webgpu":
    case "webgl2":
    case "metal":
    case "vulkan":
    case "dx12":
    case "other":
    case "headless":
      return raw;
    default:
      return "other";
  }
}

interface FallbackNode {
  name: string;
  parent: bigint | null;
  position: [number, number, number];
  rotationQuat?: [number, number, number, number];
  rotationEuler: [number, number, number];
  scale: [number, number, number];
}

/**
 * Deterministic in-memory bridge used for unit testing and pre-WASM prototyping.
 * Mirrors the exact handle contract of `crates/ogre-wasm`.
 */
export class InMemoryEngineBridge implements WasmEngineBridge {
  private readonly nodes = new Map<bigint, FallbackNode>();
  private readonly entities = new Map<
    bigint,
    { name: string; meshId: number; materialId: number; nodeRaw: bigint; visible: boolean }
  >();
  private nextNodeId = 1n;
  private nextEntityId = 1n;
  private meshCount = 1;
  private materialCount = 1;
  private textureCount = 2;
  private skeletonCount = 1;
  private lastDrawCalls = 0;
  private lastInstanceCount = 0;
  private cameraPosition: [number, number, number] = [0, 2, 6];
  private cameraTarget: [number, number, number] = [0, 0, 0];
  private nextImportId = 1n;
  private lastImportId = 0n;
  private readonly gltfImports = new Map<bigint, { roots: bigint[]; bytes: number }>();

  constructor(_sceneName: string, _width: number, _height: number) {
    this.nodes.set(0n, {
      name: "RootSceneNode",
      parent: null,
      position: [0, 0, 0],
      rotationEuler: [0, 0, 0],
      scale: [1, 1, 1],
    });
  }

  backend_name(): string {
    return "headless";
  }

  root_scene_node(): bigint {
    return 0n;
  }

  create_child_scene_node(parentRaw: bigint, name: string): bigint {
    if (!this.nodes.has(parentRaw)) {
      throw new Error(`Invalid parent node handle: ${parentRaw.toString()}`);
    }
    const id = this.nextNodeId++;
    this.nodes.set(id, {
      name,
      parent: parentRaw,
      position: [0, 0, 0],
      rotationEuler: [0, 0, 0],
      scale: [1, 1, 1],
    });
    return id;
  }

  set_node_transforms(handles: BigUint64Array, transforms: Float32Array): void {
    if (transforms.length !== handles.length * 10) {
      throw new Error("expected ten TRS floats per node handle");
    }
    // Mirror the WASM batch's all-or-nothing validation in the simulated bridge.
    for (let i = 0; i < handles.length; i++) {
      this.requireNode(handles[i]!);
      const row = transforms.subarray(i * 10, i * 10 + 10);
      const norm2 = Math.fround(row[3]! ** 2 + row[4]! ** 2 + row[5]! ** 2 + row[6]! ** 2);
      if (!row.every(Number.isFinite) || !Number.isFinite(norm2) || norm2 < 2 ** -126) {
        throw new Error(`invalid transform in row ${i}`);
      }
    }
    for (let i = 0; i < handles.length; i++) {
      const node = this.requireNode(handles[i]!);
      const row = transforms.subarray(i * 10, i * 10 + 10);
      const norm = Math.hypot(row[3]!, row[4]!, row[5]!, row[6]!);
      node.position = [row[0]!, row[1]!, row[2]!];
      node.rotationQuat = [row[3]! / norm, row[4]! / norm, row[5]! / norm, row[6]! / norm];
      node.scale = [row[7]!, row[8]!, row[9]!];
    }
  }

  update_instances(
    handles: BigUint64Array,
    transforms: Float32Array,
    euler: boolean,
    materials: Uint32Array,
    visibility: Uint8Array
  ): number {
    const width = euler ? 9 : 10;
    if ((transforms.length && transforms.length !== handles.length * width) ||
        (materials.length && materials.length !== handles.length) ||
        (visibility.length && visibility.length !== handles.length) ||
        materials.some((id) => id >= this.materialCount) ||
        visibility.some((v) => v > 1)) {
      throw new Error("Invalid instance column or material");
    }

    // Prepare every row first so a bad final row cannot partially edit the scene.
    const seen = new Set<bigint>();
    const edits = Array.from(handles, (id, i) => {
      const entity = this.entities.get(id);
      if (!entity) throw new Error("Invalid or expired instance handle");
      const key = transforms.length ? entity.nodeRaw : id;
      if (seen.has(key)) throw new Error("Duplicate instance or node");
      seen.add(key);
      const material = materials[i] ?? entity.materialId;
      const visible = visibility[i] === undefined ? entity.visible : visibility[i] === 1;
      const node = this.requireNode(entity.nodeRaw);
      const pose = transforms.subarray(i * width, (i + 1) * width);
      if (!pose.every(Number.isFinite)) throw new Error("Invalid instance transform");
      const rotation = Array.from(pose.subarray(3, width - 3));
      if (pose.length && !euler) {
        const norm = Math.hypot(...rotation);
        const norm2 = Math.fround(norm * norm);
        if (!Number.isFinite(norm2) || norm2 < 2 ** -126) throw new Error("Invalid instance rotation");
        for (let k = 0; k < rotation.length; k++) rotation[k] = rotation[k]! / norm;
      }
      const oldRotation = node.rotationQuat ?? (euler ? node.rotationEuler : [0, 0, 0, 1]);
      const moved = pose.length > 0 && (
        node.position.some((n, k) => n !== pose[k]) ||
        node.scale.some((n, k) => n !== pose[width - 3 + k]) ||
        oldRotation.length !== rotation.length || oldRotation.some((n, k) => n !== rotation[k]) ||
        (!euler && !node.rotationQuat && node.rotationEuler.some((n) => n !== 0))
      );
      return () => {
        const dirty = moved || visible !== entity.visible || material !== entity.materialId;
        entity.visible = visible;
        entity.materialId = material;
        if (moved) {
          node.position = [pose[0]!, pose[1]!, pose[2]!];
          node.scale = [pose[width - 3]!, pose[width - 2]!, pose[width - 1]!];
          if (euler) this.set_node_rotation_euler(entity.nodeRaw, pose[3]!, pose[4]!, pose[5]!);
          else node.rotationQuat = [rotation[0]!, rotation[1]!, rotation[2]!, rotation[3]!];
        }
        return Number(dirty);
      };
    });
    return edits.reduce((count, apply) => count + apply(), 0);
  }

  set_node_position(nodeRaw: bigint, x: number, y: number, z: number): void {
    const node = this.requireNode(nodeRaw);
    node.position = [x, y, z];
  }

  translate_node(nodeRaw: bigint, dx: number, dy: number, dz: number): void {
    const node = this.requireNode(nodeRaw);
    node.position = [node.position[0] + dx, node.position[1] + dy, node.position[2] + dz];
  }

  set_node_rotation_euler(
    nodeRaw: bigint,
    pitchRad: number,
    yawRad: number,
    rollRad: number
  ): void {
    const node = this.requireNode(nodeRaw);
    delete node.rotationQuat;
    node.rotationEuler = [pitchRad, yawRad, rollRad];
  }

  set_node_scale(nodeRaw: bigint, sx: number, sy: number, sz: number): void {
    const node = this.requireNode(nodeRaw);
    node.scale = [sx, sy, sz];
  }

  set_camera_position(x: number, y: number, z: number): void {
    this.cameraPosition = [x, y, z];
  }

  set_camera_target(x: number, y: number, z: number): void {
    this.cameraTarget = [x, y, z];
  }

  // Simulated mode only validates rendering parameters.
  set_camera_perspective(fov: number, near: number, far: number, dx: number, dy: number): boolean {
    return [fov, near, far, dx, dy].every((n) => Number.isFinite(Math.fround(n))) &&
      Math.fround(fov) > 0 && Math.fround(fov) < Math.PI &&
      Math.fround(near) > 0 && Math.fround(near) < Math.fround(far);
  }

  set_lights_packed(data: Float32Array): boolean {
    if (data.length % 8 !== 0 || data.length > 32 || !data.every(Number.isFinite)) return false;
    for (let i = 0; i < data.length; i += 8) {
      if (data.subarray(i + 3, i + 8).some((n) => n < 0)) return false;
      if (data[i + 7] === 0 && data[i + 6]! > 0 && data.subarray(i, i + 3).every((n) => n === 0)) {
        return false;
      }
    }
    return true;
  }

  set_ambient_light(r: number, g: number, b: number): boolean {
    return [r, g, b].every((n) => Number.isFinite(Math.fround(n)) && n >= 0);
  }

  set_clear_color(_r: number, _g: number, _b: number, _a: number): void {
    // No-op in headless fallback mode.
  }

  set_compositor_params(
    _shadowsEnabled: boolean,
    _toneMappingEnabled: boolean,
    _exposure: number,
    _bloomIntensity: number,
    _fxaaEnabled: boolean,
    _iblIntensity: number,
    _environmentPreset: number
  ): void {
    // No-op in headless fallback mode.
  }

  set_compositor_v2(
    _skyboxEnabled: boolean,
    _skyboxRoughness: number,
    _msaaSamples: number
  ): void {
    // No-op in headless fallback mode.
  }

  set_gpu_profiling_enabled(_enabled: boolean): boolean {
    return false;
  }

  gpu_timings(): Float64Array {
    return new Float64Array(0);
  }

  active_msaa_samples(): number {
    return 1;
  }

  upload_texture_rgba(
    _name: string,
    width: number,
    height: number,
    rgbaBytes: Uint8Array,
    _srgb: boolean
  ): number {
    if (width <= 0 || height <= 0 || rgbaBytes.byteLength < width * height * 4) {
      throw new Error("Invalid RGBA texture buffer");
    }
    return this.textureCount++;
  }

  bind_material_textures(
    _materialId: number,
    _albedoTex: number,
    _normalTex: number,
    _ormTex: number,
    _emissiveTex: number
  ): void {
    // No-op in headless fallback mode.
  }

  load_ogre_binary_mesh(bytes: Uint8Array): number {
    if (bytes.byteLength < 10) {
      throw new Error("Invalid OGRE binary .mesh buffer");
    }
    return 1;
  }

  create_entity_and_attach(
    name: string,
    meshId: number,
    materialId: number,
    nodeRaw: bigint
  ): bigint {
    this.requireNode(nodeRaw);
    const id = this.nextEntityId++;
    this.entities.set(id, { name, meshId, materialId, nodeRaw, visible: true });
    return id;
  }

  set_entity_material(entityRaw: bigint, materialId: number): void {
    const ent = this.entities.get(entityRaw);
    if (!ent) {
      throw new Error(`Invalid entity handle: ${entityRaw.toString()}`);
    }
    ent.materialId = materialId;
  }

  load_ogre_material_script(script: string): number {
    const matches = script.match(/^\s*material\s+\S+/gm);
    const parsedCount = matches ? matches.length : 0;
    this.materialCount += parsedCount;
    return parsedCount;
  }

  load_ogre_mesh_xml(xml: string): number {
    const matches = xml.match(/<submesh\b/g);
    return matches ? matches.length : 0;
  }

  load_ogre_dotscene_xml(parentRaw: bigint, xml: string): number {
    const matches = xml.match(/<node\b/g);
    const count = matches ? matches.length : 0;
    for (let i = 0; i < count; i++) {
      const node = this.create_child_scene_node(parentRaw, `DotSceneNode_${i}`);
      this.create_entity_and_attach(`DotSceneEntity_${i}`, 0, 0, node);
    }
    return count;
  }

  load_gltf_bytes(bytes: Uint8Array): number {
    return this.instantiate_gltf_bytes(0n, bytes);
  }

  instantiate_gltf_bytes(parentRaw: bigint, bytes: Uint8Array): number {
    if (bytes.byteLength < 12) {
      throw new Error("Invalid glTF/GLB buffer: payload shorter than 12-byte header");
    }
    if (this.residentBytes + bytes.byteLength > this.maxResidentBytes) {
      throw new Error(
        `engine resident asset budget exceeded (${this.residentBytes + bytes.byteLength} > ${this.maxResidentBytes} bytes)`
      );
    }
    const node = this.create_child_scene_node(parentRaw, "GltfRoot");
    this.create_entity_and_attach("GltfMesh", 0, 0, node);
    this.lastSpawnedGltfRoots = [node];
    const id = this.nextImportId++;
    this.lastImportId = id;
    this.residentBytes += bytes.byteLength;
    this.gltfImports.set(id, { roots: [node], bytes: bytes.byteLength });
    return 1;
  }

  pending_embedded_image_count(): number {
    return 0;
  }

  pending_embedded_image_meta(_index: number): string {
    return "";
  }

  pending_embedded_image_bytes(_index: number): Uint8Array {
    return new Uint8Array(0);
  }

  clear_pending_embedded_images(): void {
    // No-op in headless fallback mode.
  }

  replace_gltf_import_texture_rgba(
    _importId: bigint,
    _textureId: number,
    _width: number,
    _height: number,
    _rgba: Uint8Array,
    _srgb: boolean
  ): void {
    // The in-memory fallback does not create embedded glTF texture slots.
    throw new Error("glTF texture loading aborted: import no longer owns texture_id");
  }

  replace_texture_rgba(
    _textureId: number,
    width: number,
    height: number,
    rgba: Uint8Array,
    _srgb: boolean
  ): void {
    const expected = width * height * 4;
    if (width <= 0 || height <= 0 || rgba.byteLength < expected) {
      throw new Error("Invalid RGBA replacement buffer");
    }
    this.residentDecodedTexBytes += expected;
  }

  set_entity_cast_shadows(entityRaw: bigint, _castShadows: boolean): boolean {
    return this.entities.has(entityRaw);
  }

  spawn_instanced_grid(
    parentRaw: bigint,
    side: number,
    _spacing: number,
    materialId: number
  ): number {
    const clamped = Math.max(1, Math.min(25, Math.floor(side)));
    const total = clamped * clamped;
    for (let i = 0; i < total; i++) {
      const n = this.create_child_scene_node(parentRaw, `InstCube_${i}`);
      this.create_entity_and_attach(`InstEntity_${i}`, 0, materialId, n);
    }
    return total;
  }

  spawn_skinned_beam(
    parentRaw: bigint,
    x: number,
    y: number,
    z: number,
    materialId: number
  ): bigint {
    const n = this.create_child_scene_node(parentRaw, "SkinnedBeamNode");
    this.set_node_position(n, x, y, z);
    this.create_entity_and_attach("SkinnedBeam", 1, materialId, n);
    return n;
  }

  play_animation(clipIndex: number, _blendDurationSec: number): boolean {
    return clipIndex >= 0 && clipIndex < 2;
  }

  skeleton_count(): number {
    return this.skeletonCount;
  }

  play_skeleton_animation(
    skinSlot: number,
    clipIndex: number,
    _blendDurationSec: number
  ): boolean {
    return skinSlot >= 1 && clipIndex >= 0 && clipIndex < 2;
  }

  step_animation(_dtSec: number): number {
    return 3;
  }

  load_hdr_environment(bytes: Uint8Array): void {
    if (bytes.byteLength < 16) {
      throw new Error("Invalid Radiance HDR buffer");
    }
  }

  load_ktx2_texture(_name: string, bytes: Uint8Array): number {
    if (bytes.byteLength < 80) {
      throw new Error("Invalid KTX2 texture buffer");
    }
    return this.textureCount++;
  }

  pick_entity_at_screen(_normX: number, _normY: number): string {
    const first = Array.from(this.entities).find(([, entity]) => entity.visible);
    if (!first) return "";
    return JSON.stringify({
      name: first[1].name,
      entity: first[0].toString(),
      distance: 5.0,
    });
  }

  set_mesh_morph_weight(_meshId: number, _weight: number): boolean {
    return true;
  }

  gc_unused_gpu_resources(): number {
    return 0;
  }

  private lastSpawnedGltfRoots: bigint[] = [];
  private residentBytes = 0;
  private residentDecodedTexBytes = 0;
  private maxResidentBytes = 256 * 1024 * 1024;

  take_last_gltf_spawned_root_nodes(): bigint[] {
    const out = this.lastSpawnedGltfRoots.slice();
    this.lastSpawnedGltfRoots.length = 0;
    return out;
  }

  take_last_gltf_import_id(): bigint {
    const id = this.lastImportId;
    this.lastImportId = 0n;
    return id;
  }

  rollback_gltf_import(importId: bigint): number {
    const rec = this.gltfImports.get(importId);
    if (!rec) return 0;
    this.gltfImports.delete(importId);
    let removed = 0;
    for (const r of rec.roots) {
      removed += this.destroy_node_subtree(r);
    }
    this.residentBytes = Math.max(0, this.residentBytes - rec.bytes);
    return removed;
  }

  destroy_node_subtree(nodeRaw: bigint): number {
    if (nodeRaw === 0n || !this.nodes.has(nodeRaw)) {
      return 0;
    }
    const toRemove = new Set<bigint>();
    const stack: bigint[] = [nodeRaw];
    while (stack.length > 0) {
      const curr = stack.pop()!;
      if (toRemove.has(curr)) continue;
      toRemove.add(curr);
      for (const [id, node] of this.nodes.entries()) {
        if (node.parent === curr) {
          stack.push(id);
        }
      }
    }
    for (const id of toRemove) {
      this.nodes.delete(id);
    }
    for (const [eId, ent] of Array.from(this.entities.entries())) {
      if (toRemove.has(ent.nodeRaw)) {
        this.entities.delete(eId);
      }
    }
    return toRemove.size;
  }

  set_resident_asset_budget_bytes(maxBytes: number): void {
    this.maxResidentBytes = maxBytes;
  }

  resident_asset_bytes(): number {
    return this.residentBytes;
  }

  resident_decoded_texture_bytes(): number {
    return this.residentDecodedTexBytes;
  }

  active_mesh_count(): number {
    return this.meshCount;
  }

  active_material_count(): number {
    return this.materialCount;
  }

  active_texture_count(): number {
    return this.textureCount;
  }

  load_ogre_compositor_script(script: string): string {
    const m = script.match(/compositor\s+(\S+)/);
    return m?.[1] ?? "DefaultCompositor";
  }

  load_ogre_skeleton_xml(xml: string): number {
    const matches = xml.match(/<bone\b/g);
    return matches ? matches.length : 0;
  }

  load_ogre_particle_script(
    script: string,
    _x: number,
    _y: number,
    _z: number,
    _materialId: number
  ): number {
    const matches = script.match(/particle_system\s+\S+/g);
    return matches ? matches.length : 0;
  }

  step_particles(_dtSec: number): number {
    return 0;
  }

  add_physics_body(_nodeRaw: bigint, _y: number, _halfHeight: number): number {
    return 0;
  }

  step_physics(_dtSec: number): void {
    // No-op in headless fallback mode.
  }

  set_debug_draw_flags(_wireframeAabb: boolean, _lightGizmos: boolean): void {
    // No-op in headless fallback mode.
  }

  material_count(): number {
    return this.materialCount;
  }

  resize(_width: number, _height: number): void {
    // Aspect ratio is tracked inside Rust WASM core; no-op in fallback mode.
  }

  step_frame(): number {
    const batches = new Set<string>();
    this.lastInstanceCount = 0;
    for (const ent of this.entities.values()) {
      if (!ent.visible) continue;
      this.lastInstanceCount++;
      batches.add(`${ent.meshId}:${ent.materialId}`);
    }
    this.lastDrawCalls = batches.size;
    return this.lastDrawCalls;
  }

  active_node_count(): number {
    return this.nodes.size;
  }

  scene_tree_text(maxLines: number): string {
    const lines: string[] = [];
    for (const [id, node] of this.nodes.entries()) {
      if (lines.length >= maxLines) break;
      const prefix = node.parent === null ? "" : "|- ";
      lines.push(`${prefix}${node.name} (#${id.toString()})`);
    }
    if (this.nodes.size > lines.length) {
      lines.push(`... (+${this.nodes.size - lines.length} more nodes)`);
    }
    return lines.join("\n");
  }

  last_draw_calls(): number {
    return this.lastDrawCalls;
  }

  last_instance_count(): number {
    return this.lastInstanceCount;
  }

  last_culled_count(): number {
    return 0;
  }

  free(): void {
    // No-op in headless fallback mode.
  }

  getCameraState(): { position: [number, number, number]; target: [number, number, number] } {
    return { position: this.cameraPosition, target: this.cameraTarget };
  }

  getMaterialCount(): number {
    return this.materialCount;
  }

  private requireNode(nodeRaw: bigint): FallbackNode {
    const node = this.nodes.get(nodeRaw);
    if (!node) {
      throw new Error(`Invalid scene node handle: ${nodeRaw.toString()}`);
    }
    return node;
  }
}
