// Exercise the SDK Quick Start from the verified npm archive alone.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { once } from "node:events";
import { readFileSync } from "node:fs";
import { createServer } from "node:http";
import { createRequire } from "node:module";
import { resolve } from "node:path";
import { fileURLToPath } from "node:url";

const digest = data => createHash("sha256").update(data).digest("hex");

function packedModules(archive) {
  const verifier = fileURLToPath(new URL("./package-web-sdk.py", import.meta.url));
  const result = execFileSync("python3", ["-B", verifier, "--verify", archive], { encoding: "utf8", stdio: "pipe" });
  // Pin all subsequent tar reads to the bytes verified by the packaging tool.
  const input = readFileSync(archive);
  const sha = digest(input);
  assert(result.trimEnd().split("\n").at(-1).startsWith(`SHA256 ${sha} `), "Archive changed after verification");
  const read = key => execFileSync("tar", ["-xzOf", "-", "package/" + key], {
    input, stdio: "pipe", maxBuffer: 48 * 1024 * 1024, env: { PATH: process.env.PATH },
  });
  const manifest = JSON.parse(read("dist/runtime-manifest.json"));
  assert.equal(manifest.exports["."].import, "./dist/index.js");
  for (const name of ["wasm-webgpu", "wasm-webgl"]) {
    assert.equal(manifest.exports["./" + name].import, `./${name}/ogre_wasm.js`);
  }
  const modules = new Map();
  for (const [key, file] of Object.entries(manifest.files)) {
    if (!/^(?:dist\/(?:[\w-]+\/)*[\w-]+\.js|wasm-(webgpu|webgl)\/ogre_wasm(?:\.js|_bg\.wasm))$/.test(key)) continue;
    const data = read(key);
    assert.equal(digest(data), file.sha256, "Mismatched SDK module");
    modules.set("/" + key, data);
  }
  console.log("Verified SDK archive SHA256", sha);
  return modules;
}

const html = `<!doctype html><meta charset="utf-8"><link rel="icon" href="data:,">
<style>body{margin:0}canvas{display:block}</style>
<canvas width="384" height="320" id="ogre-canvas"></canvas>`;

// Compare actual compositor screenshots. Counting draws alone misses blank output.
async function compare(frames) {
  const [empty, cube] = await Promise.all(frames.map(async frame => {
    const bytes = Uint8Array.from(atob(frame), c => c.charCodeAt(0));
    const bitmap = await createImageBitmap(new Blob([bytes], { type: "image/png" }));
    const ctx = new OffscreenCanvas(384, 320).getContext("2d");
    ctx.drawImage(bitmap, 0, 0);
    bitmap.close();
    return ctx.getImageData(0, 0, 384, 320).data;
  }));
  let center = 0;
  let border = 0;
  for (let i = 0; i < cube.length; i += 4) {
    const x = Math.abs(i / 4 % 384 - 192);
    const y = Math.abs(Math.floor(i / 4 / 384) - 160);
    const delta = Math.abs(cube[i] - empty[i]) + Math.abs(cube[i+1] - empty[i+1]) + Math.abs(cube[i+2] - empty[i+2]);
    if (delta > 24) {
      if (x < 72 && y < 72) center++;
      if (x > 160 || y > 128) border++;
    }
  }
  return { center, border };
}

// Drive the actual packed modules. Compare every presented RGBA channel,
// so a skipped main pass cannot hide stale bloom, shadow or depth state.
async function checkProperties(scene, backend, timer) {
  const fc = createRequire(new URL("../packages/sdk/package.json", import.meta.url))("fast-check");
  const seed = Number(process.env.FC_SEED ?? 0x4f475245);
  const numRuns = Number(process.env.OGRE_GPU_CASES ?? 12);
  assert(Number.isSafeInteger(seed) && Number.isSafeInteger(numRuns) && numRuns > 0);
  const settings = fc.record({
    policy: fc.constantFrom("direct", "shadows", "full", "adaptive"),
    x: fc.integer({ min: -8, max: 8 }),
    exposure: fc.integer({ min: 6, max: 20 }),
    tint: fc.integer({ min: 0, max: 255 }),
    shadows: fc.boolean(), bloom: fc.boolean(), fxaa: fc.boolean(), msaa: fc.boolean(),
  });
  const result = await fc.check(fc.asyncProperty(settings, async config => {
    timer.refresh(); // Bound each case even when running a longer stress test.
    await scene.evaluate((s, args) => s.compareFrames(args), config);
  }), { seed, numRuns });
  if (result.failed) {
    const cause = result.errorInstance?.message?.split("\n")[0];
    throw Error("GPU property failed " + JSON.stringify({ seed, backend, path: result.counterexamplePath, input: result.counterexample, cause }));
  }
  console.log(backend, numRuns, "generated GPU cases matched direct rendering");
}

async function check(browser, origin, backend, lighting, combined = false, casters = false, properties = false) {
  const page = await browser.newPage({ viewport: { width: 384, height: 320 }, serviceWorkers: "block" });
  const errors = [];
  // Also bound older SDK startup paths without AbortSignal support.
  const timer = setTimeout(() => void page.close(), 60_000);

  page.on("pageerror", error => errors.push(error.message));
  page.on("console", msg => {
    if (msg.type() === "error" || (msg.type() === "warning" && /WGSL|GPUValidationError|invalid /i.test(msg.text()))) {
      errors.push(msg.text());
    }
  });
  await page.route("**/*", route => new URL(route.request().url()).origin === origin ? route.continue() : route.abort());
  try {
    await page.goto(origin);
    const scene = await page.evaluateHandle(async ({preferredBackend,combined,lighting,casters}) => {
      const { OgreRoot, OrbitCameraController } = await import("/dist/index.js");
      const canvas = document.querySelector("#ogre-canvas");
      const ready = [];
      const root = await OgreRoot.create({
        canvas, sceneName: "HelloOgreWM", preferredBackend, strictRendering: true,
        loadWebGpuWasm: () => combined ? import("/wasm-webgl/ogre_wasm.js") : import("/wasm-webgpu/ogre_wasm.js"),
        loadWebGlWasm: () => import("/wasm-webgl/ogre_wasm.js"),
        onDeviceLost: event => console.error("Renderer lost", event.source),
        onReady: event => ready.push(event.stage),
      });
      if (root.canvas !== canvas || root.backend !== preferredBackend || root.isSimulated) {
        throw new Error("Incorrect canvas, simulated renderer or wrong backend");
      }
      // Defer compilation of the default two-light program until observed.
      if (lighting && preferredBackend === "webgl2") root.setLights([]);
      const orbit = new OrbitCameraController(root, canvas, { distance: 5 });
      const sm = root.getSceneManager();
      const node = sm.getRootSceneNode().createChildSceneNode("HeroCube");
      const entity = node.attachNewEntity("CubeEntity", 0, 0);
      node.setRotationEuler(0.2, 0.4, 0);
      return {
        async render(visible) {
          node.setPosition(visible ? 0 : 1000, 0, 0);
          const stats = root.renderOneFrame();
          const diagnostic = visible ? root.diagnoseFrame?.() : undefined;
          const hit = sm.pickEntityAtScreen(0.5, 0.5);
          if (stats.instanceCount !== Number(visible) || (visible
                ? hit?.name !== "CubeEntity" || hit.entityHandle !== entity.handle || !stats.queuedDrawCalls
                : hit !== null)) throw new Error("Cube draw or center pick did not match visibility");
          await new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)));
          return { draws: stats.queuedDrawCalls, ready, diagnostic, upload: sm.getInstanceUploadStats?.() };
        },
        repeat() {
          if (!sm.getInstanceUploadStats) return;
          root.renderOneFrame();
          return sm.getInstanceUploadStats();
        },
        compareFrames({ policy, x, exposure, tint, shadows, bloom, fxaa, msaa }) {
          const webgpu = preferredBackend === "webgpu";
          const sample = new OffscreenCanvas(canvas.width, canvas.height).getContext("2d", { willReadFrequently: true });
          const draw = expectedReuse => {
            const stats = root.renderOneFrame();
            if (stats.instanceCount !== 1 || root.lastSceneReused() !== expectedReuse ||
                (stats.queuedDrawCalls === 0) !== expectedReuse) throw Error("Unexpected reuse or draw count");
            sample.drawImage(canvas, 0, 0);
            return new Uint32Array(sample.getImageData(0, 0, canvas.width, canvas.height).data.buffer);
          };
          const equal = (a, b) => a.every((value, i) => value === b[i]);
          const motion = x / 20;
          root.setSceneReuse(false);
          if (webgpu && !root.setBundlePolicy(policy)) throw Error("Missing bundle policy");
          root.setClearColor(0.05, tint / 1024, 0.12, 1);
          root.setCompositor({ shadowsEnabled: shadows, toneMappingEnabled: true,
            exposure: exposure / 10, bloomIntensity: bloom ? 0.4 : 0, fxaaEnabled: fxaa,
            iblIntensity: 0.35, environment: "studio", msaaSamples: webgpu && msaa ? 4 : 1 });
          root.setSceneReuse(true);
          node.setPosition(motion, 0, 0);
          const first = draw(false);
          if (!equal(first, draw(true))) throw Error("Static frame changed during reuse");
          node.setPosition(motion + 0.25, 0, 0);
          const moved = draw(false);
          if (equal(moved, first)) throw Error("Motion did not reach the canvas");
          if (!equal(moved, draw(true))) throw Error("Retained an outdated frame");
          root.setSceneReuse(false);
          if (webgpu) root.setBundlePolicy("direct");
          if (!equal(moved, draw(false))) throw Error("Direct and optimized pixels differ");
        },
        retained() {
          if (!root.setSceneReuse) return null; // Historical packages
          if (!root.setSceneReuse(true)) throw Error("No rigid scene reuse");
          const copy = new OffscreenCanvas(canvas.width, canvas.height).getContext("2d", { willReadFrequently: true });
          const draw = reused => {
            const stats = root.renderOneFrame();
            if (root.lastSceneReused() !== reused || (stats.queuedDrawCalls === 0) !== reused
                || stats.instanceCount !== 1) throw Error("Incorrect retained draw");
            copy.drawImage(canvas, 0, 0);
            return new Uint32Array(copy.getImageData(0, 0, canvas.width, canvas.height).data.buffer);
          };
          let previous;
          const check = change => {
            change();
            const full = draw(false);
            const retained = draw(true);
            if (!full.every((v, i) => v === retained[i])) throw Error("Retained pixels differ");
            if (previous && full.every((v, i) => v === previous[i])) throw Error("Scene change had no visible effect");
            previous = full;
          };
          check(() => {});
          check(() => node.setPosition(.4, 0, 0));
          check(() => root.setClearColor(.04, .14, .35, 1));
          check(() => root.setCompositor({ exposure: 1.7, bloomIntensity: .45, shadowsEnabled: true,
            toneMappingEnabled: true, fxaaEnabled: true, iblIntensity: .35, environment: "studio" }));
          check(() => root.setCameraPosition(1, 2, 6));
          check(() => {
            const id = sm.getMaterialCount();
            sm.loadOgreMaterialScript("material Tint\n{\n technique\n {\n  pass\n  {\n   diffuse 0.7 0.04 0.18 1\n  }\n }\n}");
            if (sm.getMaterialCount() !== id + 1) throw Error("Could not create test material");
            sm.setEntityMaterial(entity.handle, id);
          });
          check(() => {
            root.resize(canvas.width + 32, canvas.height + 16);
            copy.canvas.width = canvas.width;
            copy.canvas.height = canvas.height;
          });
          sm.setEntityVisible(entity.handle, false);
          const hidden = root.renderOneFrame();
          if (hidden.instanceCount || root.lastSceneReused()) throw Error("Reused an empty scene");
          sm.setEntityVisible(entity.handle, true);
          const restored = draw(false);
          if (!restored.every((v, i) => previous[i] === v)) throw Error("Failed to restore the cube");
          draw(true);
          root.setSceneReuse(false);
          draw(false);
          draw(false);
          return 8;
        },
        lights() {
          // A fourth zero-energy light forces the general shader without
          // changing the mathematical result. Observe actual pipeline use.
          const webgpu = preferredBackend === "webgpu";
          // Verify real index bindings in the two WebGPU SDK packages. The
          // marker meshes below draw only three indices, the cube draws 36.
          const cubeBindings = new Map();
          if (webgpu && casters) {
            const kind = new WeakMap(), current = new WeakMap();
            const observe = (proto, method, classify) => {
              const original = proto[method];
              proto[method] = function (descriptor) {
                const encoder = original.call(this, descriptor);
                kind.set(encoder, classify(descriptor));
                return encoder;
              };
            };
            observe(GPUCommandEncoder.prototype, "beginRenderPass", d => d.colorAttachments.length ? "color" : "depth");
            observe(GPUDevice.prototype, "createRenderBundleEncoder", d => d.colorFormats.length ? "bundleColor" : "bundleDepth");
            for (const proto of [GPURenderPassEncoder.prototype, GPURenderBundleEncoder.prototype]) {
              const set = proto.setIndexBuffer, draw = proto.drawIndexed;
              proto.setIndexBuffer = function (...args) {
                current.set(this, args);
                return set.apply(this, args);
              };
              proto.drawIndexed = function (...args) {
                if (args[0] === 36) {
                  const [buffer,format,offset=0] = current.get(this);
                  const pass = kind.get(this);
                  if (!pass || format !== "uint16" || offset || buffer.size !== 72 ||
                      (cubeBindings.has(pass) && cubeBindings.get(pass) !== buffer))
                    throw Error("Invalid or unstable cube indices in " + pass);
                  cubeBindings.set(pass, buffer);
                }
                return draw.apply(this, args);
              };
            }
          }
          const variants = new WeakMap();
          let builds = 0, used, bundles = 0;
          if (typeof GPUDevice !== "undefined") {
            const create = GPUDevice.prototype.createRenderPipeline;
            GPUDevice.prototype.createRenderPipeline = function (descriptor) {
              const pipeline = create.call(this, descriptor);
              if (descriptor.fragment?.constants?.FIXED_SUNS === 3) {
                builds++;
                variants.set(pipeline, descriptor.fragment.constants.COATED === 0 ? "plain" : "coat");
              }
              return pipeline;
            };
            for (const proto of [GPURenderPassEncoder.prototype, GPURenderBundleEncoder.prototype]) {
              const set = proto.setPipeline;
              proto.setPipeline = function (pipeline) {
                const kind = variants.get(pipeline);
                if (kind && proto === GPURenderPassEncoder.prototype) used = kind;
                if (kind && proto === GPURenderBundleEncoder.prototype) variants.set(this, kind);
                return set.call(this, pipeline);
              };
            }
            // Replaying an existing bundle does not call setPipeline again.
            const finish = GPURenderBundleEncoder.prototype.finish;
            GPURenderBundleEncoder.prototype.finish = function (...args) {
              const bundle = finish.apply(this, args);
              if (variants.has(this)) variants.set(bundle, variants.get(this));
              return bundle;
            };
            const execute = GPURenderPassEncoder.prototype.executeBundles;
            GPURenderPassEncoder.prototype.executeBundles = function (commands) {
              bundles++;
              for (const bundle of commands) used ||= variants.get(bundle);
              return execute.call(this, commands);
            };
          }
          const copy = new OffscreenCanvas(canvas.width, canvas.height).getContext("2d", { willReadFrequently: true });
          function draw(lights, eligible = false, coated = false) {
            used = undefined;
            root.setLights(lights).renderOneFrame();
            const expected = webgpu && eligible ? (coated ? "coat" : "plain") : undefined;
            if (used !== expected) throw Error("Incorrect light pipeline, expected " + expected + " and got " + used);
            copy.drawImage(canvas, 0, 0);
            return copy.getImageData(0, 0, canvas.width, canvas.height).data;
          }
          const sun = { type: "directional", direction: [.3,-1,-.5], color: [1,.8,.7], intensity: 1 };
          const fill = { ...sun, direction: [-.8,.2,-1], color: [.1,.4,1] };
          const rim = { ...sun, direction: [-1,-.5,.1], intensity: .8 };
          const point = { type: "point", position: [1,2,3], color: [.1,.9,.1], intensity: 4, range: 10 };
          const rig = [sun, fill, rim];
          const baseline = draw([...rig, { ...point, intensity: 0 }]);
          const pixels = draw(rig, true);
          let changedPixels = 0, maxDelta = 0;
          for (let i = 0; i < pixels.length; i += 4) {
            const delta = Math.max(...[0,1,2,3].map(j => Math.abs(pixels[i+j] - baseline[i+j])));
            if (delta) changedPixels++;
            maxDelta = Math.max(maxDelta, delta);
          }
          if (maxDelta > 3) throw Error("Three-light shader exceeded pixel tolerance");
          const initial = builds;
          if (initial !== Number(webgpu)) throw Error("Expected one lazy three-light pipeline");
          for (const lights of [[], [sun], [sun, point, rim], [sun, fill, rim, point], [sun, sun, sun]]) {
            const changed = draw(lights, lights.length === 3 && lights[1] === sun);
            if (changed.every((n, i) => n === pixels[i])) throw Error("Lighting change was ignored");
            const restored = draw(rig, true);
            if (builds !== initial || restored.some((n, i) => n !== pixels[i])) throw Error("Light pipeline was stale or recompiled");
          }
          if (!root.setSceneReuse(true)) throw Error("Missing retained scene support");
          root.renderOneFrame();
          root.renderOneFrame();
          if (!root.lastSceneReused()) throw Error("Static lighting was not retained");
          draw([sun, point, rim]);
          if (root.lastSceneReused()) throw Error("Reused stale lighting");
          root.setSceneReuse(false);
          const plain = sm.getMaterialCount() - 1;
          if (webgpu) {
            // Four distinct meshes prevent instance merging. Switch the lights
            // while stable, then verify the direct frame and the recorded frame.
            if (!root.setBundlePolicy("full")) throw Error("No full bundles");
            for (let i = 0; i < 3; i++) {
              const mesh = sm.loadOgreMeshXmlHandles(`<mesh><submeshes><submesh material="marker">
                <faces count="1"><face v1="0" v2="1" v3="2"/></faces>
                <geometry vertexcount="3"><vertexbuffer positions="true">
                  <vertex><position x="0" y="0.3" z="0"/></vertex>
                  <vertex><position x="-0.2" y="0" z="0"/></vertex>
                  <vertex><position x="0.2" y="0" z="0"/></vertex>
                </vertexbuffer></geometry></submesh></submeshes></mesh>`)[0];
              const marker = sm.getRootSceneNode().createChildSceneNode("marker" + i);
              marker.setPosition(i - 1, 0.7, 0);
              marker.attachNewEntity("marker" + i, mesh.id, 0);
            }
            for (const lights of [rig, [sun, point, rim], rig]) {
              const count = bundles;
              const direct = draw(lights, lights === rig);
              if (bundles !== count) throw Error("Lighting transition reused an old bundle");
              const recorded = draw(lights, lights === rig);
              if (bundles === count || recorded.some((n, i) => n !== direct[i])) throw Error("Bundle transition changed pixels");
            }
          }
          // Keep the mesh and colour fixed. In WebGPU full-bundle mode,
          // the first frame after a coating change must select a new pipeline.
          const gloss = sm.getMaterialCount();
          sm.loadOgreMaterialScript("material Lacquer { technique { pass { diffuse 0.7 0.04 0.18 1 clearcoat 0.95 0.22 } } }");
          if (sm.getMaterialCount() !== gloss + 1) throw Error("Failed to add clearcoat test material");
          const uncoated = draw(rig, true);
          for (const id of [gloss, plain, gloss, plain]) {
            sm.setEntityMaterial(entity.handle, id);
            const count = bundles;
            const current = draw(rig, true, id === gloss);
            if (bundles !== count) throw Error("Reused a stale clearcoat bundle");
            const same = current.every((v,i)=>v===uncoated[i]);
            if (same !== (id === plain)) throw Error("Coating change was ignored or not reversible");
            const next = draw(rig, true, id === gloss);
            if ((webgpu && bundles === count) || next.some((v,i)=>v!==current[i])) throw Error("Unstable clearcoat bundle");
          }
          if (builds !== Number(webgpu)*2) throw Error("Unexpected coated variant count");
          if (!webgpu) {
            // Exercise real GL draws. A zero-energy third light selects the
            // general program with the same illumination as the two-light rig.
            const gl = WebGL2RenderingContext.prototype;
            const pairShaders = new WeakSet(), pairs = new Set(), restore = [];
            let active, usedPair;
            const observe = (method, before) => {
              const previous = gl[method];
              gl[method] = function (...args) {
                before.apply(this, args);
                return previous.apply(this, args);
              };
              restore.push(() => { gl[method] = previous; });
            };
            try {
              observe("shaderSource", (shader, text) => {
                // Only the uniform indices are constant. Check Naga's fragment
                // output, excluding vertex shaders with the same material flags.
                const slots = Array.from(text.matchAll(/\.lights\[([^\]]+)\]/g), m => m[1]);
                if (text.includes("const uint FIXED_MAPS = 13u;") && text.includes("const bool COATED = false;") &&
                    slots.length === 2 && slots[0] === "0u" && slots[1] === "1u") {
                  pairShaders.add(shader);
                }
              });
              observe("attachShader", (program, shader) => {
                if (pairShaders.has(shader)) pairs.add(program);
              });
              observe("useProgram", program => { active = program; });
              for (const method of ["drawElements", "drawElementsInstanced"]) {
                observe(method, () => { usedPair ||= pairs.has(active); });
              }
              sm.bindMaterialTextures(0, {albedo:0, normal:1});
              const two = [sun, point];
              const general = draw([...two, { ...point, intensity:0 }]);
              const specialized = draw(two);
              const size = pairs.size;
              if (!usedPair || !size) throw Error("Did not draw using the normal-map program");
              if (specialized.some((v,i)=>Math.abs(v-general[i])>3)) throw Error("Normal-map lighting changed pixels");
              // The primary sun is always sorted to slot zero.
              usedPair = false;
              const reordered = draw([point,sun]);
              if (!usedPair || reordered.some((v,i)=>v!==specialized[i])) throw Error("Unstable light slot ordering");
              for (const [id, lights] of [[plain,[sun,fill]], [gloss,two], [0,two], [plain,rig]]) {
                usedPair = false;
                sm.setEntityMaterial(entity.handle, id);
                draw(lights);
                if (usedPair) throw Error("Reused a stale normal-map program");
                sm.setEntityMaterial(entity.handle, plain);
                const again = draw(two);
                if (!usedPair || pairs.size !== size || again.some((v,i)=>v!==specialized[i])) {
                  throw Error("Failed to restore the cached normal-map program");
                }
              }
              return { builds, changedPixels, maxDelta, bundles, pairPrograms:size };
            } finally {
              for (const reset of restore) reset();
            }
          }
          if (webgpu && casters) {
            const depth = cubeBindings.get("depth"), color = cubeBindings.get("color");
            if (!depth || !color || depth === color || depth !== cubeBindings.get("bundleDepth") ||
                color !== cubeBindings.get("bundleColor")) throw Error("Shadow indices do not match across recording modes");
          }
          return { builds, changedPixels, maxDelta, bundles, casterBindings:cubeBindings.size };
        },
        dispose() { orbit.dispose(); root.dispose(); },
      };
    }, {preferredBackend:backend,combined,lighting,casters});
    await scene.evaluate(s => s.render(false));
    const empty = await page.screenshot();
    const frame = await scene.evaluate(s => s.render(true));
    const cube = await page.screenshot();
    const pixels = await page.evaluate(compare, [empty, cube].map(image => image.toString("base64")));
    if (frame.upload) {
      assert.equal(frame.upload.changedInstances, 1);
      assert(frame.upload.uploadedBytes > 0);
      assert.deepEqual(await scene.evaluate(s => s.repeat()), { changedInstances: 0, uploadedBytes: 0, writes: 0 });
    }
    const retained = await scene.evaluate(s => s.retained());
    if (properties) await checkProperties(scene, backend, timer);
    if (lighting) console.log(backend, combined ? "combined build" : "default build", "specialized pipelines", await scene.evaluate(s => s.lights()));
    await scene.evaluate(s => s.dispose());
    // Pre-lifecycle SDK archives support only the screenshot check.
    if (frame.ready.length || frame.diagnostic !== undefined) {
      assert.deepEqual(frame.ready, ["surface", "first-frame"]);
      assert.equal(frame.diagnostic, "visible");
    }
    assert(pixels.center > 500 && pixels.border < 100, "Expected a visible cube against a stable background");
    if (errors.length) throw new Error(errors[0]);
    console.log(JSON.stringify({ backend, ...frame, retained, changedCenterPixels: pixels.center, picked: true }));
  } catch (error) {
    throw new Error(backend + " " + error.message);
  } finally {
    clearTimeout(timer);
    await page.close();
  }
}

async function main() {
  if (process.argv.length === 5 && process.argv[2] === "--indirect") {
    const { verifyIndirect } = await import("./verify-indirect-web.mjs");
    const { chromium } = createRequire(import.meta.url)(process.env.PLAYWRIGHT_PATH || "playwright");
    return verifyIndirect(chromium, packedModules(resolve(process.argv[3])), packedModules(resolve(process.argv[4])));
  }
  const properties = process.argv[2] === "--properties";
  const casters = process.argv[2] === "--casters";
  const lighting = casters || process.argv[2] === "--lighting";
  if (process.argv.length !== (lighting || properties ? 4 : 3)) throw new Error("Usage: node scripts/verify-packed-web.mjs [--lighting|--casters|--properties] archive.tgz");
  const modules = packedModules(resolve(process.argv.at(-1)));
  const { chromium } = createRequire(import.meta.url)(process.env.PLAYWRIGHT_PATH || "playwright");
  const server = createServer((req, res) => {
    if (req.url === "/") return res.writeHead(200, { "Content-Type": "text/html" }).end(html);
    const file = modules.get(req.url);
    if (!file) return res.writeHead(404).end();
    res.writeHead(200, { "Content-Type": req.url.endsWith(".wasm") ? "application/wasm" : "text/javascript" }).end(file);
  });
  server.listen(0, "127.0.0.1");
  await once(server, "listening");
  let browser;
  try {
    const args = ["--enable-unsafe-webgpu"];
    if (process.platform === "darwin") args.push("--use-angle=metal");
    if (process.platform === "linux") args.push("--use-angle=swiftshader", "--enable-unsafe-swiftshader");
    browser = await chromium.launch({ args });
    // Single-file offline clients use the WebGL-capable module for both APIs.
    if (lighting) await check(browser, `http://127.0.0.1:${server.address().port}`, "webgpu", true, true, casters);
    for (const backend of ["webgpu", "webgl2"]) {
      await check(browser, `http://127.0.0.1:${server.address().port}`, backend, lighting, false, casters, properties);
    }
  } finally {
    await browser?.close();
    server.close();
  }
}

main().catch(error => {
  process.exitCode = 1;
  if (error.status !== undefined) return console.error("SDK archive verification or tar read failed");
  console.error(error.message.split("\n")[0].replace(/(?:https?:\/\/|\/Users\/|\/home\/)\S+/g, "[local]"));
});
