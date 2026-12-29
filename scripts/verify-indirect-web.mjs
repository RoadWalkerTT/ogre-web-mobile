// Run node scripts/verify-packed-web.mjs --indirect previous.tgz current.tgz.
// This is a correctness check. Readback and instrumentation affect timing.
import assert from "node:assert/strict";

async function exercise(fullAtlas) {
  const { OgreRoot } = await import("/dist/engine.js");
  const canvas = document.querySelector("canvas");
  let device, command, indirect, compute, directInstances, dispatches;
  // The render loop never reads command buffers. Observe real WebGPU
  // calls and read indirect arguments only in this isolated page.
  const wrap = (proto, name, before) => {
    const original = proto[name];
    proto[name] = function (...args) {
      before(this, ...args);
      return original.apply(this, args);
    };
  };
  wrap(GPUDevice.prototype, "createBuffer", gpu => { device = gpu; });
  wrap(GPURenderPassEncoder.prototype, "drawIndexedIndirect", (_, buffer, offset) => {
    if (offset !== indirect * 20 || (command && buffer !== command)) throw Error("Unexpected draw slot");
    indirect++;
    command = buffer;
  });
  wrap(GPURenderPassEncoder.prototype, "drawIndexed", (_, count, instances) => {
    directInstances += instances ?? 1;
  });
  wrap(GPUComputePassEncoder.prototype, "dispatchWorkgroups", (_, x) => dispatches.push(x));
  wrap(GPUCommandEncoder.prototype, "beginComputePass", (_, desc) => {
    if (desc?.label === "OgreWM stable instance compaction") compute++;
  });

  const root = await OgreRoot.create({
    canvas, preferredBackend: "webgpu", strictRendering: true,
    loadWebGpuWasm: () => import("/wasm-webgpu/ogre_wasm.js"),
  });
  if (root.backend !== "webgpu" || root.isSimulated) throw Error("WebGPU required");
  const culling = typeof root.setShadowReceiverCulling === "function";
  if (fullAtlas && culling && !root.setShadowReceiverCulling(false)) throw Error("Cannot request full shadow atlas");
  root.setLights([{ type: "directional", direction: [0.4, -1, -0.3], intensity: 1, color: [1, 1, 1] }]);
  const lens = height => root.setCameraOrthographic({ height, near: 0.1, far: 100 });
  root.setCameraPosition(10, 0, 10).setCameraTarget(0, 0, 0);
  lens(10);
  const options = {
    shadowsEnabled: true, toneMappingEnabled: true, exposure: 1, bloomIntensity: 0,
    fxaaEnabled: false, iblIntensity: 1, skyboxEnabled: false, msaaSamples: 1,
  };
  root.setCompositor(options);
  const sm = root.getSceneManager();
  const start = sm.getMaterialCount();
  for (let i = 0; i < 4; i++) {
    sm.loadOgreMaterialScript("material Block" + i +
      "\n{\n technique\n {\n  pass\n  {\n   diffuse " + ((i + 1) / 4) + " 0.4 0.2 1\n  }\n }\n}");
  }
  const nodes = [], entities = [];
  for (let i = 0; i < 2450; i++) {
    const node = sm.getRootSceneNode().createChildSceneNode("mesh" + i);
    nodes.push(node);
    const j = i - 2200;
    if (j < 0) {
      // Thin beams run along the camera axis. The broad world AABB
      // intersects the view, but their oriented bounds lie outside it.
      node.setPosition(6.2 * Math.SQRT1_2, 0.03 * (i % 250 - 125), -6.2 * Math.SQRT1_2);
      node.setRotationEuler(0, -Math.PI / 4, 0).setScale(6, 0.03, 0.04);
    } else {
      const x = (j % 25 - 12) * 0.24;
      node.setPosition(x, (Math.floor(j / 25) - 4.5) * 0.6, -x).setScale(0.19, 0.25, 0.2);
    }
    entities.push(node.attachNewEntity("actor" + i, 0, start + i % 4));
  }

  const trace = [];
  async function draw(label) {
    await new Promise(requestAnimationFrame);
    indirect = compute = directInstances = 0;
    command = null;
    dispatches = [];
    const stats = root.renderOneFrame();
    const ctx = new OffscreenCanvas(canvas.width, canvas.height).getContext("2d");
    ctx.drawImage(canvas, 0, 0);
    const bytes = ctx.getImageData(0, 0, canvas.width, canvas.height).data;
    if (new Set(new Uint32Array(bytes.buffer)).size < 4) throw Error("Blank frame");
    const pixels = Array.from(new Uint8Array(await crypto.subtle.digest("SHA-256", bytes)));
    let args;
    if (command) {
      const read = device.createBuffer({ size: 20 * indirect, usage: GPUBufferUsage.COPY_DST | GPUBufferUsage.MAP_READ });
      const encoder = device.createCommandEncoder();
      encoder.copyBufferToBuffer(command, 0, read, 0, 20 * indirect);
      device.queue.submit([encoder.finish()]);
      await read.mapAsync(GPUMapMode.READ);
      args = Array.from(new Uint32Array(read.getMappedRange()));
      read.unmap();
      read.destroy();
    }
    trace.push({
      label, culling, indirect, compute, directInstances, dispatches, args, pixels,
      stats: [stats.instanceCount, stats.queuedDrawCalls],
      pick: sm.pickEntityAtScreen(0.5, 0.53)?.name,
    });
  }
  await draw("paint merged static");
  await draw("reuse");
  nodes[3].setPosition(0, 0, 0);
  await draw("move one");
  lens(16);
  await draw("wider");
  lens(10);
  root.setCompositor({ ...options, msaaSamples: 4 });
  await draw("request 4x MSAA");
  sm.setEntityCastShadows(entities[15].handle, false);
  await draw("mixed fallback");
  sm.setEntityCastShadows(entities[15].handle, true);
  await draw("restore");
  // A second rigid mesh, sorted after the paint-merged cubes. Its 300
  // rows need three groups, independently of the cubes' twenty groups.
  const triangle = sm.loadOgreMeshXmlHandles(`<mesh><submeshes><submesh material="flag">
    <faces count="1"><face v1="0" v2="1" v3="2"/></faces>
    <geometry vertexcount="3"><vertexbuffer positions="true">
      <vertex><position x="0" y="0.5" z="0"/></vertex>
      <vertex><position x="-0.5" y="-0.5" z="0"/></vertex>
      <vertex><position x="0.5" y="-0.5" z="0"/></vertex>
    </vertexbuffer></geometry></submesh></submeshes></mesh>`)[0];
  const flags = [];
  for (let i = 0; i < 300; i++) {
    const node = sm.getRootSceneNode().createChildSceneNode("flag" + i);
    flags.push(node);
    if (i < 250) {
      node.setPosition(6.2 * Math.SQRT1_2, 0.03 * (i - 125), -6.2 * Math.SQRT1_2);
      node.setRotationEuler(0, -Math.PI / 4, 0).setScale(6, 0.03, 0.04);
    } else {
      const x = (i % 25 - 12) * 0.24;
      node.setPosition(x, i < 275 ? 3.5 : -3.5, -x).setScale(0.2, 0.25, 0.2);
    }
    node.attachNewEntity("signal" + i, triangle, start + 3);
  }
  await draw("two meshes");
  await draw("reuse both");
  flags[7].setPosition(0, 4.1, 0);
  await draw("edit flags");
  nodes[4].setPosition(0, -4.1, 0);
  await draw("edit beams");
  lens(16);
  await draw("both fully visible");
  root.dispose();
  return trace;
}

async function run(browser, modules, fullAtlas = false) {
  const page = await browser.newPage({ viewport: { width: 480, height: 400 }, serviceWorkers: "block" });
  const errors = [];
  const timer = setTimeout(() => void page.close(), 60_000);
  try {
    page.on("pageerror", e => errors.push(e.name));
    page.on("console", m => {
      if (m.type() === "error" || (m.type() === "warning" && /valid|error/i.test(m.text()))) errors.push(m.type());
    });
    // All responses come from the two verified, in-memory SDK archives.
    const origin = "http://localhost";
    await page.route("**/*", route => {
      const url = new URL(route.request().url());
      if (url.origin !== origin) return route.abort();
      if (url.pathname === "/") return route.fulfill({
        contentType: "text/html",
        body: '<!doctype html><link rel="icon" href="data:,"><canvas width="400" height="400"></canvas>',
      });
      const data = modules.get(url.pathname);
      if (!data) return route.abort();
      return route.fulfill({
        contentType: url.pathname.endsWith(".js") ? "text/javascript" : "application/wasm",
        body: data,
      });
    });
    await page.goto(origin);
    const trace = await page.evaluate(exercise, fullAtlas);
    assert.deepEqual(errors, []);
    return trace;
  } finally {
    clearTimeout(timer);
    await page.close();
  }
}

export async function verifyIndirect(chromium, previous, current) {
  const args = ["--enable-unsafe-webgpu"];
  if (process.platform === "darwin") args.push("--use-angle=metal");
  if (process.platform === "linux") args.push("--use-angle=swiftshader", "--enable-unsafe-swiftshader");
  const browser = await chromium.launch({ args });
  try {
    const before = await run(browser, previous);
    const after = await run(browser, current);
    const full = after[0].culling ? await run(browser, current, true) : after;
    // [cube count, triangle count, workgroups per phase].
    const expected = [
      [250, 0, 20], [250, 0, 0], [251, 0, 20], [2450, 0, 20],
      [251, 0, 20], null, [251, 0, 20], [251, 50, 23], [251, 50, 0],
      [251, 51, 3], [252, 51, 20], [2450, 300, 23],
    ];
    assert.equal(before.length, expected.length);
    assert.equal(after.length, expected.length);
    assert.ok(before[0].pick);
    for (const [i, row] of after.entries()) {
      assert.deepEqual(row.pixels, before[i].pixels, "Pixel mismatch in " + row.label);
      assert.deepEqual(row.stats, before[i].stats);
      assert.deepEqual({...row, directInstances: full[i].directInstances}, full[i], row.label);
      assert.equal(row.pick, before[i].pick);
      if (expected[i] === null) {
        assert.equal(row.indirect, 0);
        assert.equal(row.compute, 0);
      } else {
        const [boxes, flags, groups] = expected[i];
        assert.equal(row.indirect, flags ? 2 : 1, row.label);
        const args = [36, boxes, 0, 0, 0];
        if (flags) args.push(3, flags, 0, 0, 0);
        assert.deepEqual(row.args, args, row.label);
        // At single-sample all receivers are behind split 0. Requesting
        // MSAA restores the full atlas, as does the explicit opt-out.
        const instances = flags ? 2750 : 2450;
        assert.equal(full[i].directInstances, 3 * instances, row.label);
        assert.equal(row.directInstances, (row.culling && i < 4 ? 2 : 3) * instances,
          row.label + " shadow instance count " + row.directInstances);
        assert.equal(row.compute, Number(groups !== 0), row.label);
        assert.deepEqual(row.dispatches, groups ? [groups, groups] : [], row.label);
      }
      console.log(row.label, "pixels and pick matched", row.args?.filter((_, j) => j % 5 === 1) ?? "direct fallback", row.dispatches);
    }
  } finally {
    await browser.close();
  }
}
