/** Scene-scoped opaque identity. Use the returned object, even after slot reuse. */
export interface MeshHandle { readonly id: number }

export interface Vec3Tuple {
  readonly x: number;
  readonly y: number;
  readonly z: number;
}

export type GraphicsBackend =
  | "webgpu"
  | "webgl2"
  | "metal"
  | "vulkan"
  | "dx12"
  | "other"
  | "headless";

export type EnvironmentPresetName = "studio" | "sunset" | "night";

/** Vertical field of view in radians, with positive camera-space clipping distances. */
export interface CameraPerspective {
  fovYRadians: number;
  near: number;
  far: number;
  /** Optical axis offset in normalized device coordinates. +1 moves it to the right edge. */
  shiftX?: number;
  /** Optical axis offset in normalized device coordinates. +1 moves it to the top edge. */
  shiftY?: number;
}

type LightVector = readonly [number, number, number];

/** Linear RGB, with intensity zero to disable a light. */
export type SceneLight = { color: LightVector; intensity: number } & (
  | { type: "directional"; direction: LightVector }
  | { type: "point"; position: LightVector; range: number }
);

export interface CompositorOptions {
  shadowsEnabled: boolean;
  toneMappingEnabled: boolean;
  exposure: number;
  bloomIntensity: number;
  fxaaEnabled: boolean;
  iblIntensity: number;
  environment?: EnvironmentPresetName;
  /** Renders the Split-Sum HDRI environment map behind scene geometry. */
  skyboxEnabled?: boolean;
  /** Prefiltered environment mip roughness (`0.0..=1.0`) for the HDRI skybox. */
  skyboxRoughness?: number;
  /** Requested MSAA sample count (`1` or `4`). Automatically falls back to `1` on WebGL 2. */
  msaaSamples?: 1 | 4;
}

/** Non-blocking GPU pass durations in milliseconds captured via `TIMESTAMP_QUERY`. */
export interface GpuPassTimings {
  frame: number;
  preSkinMs: number;
  shadowMs: number;
  sceneMs: number;
  /** Final composite only. Bloom has its own timestamp pair. */
  postMs: number;
}

/** GPU stage information from the same sample as the four legacy timers. */
export interface GpuProfileDetails {
  /** Main scene rendering alone. sceneMs also includes visibility when active. */
  mainMs: number;
  /** Null when no visibility dispatch was recorded. */
  visibilityMs: number | null;
  /** Span from prefilter through upsample, or null when the chain was skipped. */
  bloomMs: number | null;
  preSkinRecorded: boolean;
  /** Cumulative readback skips and invalid samples in this profiling session. */
  skippedFrames: number;
}

export interface GpuProfile extends GpuPassTimings, GpuProfileDetails {}

/** Snapshot of resident CPU/GPU asset counts, byte budgets, and active MSAA configuration. */
export interface EngineResourceStats {
  activeMeshes: number;
  activeMaterials: number;
  activeTextures: number;
  residentAssetBytes: number;
  /** Live logical vertex/index buffer bytes. Excludes driver and in-flight allocations. */
  gpuMeshBytes?: number;
  residentDecodedTextureBytes: number;
  activeMsaaSamples: number;
}

/**
 * Shape of the compiled `wasm-pack --target web` module produced by `crates/ogre-wasm`.
 */
export interface WasmModuleExports {
  default: (source?: { module_or_path: BufferSource | WebAssembly.Module }) => Promise<unknown>;
  WasmOgreEngine: {
    new (sceneName: string, width: number, height: number): WasmEngineBridge;
    create_with_canvas(
      canvas: HTMLCanvasElement,
      sceneName: string,
      preferredBackend: string
    ): Promise<WasmEngineBridge>;
    create_with_offscreen_canvas?(
      canvas: OffscreenCanvas,
      sceneName: string,
      preferredBackend: string
    ): Promise<WasmEngineBridge>;
  };
}

export interface RendererLoss {
  readonly backend: GraphicsBackend;
  readonly sceneName: string;
  readonly source: "context-lost" | "device-lost" | "submission";
  readonly reason: string;
  readonly retryable: boolean;
}

export interface RendererReady {
  readonly backend: GraphicsBackend;
  readonly sceneName: string;
  readonly stage: "surface" | "first-frame";
  readonly frameIndex: number;
}

export interface EngineOptions {
  /** Cancels startup only. A bridge that completes after cancellation is freed without drawing. */
  signal?: AbortSignal;
  /** Called once per failed renderer, after its animation loop stops. */
  onDeviceLost?: (event: RendererLoss) => void;
  /** Separate surface setup and first successfully presented scene notifications. */
  onReady?: (event: RendererReady) => void;
  /** Opt in only for a dedicated canvas. By default the caller retains its context. */
  releaseContextOnDispose?: boolean;
  /** Target HTMLCanvasElement for browser rendering; omit for headless tests. */
  canvas?: HTMLCanvasElement;
  /** Optional scene name shown in diagnostics. */
  sceneName?: string;
  /** Preferred backend selection order. Defaults to automatic WebGPU -> WebGL 2. */
  preferredBackend?: "auto" | "webgpu" | "webgl2";
  /** Reject headless initialization, including when a loader returns a headless bridge. */
  strictRendering?: boolean;
  /** Per-backend inline modules passed to wasm-bindgen. The matching JS loaders are still required. */
  wasmBytes?: Partial<Record<"webgpu" | "webgl2", BufferSource | WebAssembly.Module>>;
  /** Optional pre-instantiated engine bridge. */
  wasmEngine?: WasmEngineBridge;
  /** Loader for the slim WebGPU-only WASM bundle (`@ogre-wm/sdk/wasm-webgpu`). */
  loadWebGpuWasm?: () => Promise<WasmModuleExports>;
  /** Loader for the WebGL 2 fallback WASM bundle (`@ogre-wm/sdk/wasm-webgl`). */
  loadWebGlWasm?: () => Promise<WasmModuleExports>;
  /**
   * Optional factory invoked in `"auto"` mode if a WebGPU attempt fails after touching the canvas,
   * returning a fresh untainted `<canvas>` for WebGL 2 initialization.
   *
   * Ownership contract:
   * - When provided, the caller owns DOM insertion, lifetime, and any failure/unmount cleanup of
   *   the returned canvas (`OgreRoot.create` and framework adapters never mutate or restore it).
   * - When omitted for a DOM-attached canvas, `OgreRoot.create` swaps a fresh clone transactionally
   *   and automatically restores the original canvas if fallback initialization also fails.
   */
  createFallbackCanvas?: (failedCanvas: HTMLCanvasElement) => HTMLCanvasElement;
}

/** Each supplied column has one row per Entity.handle passed to updateInstances. */
export interface InstancePatch {
  /** Local position XYZ, rotation, scale XYZ. Omit to preserve the node pose. */
  readonly transforms?: Float32Array;
  /** Default XYZW quaternion. Euler rows use pitch, yaw, roll in radians, as in SceneNode. */
  readonly rotation?: "quaternion" | "euler";
  /** Registered material IDs, including materials with emissive colors. */
  readonly materialIds?: Uint32Array;
  /** 0 hides the entity, 1 shows it. Hidden instances do not draw, cast shadows or pick. */
  readonly visibility?: Uint8Array;
}

export interface InstanceUploadStats {
  /** Changed visible rows after sorting, culling and animation. */
  readonly changedInstances: number;
  /** Host bytes sent, including any coalesced gaps. Device copies are reported separately. */
  readonly uploadedBytes: number;
  readonly writes: number;
}

export interface InstanceCopyStats {
  /** Changed draw rows reproduced from the previous GPU stream. */
  readonly relocatedInstances: number;
  /** Bytes copied on the GPU, including both passes through the staging buffer. */
  readonly copiedBytes: number;
  readonly copies: number;
}

/**
 * Low-level bridge contract satisfied by `ogre-wasm` (`WasmOgreEngine`) or the headless fallback.
 */
export interface WasmEngineBridge {
  backend_name(): string;
  root_scene_node(): bigint;
  create_child_scene_node(parentRaw: bigint, name: string): bigint;
  set_node_transforms?(handles: BigUint64Array, transforms: Float32Array): void;
  update_instances?(
    handles: BigUint64Array,
    transforms: Float32Array,
    euler: boolean,
    materials: Uint32Array,
    visibility: Uint8Array
  ): number;
  instance_upload_stats?(): Uint32Array;
  set_instance_relocation?(enabled: boolean): boolean;
  instance_copy_stats?(): Uint32Array;
  /** Scalar success status for XYZ position (0), Euler rotation (1) or scale (2).
   * False leaves the node unchanged. Older bridges use the individual setters. */
  try_set_node_component?(nodeRaw: bigint, column: 0 | 1 | 2, x: number, y: number, z: number): boolean;
  set_node_position(nodeRaw: bigint, x: number, y: number, z: number): void;
  translate_node(nodeRaw: bigint, dx: number, dy: number, dz: number): void;
  set_node_rotation_euler(
    nodeRaw: bigint,
    pitchRad: number,
    yawRad: number,
    rollRad: number
  ): void;
  set_node_scale(nodeRaw: bigint, sx: number, sy: number, sz: number): void;
  set_camera_position(x: number, y: number, z: number): void;
  set_camera_target(x: number, y: number, z: number): void;
  set_camera_perspective?(
    fovYRadians: number, near: number, far: number, shiftX: number, shiftY: number
  ): boolean;
  set_lights_packed?(data: Float32Array): boolean;
  set_ambient_light?(r: number, g: number, b: number): boolean;
  set_clear_color(r: number, g: number, b: number, a: number): void;
  set_compositor_params(
    shadowsEnabled: boolean,
    toneMappingEnabled: boolean,
    exposure: number,
    bloomIntensity: number,
    fxaaEnabled: boolean,
    iblIntensity: number,
    environmentPreset: number
  ): void;
  set_compositor_v2?(
    skyboxEnabled: boolean,
    skyboxRoughness: number,
    msaaSamples: number
  ): void;
  set_shadow_receiver_culling?(enabled: boolean): boolean;
  set_scene_reuse?(enabled: boolean): boolean;
  last_scene_reused?(): boolean;
  set_bundle_policy?(mode: number): boolean;
  set_gpu_profiling_enabled?(enabled: boolean): boolean;
  gpu_timings?(): Float64Array;
  gpu_profile?(): Float64Array;
  active_msaa_samples?(): number;
  upload_texture_rgba(
    name: string,
    width: number,
    height: number,
    rgbaBytes: Uint8Array,
    srgb: boolean
  ): number;
  bind_material_textures(
    materialId: number,
    albedoTex: number,
    normalTex: number,
    ormTex: number,
    emissiveTex: number
  ): void;
  load_ogre_binary_mesh(bytes: Uint8Array): number;
  create_entity_and_attach(
    name: string,
    meshId: number,
    materialId: number,
    nodeRaw: bigint
  ): bigint;
  set_entity_material(entityRaw: bigint, materialId: number): void;
  load_ogre_material_script(script: string): number;
  load_ogre_mesh_xml(xml: string): number;
  load_ogre_dotscene_xml(parentRaw: bigint, xml: string): number;
  load_gltf_bytes(bytes: Uint8Array): number;
  instantiate_gltf_bytes(parentRaw: bigint, bytes: Uint8Array): number;
  pending_embedded_image_count(): number;
  pending_embedded_image_meta(index: number): string;
  pending_embedded_image_bytes(index: number): Uint8Array;
  clear_pending_embedded_images(): void;
  take_last_gltf_spawned_root_nodes?(): BigUint64Array | bigint[];
  take_last_gltf_import_id?(): bigint;
  rollback_gltf_import?(importId: bigint): number;
  load_managed_mesh_xml?(xml: string): Uint32Array;
  release_managed_mesh?(id: number): boolean;
  replace_managed_mesh_xml?(id: number, xml: string): void;
  last_frame_presented?(): boolean;
  gpu_mesh_bytes?(): number;
  destroy_node_subtree?(nodeRaw: bigint): number;
  set_resident_asset_budget_bytes?(maxBytes: number): void;
  resident_asset_bytes?(): number;
  resident_decoded_texture_bytes?(): number;
  active_mesh_count?(): number;
  active_material_count?(): number;
  active_texture_count?(): number;
  /** Atomically verifies a glTF import still owns its texture slot before replacing pixels. */
  replace_gltf_import_texture_rgba?(
    importId: bigint,
    textureId: number,
    width: number,
    height: number,
    rgba: Uint8Array,
    srgb: boolean
  ): void;
  replace_texture_rgba(
    textureId: number,
    width: number,
    height: number,
    rgba: Uint8Array,
    srgb: boolean
  ): void;
  set_entity_cast_shadows(entityRaw: bigint, castShadows: boolean): boolean;
  spawn_instanced_grid(
    parentRaw: bigint,
    side: number,
    spacing: number,
    materialId: number
  ): number;
  spawn_skinned_beam(
    parentRaw: bigint,
    x: number,
    y: number,
    z: number,
    materialId: number
  ): bigint;
  play_animation(clipIndex: number, blendDurationSec: number): boolean;
  skeleton_count(): number;
  play_skeleton_animation(
    skinSlot: number,
    clipIndex: number,
    blendDurationSec: number
  ): boolean;
  step_animation(dtSec: number): number;
  seek_animation?(timeSec: number, skinSlot?: number): number;
  skin_matrices?(skinSlot: number): Float32Array;
  load_hdr_environment(bytes: Uint8Array): void;
  load_ktx2_texture(name: string, bytes: Uint8Array): number;
  frame_projection?(): Float32Array;
  set_camera_orthographic?(height: number, near: number, far: number): boolean;
  set_entity_query?(entity: bigint, mask: number, id: string): boolean;
  pick_entities_at_screen?(
    x: number, y: number, cssWidth: number, cssHeight: number, radius: number, mask: number, limit: number
  ): string;
  pick_entity_at_screen(normX: number, normY: number): string;
  set_mesh_morph_weight(meshId: number, weight: number): boolean;
  gc_unused_gpu_resources(): number;
  load_ogre_compositor_script(script: string): string;
  load_ogre_skeleton_xml(xml: string): number;
  load_ogre_particle_script(
    script: string,
    x: number,
    y: number,
    z: number,
    materialId: number
  ): number;
  step_particles(dtSec: number): number;
  add_physics_body(nodeRaw: bigint, y: number, halfHeight: number): number;
  step_physics(dtSec: number): void;
  set_debug_draw_flags(wireframeAabb: boolean, lightGizmos: boolean): void;
  material_count(): number;
  resize(width: number, height: number): void;
  step_frame(): number;
  active_node_count(): number;
  scene_tree_text(maxLines: number): string;
  last_draw_calls(): number;
  last_instance_count(): number;
  last_culled_count(): number;
  /** Optional wasm-bindgen destructor freeing Rust heap and GPU handles. */
  free?(): void;
}

export interface RayPickHit {
  readonly name: string;
  readonly entityHandle: bigint;
  readonly distance: number;
}

export interface GltfTextureLoadOptions {
  /**
   * Invoked for embedded image failures after the batch and any requested rollback have completed.
   * An exception in this callback rejects the load but cannot skip a requested rollback.
   */
  onTextureError?: (textureId: number, error: unknown) => void;
  /** When true, rejects `loadGltfWithTextures` if any embedded texture fails or decoding is unavailable. */
  strictTextures?: boolean;
  /**
   * When true (default when `strictTextures: true`), destroys the newly spawned glTF scene node
   * subtrees if texture decoding fails or is aborted while the engine is still alive so caller
   * retries do not duplicate scene geometry. Set to `false` to retain partial geometry.
   */
  rollbackOnTextureError?: boolean;
  /** Maximum decoded pixels per texture (default: 4096 * 4096). */
  maxDecodedTexturePixels?: number;
  /** Maximum width or height per texture in pixels (default: 4096). */
  maxTextureDimension?: number;
  /** Maximum cumulative decoded RGBA bytes per import / engine residency budget (default: 128 MiB). */
  maxTotalDecodedTextureBytes?: number;
  /**
   * When false (default), rejects embedded images whose format cannot be dimension-probed
   * fail-closed (PNG, JPEG, WebP, GIF) before invoking `createImageBitmap`.
   * Set to `true` only when explicitly opting into trusted assets using other browser formats.
   */
  allowUnknownImageFormats?: boolean;
}

export interface GltfTextureLoadResult {
  readonly meshCount: number;
  readonly uploadedTextureIds: readonly number[];
  readonly failedTextures: readonly { readonly textureId: number; readonly error: unknown }[];
  readonly rolledBack: boolean;
  readonly spawnedRootNodes: readonly bigint[];
}

export interface FrameStats {
  readonly frameIndex: number;
  readonly queuedDrawCalls: number;
  readonly instanceCount: number;
  readonly culledEntities: number;
  readonly activeNodes: number;
  readonly backend: GraphicsBackend;
}
