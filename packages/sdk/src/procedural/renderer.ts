import { Vector3, Matrix4, Sphere } from "./math.js";
import {
  Frustum,
  Mesh,
  Scene,
  Sprite,
  PerspectiveCamera,
  Spatial,
  DirectionalLight,
  PointLight,
  InstancedMesh,
} from "./scene.js";
import { Material, Color, MeshBasicMaterial } from "./surface.js";
import { PlaneGeometry, DynamicDrawUsage } from "./geometry.js";
import { GeometryCache } from "./geometry-cache.js";
import { FrameProfiler, type RenderDevice, type MaterialResolver, SurfaceCache } from "./render-device.js";
import { InstanceCache, drawStride } from "./instance-cache.js";

export interface RenderOptions {
  /** Additional camera-space geometry (for example, a cockpit). */
  foreground?: { scene: Scene; camera: PerspectiveCamera } | undefined;
  foregroundScale?: number;
  /** Add a copy using the same skin palette and morph weights. */
  extraTransform?: (mesh: Mesh, world: Matrix4) => Matrix4 | undefined;
}
export interface RendererOptions {
  /** Called once on creation and after every reset. Never reuse expired material IDs. */
  materials?: (device: RenderDevice) => MaterialResolver;
  directionalScale?: number;
  pointScale?: number;
}

/** Owns one MeshRenderer and its asset scope. Scene graphs remain CPU-side
 * and can be drawn on a replacement device without rebuilding the scene. */
export class ProceduralRenderer {
  readonly profiler: FrameProfiler;
  private geometry: GeometryCache;
  private materials: MaterialResolver;
  private disposed = false;
  private extra: RenderOptions["extraTransform"];
  private frustum = new Frustum();
  private sphere = new Sphere();
  private matrix = new Matrix4();
  private view = new Float32Array(14);
  private lights = new Float32Array(32);
  private target = new Vector3();
  private direction = new Vector3();
  private tint = new Color();
  private plane = new Mesh(new PlaneGeometry(), new MeshBasicMaterial());
  private local = new Matrix4();
  private near = new Matrix4();
  private instances = new InstanceCache();
  private objects = new Float32Array(4096 * drawStride);
  private used = 0;

  constructor(
    private readonly api: RenderDevice,
    private readonly options: RendererOptions = {},
  ) {
    this.geometry = new GeometryCache(api);
    this.materials = options.materials?.(api) ?? new SurfaceCache(api);
    this.profiler = new FrameProfiler(api);
  }
  private check() {
    if (this.disposed) throw new Error("Renderer disposed");
  }
  resources() {
    this.check();
    const stats = this.api.resource_stats();
    const indices = this.api.index_buffer_stats?.();
    return {
      meshes: stats[0]!, materials: stats[1]!, textures: stats[2]!, residentAssetBytes: stats[3]!,
      ...(indices && {
        indexBuffers16: indices[0]!, indexBuffers32: indices[1]!,
        indexBytes: indices[2]!, equivalentIndexBytes32: indices[3]!,
      }),
    };
  }
  /** Free all resident user resources. Next use re-uploads visible assets. */
  reset() {
    this.check();
    this.api.reset_resources();
    this.geometry = new GeometryCache(this.api);
    this.materials = this.options.materials?.(this.api) ?? new SurfaceCache(this.api);
    this.instances = new InstanceCache();
    this.extra = undefined;
    this.used = 0;
  }
  dispose() {
    if (this.disposed) return;
    this.disposed = true;
    this.extra = undefined;
    this.api.free();
  }
  private reserve(count: number) {
    const required = this.used + count * drawStride;
    if (required <= this.objects.length) return;
    const next = new Float32Array(Math.max(required, this.objects.length * 2));
    next.set(this.objects);
    this.objects = next;
  }

  private add(mesh: number, material: number, slot: number, shadow: boolean, world: Matrix4) {
    const i = this.used;
    if (i === this.objects.length) this.reserve(1);
    this.objects[i] = mesh;
    this.objects[i + 1] = material;
    this.objects[i + 2] = slot;
    this.objects[i + 3] = Number(shadow);
    world.toArray(this.objects, i + 4);
    this.used += drawStride;
  }

  private collect(obj: Spatial, camera: PerspectiveCamera, near = false) {
    if (obj instanceof Sprite) {
      if (!obj.material.visible || !obj.material.colorWrite) return;
      if (!this.frustum.intersectsSprite(obj)) return;
      const { id } = this.geometry.get(this.plane, obj.material);
      this.matrix
        .makeRotationFromQuaternion(camera.quaternion)
        .scale(obj.scale)
        .copyPosition(obj.matrixWorld);
      this.add(id, this.materials.id(obj.material), 0, false, this.matrix);
      return;
    }
    if (
      !(obj instanceof Mesh) ||
      !obj.geometry.attributes.position?.count ||
      !obj.material.colorWrite ||
      !obj.material.visible
    )
      return;
    const { minDistance, maxDistance } = obj.userData;
    if (!near && (typeof minDistance === "number" || typeof maxDistance === "number")) {
      const a = obj.matrixWorld.elements,
        b = camera.matrixWorld.elements;
      const x = a[12]! - b[12]!,
        y = a[13]! - b[13]!,
        z = a[14]! - b[14]!,
        d2 = x * x + y * y + z * z;
      if (typeof minDistance === "number" && d2 < minDistance * minDistance) return;
      if (typeof maxDistance === "number" && d2 >= maxDistance * maxDistance) return;
    }
    const mat = obj.material as Material;
    if (obj instanceof InstancedMesh) {
      const { id } = this.geometry.get(obj, mat);
      obj.geometry.ensureBoundingSphere();
      if (obj.instanceMatrix.usage !== DynamicDrawUsage && obj.instanceColor?.usage !== DynamicDrawUsage) {
        this.reserve(obj.count);
        this.used = this.instances.append(obj, id, this.materials, this.frustum, this.objects, this.used);
        return;
      }
      // Dynamic visibility can reorder the tint slots from a previous static bake.
      this.instances.invalidate(obj);
      const materials = obj.instanceColor && this.materials.forInstances
        ? this.materials.forInstances(obj) : this.materials;
      for (let i = 0; i < obj.count; i++) {
        obj.getMatrixAt(i, this.local);
        this.matrix.multiplyMatrices(obj.matrixWorld, this.local);
        this.sphere.copy(obj.geometry.boundingSphere!).applyMatrix4(this.matrix);
        if (!this.frustum.intersectsSphere(this.sphere)) continue;
        if (obj.instanceColor) obj.getColorAt(i, this.tint);
        const material = materials.id(mat, obj.instanceColor ? this.tint : undefined);
        this.add(id, material, 0, obj.castShadow, this.matrix);
      }
      return;
    }
    if (!near && obj.frustumCulled && !this.frustum.intersectsObject(obj)) return;
    const { id, slot } = this.geometry.get(obj, mat);
    const world = near ? this.matrix.multiplyMatrices(this.near, obj.matrixWorld) : obj.matrixWorld;
    const surface = this.materials.id(mat);
    this.add(id, surface, slot, obj.castShadow, world);

    const extra = this.extra?.(obj, world);
    if (extra) this.add(id, surface, slot, false, extra);
  }

  render(scene: Scene, camera: PerspectiveCamera, options: RenderOptions = {}): number {
    this.check();
    const started = this.profiler.active ? performance.now() : 0;
    const { foreground, foregroundScale = 1 } = options;
    this.extra = options.extraTransform;
    scene.updateMatrixWorld();
    camera.updateMatrixWorld();
    const vp = this.matrix.multiplyMatrices(camera.projectionMatrix, camera.matrixWorldInverse);
    this.frustum.setFromProjectionMatrix(vp);
    this.direction.setFromMatrixPosition(camera.matrixWorld).toArray(this.view, 0);
    camera.getWorldDirection(this.direction).toArray(this.view, 3);
    this.direction.setFromMatrixColumn(camera.matrixWorld, 1).toArray(this.view, 6);
    const projection = camera.projectionMatrix.elements;
    this.view[9] = 2 * Math.atan(1 / projection[5]!);
    this.view[10] = camera.near;
    this.view[11] = camera.far;
    this.view[12] = -projection[8]!;
    this.view[13] = -projection[9]!;
    this.used = 0;
    this.geometry.beginFrame();
    let light = 0;
    scene.traverseVisible((obj) => {
      if (obj instanceof DirectionalLight || obj instanceof PointLight) {
        if (light >= this.lights.length) throw new RangeError("Expected at most four lights");
        const point = obj instanceof PointLight;
        const v = this.direction.setFromMatrixPosition(obj.matrixWorld);
        if (!point)
          v.subVectors(
            obj.target.parent
              ? this.target.setFromMatrixPosition(obj.target.matrixWorld)
              : obj.target.position,
            v,
          ).normalize();
        v.toArray(this.lights, light);
        obj.color.toArray(this.lights, light + 3);
        this.lights[light + 6] =
          obj.intensity * (point ? (this.options.pointScale ?? 1) : (this.options.directionalScale ?? 1));
        this.lights[light + 7] = point ? obj.distance || camera.far : 0;
        light += 8;
      } else this.collect(obj, camera);
    });
    if (foreground) {
      // Fit the separate overlay lens in front of the world
      // camera. Matching both focal lengths preserves the portrait framing.
      foreground.scene.updateMatrixWorld();
      const a = camera.projectionMatrix.elements,
        b = foreground.camera.projectionMatrix.elements;
      this.near
        .makeScale((foregroundScale * b[0]!) / a[0]!, (foregroundScale * b[5]!) / a[5]!, foregroundScale)
        .premultiply(camera.matrixWorld);
      foreground.scene.traverseVisible((obj) => this.collect(obj, camera, true));
    }

    this.geometry.flushSkins();
    const submitting = this.profiler.active ? performance.now() : 0;
    const draws = this.api.draw(
      this.view,
      this.lights.subarray(0, light),
      this.objects.subarray(0, this.used),
    );
    if (this.profiler.active) this.profiler.record(started, submitting, draws, this.used / drawStride);
    return draws;
  }
}
