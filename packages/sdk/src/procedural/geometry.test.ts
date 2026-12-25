import assert from "node:assert/strict";
import { describe, it } from "node:test";
import {
  BufferGeometry, BoxGeometry, CatmullRomCurve3, CylinderGeometry, DynamicDrawUsage,
  Float32BufferAttribute, IcosahedronGeometry, mergeGeometries, OctahedronGeometry,
  PlaneGeometry, SphereGeometry, TorusGeometry, Uint16BufferAttribute,
} from "./geometry.js";
import { Vector3 } from "./math.js";

describe("OgreWM procedural geometry", () => {
  it("maintains normalized texture coordinates and explicit upload revisions", () => {
    const stream = new Uint16BufferAttribute([0, 65535, 0, 0], 2, true).setUsage(DynamicDrawUsage);
    stream.setXY(1, 0.25, 0.5);
    assert.equal(stream.getY(0), 1);
    assert.equal(stream.array[2], 16384);
    assert.ok(Math.abs(stream.getY(1) - 0.5) < 1 / 65535);
    stream.needsUpdate = true;
    assert.equal(stream.version, 1);
    assert.equal(stream.clone().usage, DynamicDrawUsage);
    assert.throws(() => new Float32BufferAttribute([0, 1], 3), RangeError);
  });

  it("winds every primitive outward with matching normals", () => {
    for (const geometry of [
      new PlaneGeometry(2, 1, 4, 4), new BoxGeometry(3, 2, 1),
      new SphereGeometry(2, 12, 9), new CylinderGeometry(1, 2, 5, 8),
      new TorusGeometry(2, 0.4, 10, 30), new IcosahedronGeometry(1), new OctahedronGeometry(1),
    ]) {
      const positions = geometry.getAttribute("position");
      const normals = geometry.getAttribute("normal");
      assert.equal(geometry.getAttribute("uv").count, positions.count);
      const indices = geometry.index!;
      geometry.computeBoundingSphere();
      const sphere = geometry.boundingSphere!;
      for (let i = 0; i < indices.count; i += 3) {
        const [a, b, c] = [0, 1, 2].map(k => new Vector3().fromBufferAttribute(positions, indices.getX(i + k)));
        assert.ok(a!.distanceTo(sphere.center) <= sphere.radius + 1e-6);
        const outward = b!.sub(a!).cross(c!.sub(a!));
        const normal = new Vector3().fromBufferAttribute(normals, indices.getX(i));
        assert.ok(outward.dot(normal) > 0, geometry.constructor.name);
        assert.ok(Math.abs(normal.length() - 1) < 1e-6);
      }
    }
  });

  it("merges indexed and unindexed surfaces without moving source vertices", () => {
    const a = new PlaneGeometry();
    const b = new PlaneGeometry().translate(3, 0, 0).setIndex(null);
    const c = mergeGeometries([a, b]);
    assert.equal(c.getAttribute("position").count, 8);
    assert.deepEqual(Array.from(c.index!.array).slice(6), [4, 5, 6, 7]);
    assert.equal(c.getAttribute("position").getX(4), 2.5);
    assert.equal(a.getAttribute("position").getX(0), -0.5);
  });

  it("computes area normals after deformation and transforms them under nonuniform scale", () => {
    const g = new BufferGeometry()
      .setAttribute("position", new Float32BufferAttribute([0,0,0, 1,1,0, 0,1,1], 3));
    g.computeVertexNormals();
    g.scale(2, 3, 1).rotateX(0.7);
    const n = new Vector3().fromBufferAttribute(g.getAttribute("normal"), 0);
    g.computeVertexNormals();
    const rebuilt = new Vector3().fromBufferAttribute(g.getAttribute("normal"), 0);
    assert.ok(rebuilt.distanceTo(n) < 1e-6);
    g.morphTargetsRelative = true;
    g.morphAttributes.position = [new Float32BufferAttribute([0,0,0, 0,0,0, 10,0,0], 3)];
    const copy = g.clone();
    copy.morphAttributes.position![0]!.setX(2, 0);
    g.computeBoundingSphere();
    assert.ok(g.boundingSphere!.radius >= 10);
  });

  it("samples open strands evenly and transports orthogonal frames through bends", () => {
    const path = new CatmullRomCurve3([
      new Vector3(), new Vector3(1, 1, 0), new Vector3(1, 1, 0),
      new Vector3(3, 0, 1), new Vector3(5, -1, 0),
    ]);
    const points = path.getSpacedPoints(28);
    assert.deepEqual(points[0]!.toArray(), [0, 0, 0]);
    assert.deepEqual(points[28]!.toArray(), [5, -1, 0]);
    const distances = points.slice(1).map((p, i) => p.distanceTo(points[i]!));
    assert.ok(Math.max(...distances) < 1.1 * Math.min(...distances));
    const frames = path.computeFrenetFrames(28, false);
    frames.tangents.forEach((t, i) => {
      const n = frames.normals[i]!, b = frames.binormals[i]!;
      assert.ok(Math.abs(n.dot(t)) < 1e-10);
      assert.ok(Math.abs(b.length() - 1) < 1e-10);
      assert.ok(t.clone().cross(n).distanceTo(b) < 1e-10);
    });
  });
});
