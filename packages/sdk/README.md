# @ogre-wm/sdk

**English** · [繁體中文](https://github.com/RoadWalkerTT/ogre-web-mobile/blob/main/packages/sdk/README.zh-Hant.md) · [简体中文](https://github.com/RoadWalkerTT/ogre-web-mobile/blob/main/packages/sdk/README.zh-Hans.md)　|　[Documentation](https://github.com/RoadWalkerTT/ogre-web-mobile/blob/main/docs/README.en.md)

Cross-platform OGRE-style 3D rendering SDK powered by a single Rust `wgpu` WebAssembly core (WebGPU with a 400 KiB gzip budget and automatic WebGL 2 fallback).

- **Live WebGPU Playground**: https://roadwalkertt.github.io/ogre-web-mobile/
- **Repository & Full Documentation**: https://github.com/RoadWalkerTT/ogre-web-mobile

## Installation

> This guide tracks `main`. For the procedural API and parade ring, [build the SDK from source](https://github.com/RoadWalkerTT/ogre-web-mobile/blob/main/README.en.md). The v1.0.6 archive predates those features.

```bash
npm install @ogre-wm/sdk
```

Or install directly from a GitHub Release tarball:

```bash
npm install https://github.com/RoadWalkerTT/ogre-web-mobile/releases/download/v1.0.6/ogre-wm-sdk-1.0.6.tgz
```

## Quick Start

```ts
import { OgreRoot, OrbitCameraController } from "@ogre-wm/sdk";

const canvas = document.querySelector<HTMLCanvasElement>("#ogre-canvas")!;
const root = await OgreRoot.create({
  canvas,
  sceneName: "HelloOgreWM",
  strictRendering: true,
  loadWebGpuWasm: () => import("@ogre-wm/sdk/wasm-webgpu"),
  loadWebGlWasm: () => import("@ogre-wm/sdk/wasm-webgl"),
});

const orbit = new OrbitCameraController(root, root.canvas!, { distance: 5 });
const sm = root.getSceneManager();
const cube = sm.getRootSceneNode().createChildSceneNode("HeroCube");
cube.attachNewEntity("CubeEntity", 0, 0);

root.startRenderingLoop((_stats, dt) => {
  cube.setRotationEuler(0.2, performance.now() * 0.001, 0);
  sm.stepAnimation(dt);
});
```

## Offline startup

For single-file builds, keep the JavaScript loaders and pass the corresponding WASM binaries as byte arrays. The same `wasmBytes` option works in `attachOgreWorkerHost`. A backend without inline bytes retains its default loading behaviour.

```ts
async function offlineRoot(canvas: HTMLCanvasElement, gpu: ArrayBuffer, gl: ArrayBuffer) {
  return OgreRoot.create({
    canvas,
    strictRendering: true,
    wasmBytes: { webgpu: gpu, webgl2: gl },
    loadWebGpuWasm: () => import("@ogre-wm/sdk/wasm-webgpu"),
    loadWebGlWasm: () => import("@ogre-wm/sdk/wasm-webgl"),
  });
}
```

Automatic selection can replace the canvas after a failed WebGPU attempt. Bind input to `root.canvas` after initialization. Set `preferredBackend` to `"webgpu"` or `"webgl2"` to require that backend. With no loaders, a canvas in automatic mode warns and creates a simulated engine for compatibility. Set `strictRendering: true` to reject headless startup. For intentional headless tests, omit the canvas and leave strict rendering disabled.

## Camera and lighting

The updated WASM bridge uses the same perspective lens for rendering, frustum culling and picking. Set the vertical field of view in radians and clip distances in scene units. The optional optical axis offsets default to zero. A shift of +1 moves the axis to the right edge on X or the top edge on Y. Resizing preserves both offsets.

```ts
root.setCameraPerspective({ fovYRadians: Math.PI / 3, near: 0.02, far: 150, shiftX: 0.2 })
  .setAmbientLight(0.15, 0.15, 0.2)
  .setLights([
    { type: "directional", direction: [0, -1, -1], color: [1, 0.9, 0.8], intensity: 2 },
    { type: "point", position: [3, 2, 1], range: 8, color: [0.5, 0.6, 1], intensity: 1 }
  ]);
```

Use linear RGB values. Each `setLights` call replaces all direct lights, up to four. Pass `[]` to clear them. Invalid lens or light parameters throw before changing the respective setting.

## Replay and animation

After importing a skinned glTF, use `sm.seekAnimation(seconds)` to sample all live skeletons or `sm.seekAnimation(seconds, skinSlot)` to sample one 1-based slot. Each call cancels cross-fades on the selected slots, evaluates their active clips at the requested time and uploads their palettes immediately. The result counts updated joints. Supply a finite non-negative time in seconds. The next `stepAnimation(dt)` advances from the sampled pose.

Use `sm.getSkinMatrices(skinSlot)` to inspect a CPU copy of the current column-major matrices. A deleted or unknown slot returns an empty array. Both methods require the updated WASM bridge.

## Updating moving scenes

Batch local transforms with `sm.setNodeTransforms(handles, rows)`. Each handle is a generational node ID. Each row has ten floats in translation XYZ, quaternion XYZW and scale XYZ order. The whole batch is checked first. Duplicate handles take the last transform. Invalid quaternions, stale handles and non-finite components reject the batch.

```ts
const runner = sm.getRootSceneNode().createChildSceneNode("Runner");
sm.setNodeTransforms(
  new BigUint64Array([runner.handle]),
  new Float32Array([2, 0, -4, 0, 0, 0, 1, 1, 1, 1])
);
```

## WebGPU frame pacing

`OgreRoot.startRenderingLoop()` allows two WebGPU frames in flight when the configured browser canvas exposes its queue. A completion notification releases each slot and the next animation request keeps the browser’s real timestamp. The normal animation loop remains available on WebGL 2 and browsers without queue access. Manual calls to `renderOneFrame()` keep their synchronous semantics.

When providing your own loop for `MeshRenderer`, create the pacer once after configuring the surface. Create a new one if you replace the device.

```ts
import { FramePacer } from "@ogre-wm/sdk/procedural";

const pacer = renderer.backend() === "webgpu" ? FramePacer.forCanvas(canvas) : undefined;
function frame(timestamp: number) {
  updateRace(timestamp);
  renderer.draw(view, lights, visible);
  pacer?.submitted();
  if (pacer) pacer.requestFrame(frame);
  else requestAnimationFrame(frame);
}
requestAnimationFrame(frame);
```

Call `submitted()` only after the last submission of each rendered frame. `inFlight` counts unresolved GPU completions. `await pacer.drain()` waits for the pending notifications at that moment. This bounds the queue without synchronously blocking on a readback or forcing the GPU to idle after every frame.

Pass a ceiling to `FramePacer.forCanvas(canvas, 3)` if a view benefits from additional GPU overlap. Use `pacer.requestFrame(frame, 2)` to tighten the limit on the same queue for a more latency-sensitive view. The limit must be a positive integer up to the configured ceiling. Pending submissions continue to count when switching views. The default ceiling remains two.

## Procedural scenes

The optional `@ogre-wm/sdk/procedural` entry point builds indexed primitives, custom vertex streams, camera poses, skins and materials in TypeScript. It has no runtime dependencies. Import it separately from the glTF scene manager. Both paths can use the same OgreWM GPU pipeline.

```ts
import {
  Scene, Mesh, BoxGeometry, MeshStandardMaterial, PerspectiveCamera,
  Matrix4, Frustum
} from "@ogre-wm/sdk/procedural";

const scene = new Scene();
const cube = new Mesh(new BoxGeometry(), new MeshStandardMaterial({ color: 0x36caca }));
scene.add(cube);
const eye = new PerspectiveCamera(55, 16 / 9, 0.1, 100);
eye.position.z = 5;
scene.updateMatrixWorld();
eye.updateMatrixWorld();
const clip = new Frustum();
clip.setFromProjectionMatrix(new Matrix4().multiplyMatrices(eye.projectionMatrix, eye.matrixWorldInverse));
console.log(clip.intersectsObject(cube));
```

Nodes store local rotations in synchronized quaternion and Euler form. Updating the root refreshes changed world transforms and descendants, including hidden bones. Call `updateProjectionMatrix()` after lens or viewport edits. Geometry and materials describe CPU data. Use the scene renderer below to upload and submit visible objects, or provide your own draw list to the streaming API. The module supports rigid subtree cloning and closest triangle hits via `projectSurface`. It does not implement arbitrary shader callbacks, render targets or a general scene importer.

### Render, profile and reset a scene

```ts
import init, { MeshRenderer } from "@ogre-wm/sdk/wasm-webgl";
import { ProceduralRenderer } from "@ogre-wm/sdk/procedural";

await init();
const device = await MeshRenderer.create(canvas, false);
const renderer = new ProceduralRenderer(device);
const gpuTimestamps = renderer.profiler.enable();
renderer.render(scene, eye);
console.log(gpuTimestamps, renderer.profiler.latest, renderer.resources());
```

The renderer owns the supplied device. It collects visible meshes and sprites, batches static instances, handles up to four point or directional lights, and sends current skin palettes and morph weights. A custom `materials` factory may supply a device-local resolver. The optional third argument to `render` accepts a `foreground` scene and camera, a `foregroundScale`, and an `extraTransform(mesh, world)` callback for an additional regular mesh draw such as a planar reflection. Use a separate matrix for the returned transform.

- Set `material.needsUpdate = true` after parameter edits and `texture.needsUpdate = true` after changing pixels, image or UV settings. Texture channels on one material share a UV transform. Mark position buffers with `DynamicDrawUsage` before upload and flag `position.needsUpdate` after edits. Keep topology fixed. Morph targets are relative deltas.
- Use `ormMap` for linear red occlusion, green roughness and blue metalness. A standalone `roughnessMap` supplies green when no ORM map is present. `aoStrength`, `clearcoat` and `clearcoatRoughness` control the lobes and occlusion. The default resolver and custom resolvers can share `packPbrMaterial` and `preparePbrPixels`.
- Profiling is off by default. Calling `profiler.enable()` starts CPU measurements and returns whether GPU timestamps are available. `latest` reports collection and submission time in ms, draw and instance counts, transfer bytes and new buffer counts. `latest.gpu` is null while pending or unsupported. Check its sequence for a new sample. WebGPU can time pre-skinning, shadows, the scene and postprocessing. Pass intervals can overlap. Busy readback slots skip samples. Use `profiler.enable(false)` to stop.
- `resources()` reports meshes, materials, textures and resident asset budget bytes. These exclude render targets and other device overhead. Edits can create additional resident records. Call `reset()` at a scene boundary to free the entire asset scope and invalidate cached handles. The next draw uploads visible assets again. Call `dispose()` once finished.
- `observeSurface(canvas, backend, lost, recreate)` returns an unsubscribe function. Stop submitting on loss. On the recreation callback, unsubscribe, dispose the old renderer, create a fresh device and frame pacer, reapply size and environment, then redraw the CPU scene. WebGL waits for context restoration. WebGPU requires access to the configured device.

### Layer animation and solve limbs

```ts
import { LayeredAnimationController, DampedSpring, TwoBoneIK } from "@ogre-wm/sdk/procedural";

const animation = new LayeredAnimationController({ head, neck })
  .add({ name: "look", mode: "additive", mask: { head: 1, neck: .4 },
    tracks: {
      head: (t, pose) => { pose.rotation.y = .2 * Math.sin(t) },
      neck: (t, pose) => { pose.rotation.y = .1 * Math.sin(t) }
    } })
  .fadeTo("look", 4, .5, 0);
animation.seek(2);
const sway = new DampedSpring(2, .8).cycle(3, 180, t => Math.sin(2 * Math.PI * t / 3));
tail.rotation.z = .15 * sway(2);
const leg = new TwoBoneIK();
const reachable = leg.solve(hip, hoof, pole, upperLength, lowerLength);
```

Add layers in evaluation order. Override tracks start at the current pose and additive tracks start at identity. Each seek samples from the captured rest pose. Use `advance(dt)` for playback and `seek(seconds)` for a replay. `cycle` prepares a seekable periodic spring. Use `step(dt, target)` for interactive motion. IK inputs are points in a common space. Read the solver's reusable `joint` and `end` vectors before the next solve. Unreachable targets clamp to the available segment lengths.

## Streaming procedural meshes

Use the exported `MeshRenderer` from either WASM subpath when your application already maintains visibility and a draw list. The generated TypeScript declarations describe the typed arrays. This renderer owns its canvas and resources independently of `OgreRoot`. Pass `true` to `create` to force WebGL 2 with the WebGL bundle or `false` for WebGPU.

```ts
import init, { MeshRenderer } from "@ogre-wm/sdk/wasm-webgpu";

await init();
const renderer = await MeshRenderer.create(canvas, false);
try {
  const mesh = renderer.mesh(new Float32Array([
    -1, -1, 0,  0, 0, 1,  0, 0,
     1, -1, 0,  0, 0, 1,  1, 0,
     0,  1, 0,  0, 0, 1, .5, 1
  ]), new Uint32Array([0, 1, 2]), false, true, false);
  const material = renderer.material([1, .3, .2, 1, .7, 0, 0, 0, 0, -1, -1, -1, 1, 1, -1]);
  renderer.update(mesh, 2, [0, .8, 0], [0, 0, 1]);
  renderer.draw(
    [0, 0, 4, 0, 0, -1, 0, 1, 0, Math.PI / 3, .1, 100, 0, 0],
    [0, 0, -1, 1, 1, 1, 2, 0],
    [mesh, material, 0, 1, 1,0,0,0, 0,1,0,0, 0,0,1,0, 0,0,0,1]
  );
} finally {
  renderer.free();
}
```

- `mesh(vertices, indices, skinned, dynamic, colored)` takes interleaved XYZ, normal XYZ, UV, optional linear RGB, then optional four joint indices and four weights. Indices are unsigned 32-bit integers. Dynamic meshes retain a CPU copy. Use `update` with a first vertex offset and matching position and normal arrays for a fixed-topology range.
- Material rows contain linear RGBA, roughness, metallic, emissive RGB, albedo/normal/emissive texture IDs (−1 for absent), normal scale, double-sided flag and alpha mode (−1 opaque, −2 blend, otherwise mask cutoff). Legacy 15-float rows remain valid. Extended 19-float rows append the ORM texture ID, occlusion strength, clearcoat and clearcoat roughness. Upload RGBA8 via `texture(width, height, bytes, srgb)`.
- To recolor parts of one shared mesh, pass `{ regions: new Float32Array(16) }` as the third argument to `packPbrMaterial`. The resulting 35-float row appends four groups of linear RGB (0–4) and cutoff (0–1). In this mode encode the mesh's vertex RGB as neutral brightness, region ID (0 for unchanged, 1–4 for the corresponding group) and gradient coordinate (0–1). Keep IDs constant within a triangle by splitting vertices at seams. A positive cutoff tints albedo below that coordinate with a soft edge of ±0.025, retaining texture detail. Zero disables the tint. Brightness scales both albedo and emission. Omit `regions` for normal RGB vertex colors. For translucent markings, `CharacterAppearance` adds overlay IDs 5–8. Its 55-float row appends four RGB and cutoff groups followed by four opacities.
- Custom shaders that share the material binding need a 288-byte uniform. The four region vectors start at byte 64, the four overlay vectors at byte 128, the opacity vector at byte 192, the four per-slot UV transform vectors (`offset.xy`, `scale.xy`) at byte 208, and the packed UV rotation vector (`vec4<f32>`) at byte 272. Each vector is a `vec4<f32>`.
- For animation, register all `shape(mesh, positionDeltas, normalDeltas)` arrays on a dynamic mesh before its first `morph` or `instance`. Use an empty array for no normal deltas. Create independent copies with `instance(mesh)` sharing rest data, targets and GPU indices. Calling `morph(id, weights)` evaluates absolute weights in registration order. The GPU can evaluate 12 active target channels with up to three contributions per vertex. Positions keep their f32 bits. Signed normal deltas that fit a byte in steps of 1/256 are packed exactly. Other contributions update a compact prefix on the CPU. When every contribution fits, instances share the same GPU vertex and index buffers, including during a replay seek. Use `skin(slot, matrices)` for up to 64 column-major joint matrices per slot, numbered 1–256.
- `draw` accepts a 14-float camera row, up to four light rows and up to 65,536 visible object rows. Camera fields are eye XYZ, forward XYZ, up XYZ, vertical field of view in radians, near, far and lens shift XY. Light rows are direction or position XYZ, RGB, intensity and range. Directional range is zero. Object rows are mesh ID, material ID, palette slot (0 for none), shadow flag and column-major world matrix.
- After a successful draw, `last_upload_bytes()`, `last_vertex_allocations()` and `last_index_allocations()` describe mesh and palette transfers since the preceding draw. They exclude textures, per-frame uniforms and instance transforms. The renderer limits retained mesh, texture, material and target data to 256 MiB. Read `resource_stats()` for counts and bytes. Call `reset_resources()` to invalidate all IDs while keeping the device or `free()` to release the pool.

Rust clients can still construct the same 56-byte asset `Vertex`. Custom GPU pipelines using the bundled shaders must account for the updated 120-byte stream vertex with `color_tangent: vec4<f32>` (linear RGB + 13-bit octahedral packed explicit tangent + 1-bit handedness) at location 9 and three Uint32x4 displacements at 10, 11 and 15. The 112-byte instance stores the transform and three Float32x4 blend weight vectors at locations 12–14. Exhaustive Rust matches on `ProjectionType` must handle `ShiftedPerspective`.

On WebGPU, the renderer can prepare shadow positions once per frame for up to 32 large single-pose batches. The position budget is 2,097,152 vertices (32 MiB) across all batches. Eligible characters and their ground-plane reflections reuse world-space poses. Copies with other transforms can reuse a local pose. The renderer shares UV and color data only between draws using the same vertex buffer.

The combined buffer grows on demand up to 128 MiB, subject to the device storage binding limit. Use `pose_buffer_bytes()` to check the retained allocation. In Rust, `PbrRenderer::set_pose_reuse(false)` disables the extra pose data while keeping shadow positions. Small, multi-instance and over-budget draws use vertex skinning. WebGL 2 always uses vertex skinning.

For a controlled studio view, `renderer.shadow_extent(towards, away)` enables conservative per-caster shadow culling on both backends. Supply bounds in positive world units along the camera forward axis, measured from **each caster's model origin**. Include all deformed vertices, projected shadows on every receiver, reflections and the shadow filter footprint. The renderer accounts for overlap between adjacent cascades. Multi-instance batches stay in every tile. Clear the hint with `renderer.shadow_extent(0, 0)` when the bounds are unknown or the camera, light, geometry or receiver layout changes. Underestimating the distances can clip shadows. Resource reset also clears the hint.

The full-resolution compositor assumes a 1:1 scene texture and output. Centre and diagonal taps use clamped integer coordinates. Fractional bloom offsets retain linear sampling. If integrating the PBR shader directly, use `fs_main` for alpha-tested materials. `fs_unmasked` ignores the alpha threshold and allows early depth rejection.

## 3D parade ring

Use `ParadeRing` from `@ogre-wm/sdk/procedural` for a pre-race lineup or a rotating model display. Models stand on the XZ plane, face local −Z and keep their original pose hierarchies. The ring owns the parent slots. Start with a perspective camera on the +Z side of the scene.

```ts
import { ParadeRing, PerspectiveCamera, Scene, Vector3, type Spatial } from "@ogre-wm/sdk/procedural";

function preview(models: readonly Spatial[]) {
  const scene = new Scene();
  const camera = new PerspectiveCamera(32, 16/9, .1, 45);
  camera.position.set(0, 1.36, 8.5);
  camera.lookAt(0, 1.07, 0);
  const ring = new ParadeRing(models.length, { spacing: 2.3, depth: 2.65 });
  models.forEach((model, i) => ring.slots[i]!.add(model));
  scene.add(ring.root);
  const bounds = new Vector3(.85, 2.19, 2.8);
  return {
    scene, camera, ring,
    previous() { ring.step(-1); },
    next() { ring.step(1); },
    update(dtSeconds: number) {
      ring.advance(dtSeconds);
      scene.updateMatrixWorld();
      camera.updateMatrixWorld();
    },
    tap(x: number, y: number) {
      const slot = ring.pick(x, y, camera, bounds);
      if (slot !== null) ring.focus(slot);
    },
  };
}
```

Call `update` before submitting the visible meshes to the renderer. Pass normalized canvas coordinates to `tap`, with the top left at (0, 0). Picking intersects oriented bounding boxes on the CPU. Size is full width, height and length in model units. Use `ring.project(slot, point, camera, out)` to anchor a label to a model-local point.

Bind directional controls to `step(-1)` and `step(1)`. Each press advances the destination by one place, preserving direction and speed even across a full lap. Use `focus(index)` for the shortest route to a specific model. Both methods accept a second argument of `true` for instant selection or reduced motion. Indices wrap and a new selection can interrupt a turn. `inspect(radians)` sets the centre model’s additional yaw until the next selection. To reframe in portrait, call `setLayout(spacing, 1)` for one neighbour on each side and recompute the camera projection. Detach the models with `removeFromParent()` before returning them to another scene. The ring allocates no mesh or GPU resources.

## Subpath Exports

- `@ogre-wm/sdk/procedural` exports procedural scene primitives, `ProceduralRenderer`, animation, IK, profiling, `ParadeRing` and the optional `FramePacer`.

- `@ogre-wm/sdk`: Core `OgreRoot`, `SceneManager`, `SceneNode`, `OrbitCameraController`
- `@ogre-wm/sdk/adapters/react`: `mountOgreForReact` lifecycle mount helper
- `@ogre-wm/sdk/adapters/vue`: `mountOgreForVue` and `createOgreVueDirective`
- `@ogre-wm/sdk/worker` & `@ogre-wm/sdk/worker-host`: `OffscreenCanvas` Web Worker client & host
- `@ogre-wm/sdk/xr`: `WebXrController`
- `@ogre-wm/sdk/wasm-webgpu`: Slim WebGPU-only WASM package (`< 400 KB` gzip)
- `@ogre-wm/sdk/wasm-webgl`: On-demand WebGL 2 fallback WASM package

## License

MIT
