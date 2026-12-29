# @ogre-wm/sdk

**English** · [繁體中文](https://github.com/RoadWalkerTT/ogre-web-mobile/blob/main/packages/sdk/README.zh-Hant.md) · [简体中文](https://github.com/RoadWalkerTT/ogre-web-mobile/blob/main/packages/sdk/README.zh-Hans.md)　|　[Documentation](https://github.com/RoadWalkerTT/ogre-web-mobile/blob/main/docs/README.en.md)

Cross-platform OGRE-style 3D rendering SDK powered by a single Rust `wgpu` WebAssembly core (WebGPU with a 400 KiB gzip budget and automatic WebGL 2 fallback).

- **Live WebGPU Playground**: https://roadwalkertt.github.io/ogre-web-mobile/
- **Repository & Full Documentation**: https://github.com/RoadWalkerTT/ogre-web-mobile

## Installation

**Releases are paused.** Build from `main` while the current prebuilt packages are unavailable. Some older downloads have been withdrawn. Use the [Web build requirements](https://github.com/RoadWalkerTT/ogre-web-mobile/blob/main/README.en.md#requirements) for this repository.

Clone `main` into a new directory outside any previous checkout. Keep old branches separate. Run the build commands from the new repository root.

```bash
git clone --single-branch --branch main --no-tags https://github.com/RoadWalkerTT/ogre-web-mobile.git ogre-web-mobile-clean
cd ogre-web-mobile-clean
```

```bash
rustup target add wasm32-unknown-unknown
npm ci
npm run pack:web
```

Replace `FILE.tgz` below with the exact filename printed by `pack:web`. The local version includes a content fingerprint. Keep the printed SHA-256 for comparison if you transfer the archive. From the repository root, verify the packaged SDK in Chromium.

```bash
npx playwright install chromium
node scripts/verify-packed-web.mjs target/web-sdk/FILE.tgz
```

From your **application directory** alongside `ogre-web-mobile-clean`, install the verified archive. Adjust the relative path for other layouts.

```bash
npm install ../ogre-web-mobile-clean/target/web-sdk/FILE.tgz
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

## Interactive scenes

Use the last completed frame for labels and selection. Coordinates start at the top left of the canvas in CSS pixels. Matrix storage is column-major. A zero mask disables picking. Triangle queries use undeformed vertices for skinned geometry. After zoom or rotation, add the translation from `frame.panToAnchor(anchor, x, y)` to both eye and target. The app controls its gestures.

For sparse edits use `sm.updateInstances(handles, patch)` with distinct live entity handles. Euler transforms use nine floats per row (XYZ position, pitch/yaw/roll in radians, XYZ scale). Visibility and material columns are optional. `sm.getInstanceUploadStats()` reports packed rows, bytes and writes for the last submission. Destroying a subtree unlinks its JS children. Release managed mesh handles only after detaching their users.

Pass `signal` to cancel startup and `onDeviceLost` to handle renderer loss. Use `root.suspend()` while hidden. If `root.resume()` returns `"recreate"`, rebuild the scene on a fresh surface. Use `releaseContextOnDispose` only for a dedicated canvas. Sample `root.diagnoseFrame()` immediately after drawing a known non-uniform image.

```ts
const entity = cube.attachNewEntity("Marker", 0, 0);
sm.setEntityQuery(entity.handle, { id: "marker", mask: 2 });
root.renderOneFrame();
const frame = root.getFrameProjection(canvas.clientWidth, canvas.clientHeight);
const pixel = frame?.worldToScreen({ x: 0, y: 0, z: 0 });
if (frame && pixel && !pixel.clipped) {
  const ray = frame.screenToRay(pixel.x, pixel.y);
  const hits = sm.pickEntitiesAtScreen(pixel.x, pixel.y, { frame, mask: 2, radius: 4, limit: 8 });
  console.log(ray, hits.map(hit => hit.id));
}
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

## Scheduling panel updates and importing maps

When the application owns its loop, call `root.frameBudget.beginFrame()` at the start of each tick and `finishFrame()` after drawing. The built-in loop does both. Queue small independent panel or diagnostic updates under stable keys. A newer update replaces the pending one. The scheduler starts at most one job per tick, gives priority to rendering and lets the oldest job run after three busy ticks. Jobs run synchronously to completion. Keep input, simulation, submission and saving on the main loop.

```ts
const group = sm.createBoxInstances(sm.getRootSceneNode(), [
  { id: "path-7", material: 0, position: [0, 0, 0], scale: [1, 0.1, 1] },
  { id: "rail-7", material: 0, position: [0, 2, 0], scale: [1, 0.1, 0.2], mask: 2 },
]);
root.frameBudget.beginFrame();
root.renderOneFrame();
root.frameBudget.enqueue("inspector", () => {
  const hit = sm.pickEntitiesAtScreen(80, 80, { mask: 2, limit: 1 })[0];
  if (hit) console.log(hit.id);
});
root.frameBudget.finishFrame();
```

Use `group.handles` with `sm.updateInstances()` for later edits. IDs must be unique within the group. The optional rotation is pitch, yaw and roll in radians. Call `root.frameBudget.cancel("inspector")` and `group.dispose()` when replacing this view. Unrelated scene nodes remain live.

WebGPU records eligible stable opaque draws and shadow cascades as render bundles. Backends and scenes without this support retain their direct path. The procedural renderer can upload a contiguous set of independent joint palettes in one call. Characters sharing a rig can retain different poses.

`root.setBundlePolicy("adaptive")` is the WebGPU default. Small or changing layouts submit directly. Stable medium layouts can reuse cascade commands and large layouts can also reuse the main pass. To compare strategies, request `"direct"`, `"shadows"` or `"full"`. The call returns false on unsupported backends. Eligibility and resource checks still apply. Compatible shared meshes can process multiple independent poses in one compute dispatch and instance the shadow draw.

Use `root.setSceneReuse(true)` for rigid scenes that change less often than the display refreshes. The default is off. On an exact match the renderer keeps the HDR scene and bloom, runs the final compositor and presents. `root.lastSceneReused()` reports whether the last submission took this path. A reused frame has zero queued scene draws. A changed camera, light, material, instance or target forces a redraw. Skinned meshes, debug views and scenes over 4,096 batches or 8 MiB of instance data use the full path.

Call `const trace = root.frameBudget.startProfiling(8192)` before the next frame. A host loop may call `trace.mark("simulation")`, `trace.mark("hud")` and `trace.mark("save")` immediately after each stage. The root marks preparation and submission. Use `trace.snapshot()` off the render path and `root.frameBudget.stopProfiling()` when finished. The profiler retains the latest 1–65,536 completed intervals, in milliseconds. Percentiles cover this window. Counts and maximum cover the entire session. Each interval includes work after its first callback and time outside measured stages, including browser scheduling. GPU timestamps are independent.

WebGPU can compact up to 32 consecutive eligible rigid opaque draws of at least 128 instances each, totalling 2,048–16,384 instances with verified unit bounds. Sparse updates reprocess the touched draw ranges. Camera changes recheck the whole stream. Shadows and picking keep the original data. Other workloads remain on the normal path.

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

For offline playback, `FramePacer.forCanvas(canvas, 12, 3)` allows up to 12 frames in flight and requests one completion for every three submissions. Partial groups count towards the limit until fenced. Use `await pacer?.drain()` before timing ends or the queue is replaced. Interactive defaults remain two frames and one notification per submission.

Call `submitted()` only after the last submission of each rendered frame. `inFlight` counts submitted frames whose completion has yet to be confirmed. `await pacer.drain()` fences any partial group and waits for all earlier submissions. This bounds the queue without synchronously blocking on a readback or forcing the GPU to idle after every frame.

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
