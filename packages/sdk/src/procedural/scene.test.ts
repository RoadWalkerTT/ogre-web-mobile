import { strict as assert } from "node:assert";
import { describe, it } from "node:test";
import { BufferGeometry, Float32BufferAttribute, Uint16BufferAttribute } from "./geometry.js";
import { Matrix4, Sphere, Vector3 } from "./math.js";
import {
  Bone, Frustum, Group, InstancedMesh, Mesh, PerspectiveCamera, Skeleton, SkinnedMesh, Spatial, Sprite, projectSurface,
} from "./scene.js";
import { Color, Material, SpriteMaterial } from "./surface.js";

function checkVector(actual: Vector3, x: number, y: number, z: number): void {
  const expected = new Vector3(x, y, z);
  assert.ok(actual.distanceTo(expected) < 1e-8, `${actual.toArray()} versus ${expected.toArray()}`);
}

describe("OgreWM procedural scene", () => {
  it("walks and clones 8192 and 16384-deep hierarchies without recursion", () => {
    for (const depth of [8192, 16384]) {
      let root = new Group();
      const leaf = root;
      leaf.position.x = 2;
      for (let i = 1; i < depth; i++) root = new Group().add(root);
      root.position.x = 3;
      root.updateMatrixWorld();
      assert.equal(leaf.matrixWorld.elements[12], 5);
      let count = 0;
      root.traverse(() => count++);
      assert.equal(count, depth);
      count = 0;
      root.traverseVisible(() => count++);
      assert.equal(count, depth);
      const copy = root.clone();
      count = 0;
      copy.traverse(() => count++);
      assert.equal(count, depth);
      copy.updateMatrixWorld();
      leaf.visible = false;
      count = 0;
      root.traverseVisible(() => count++);
      assert.equal(count, depth - 1);
      assert.throws(() => root.add(root), /cyclic/i);
      if (depth === 16384) assert.throws(() => new Group().add(root).updateMatrixWorld(), /limit/i);
      // The previous expression only exceeds the limit for the maximum depth.
    }
  });

  it("isolates nested visitors and restores the walker after mutations and failures", () => {
    const root = new Group(), branch = new Group(), leaf = new Spatial(), last = new Group();
    root.add(branch.add(leaf), last);
    const order: Spatial[] = [];
    root.traverse(node => {
      order.push(node);
      if (node === branch) {
        const inner: Spatial[] = [];
        root.traverseVisible(child => inner.push(child));
        assert.deepEqual(inner, [root, branch, leaf, last]);
        root.remove(last);
      }
    });
    assert.deepEqual(order, [root, branch, leaf]);
    assert.throws(() => root.traverse(() => { throw Error("stop"); }), /stop/);
    branch.children.push(leaf);
    assert.throws(() => root.traverse(n => {
      if (n === leaf) leaf.updateMatrixWorld();
    }), /cyclic or shared/i);
    branch.children.pop();
    root.children.push(last);
    assert.throws(() => root.updateMatrixWorld(), /invalid scene parent/i);
    root.children.pop();
    root.updateMatrixWorld();
    const version = leaf.worldVersion;
    root.updateMatrixWorld();
    assert.equal(leaf.worldVersion, version);
  });

  it("projects the closest surface in world space from either side", () => {
    const geometry = new BufferGeometry();
    geometry.setAttribute("position", new Float32BufferAttribute([-1,-1,0, 1,-1,0, 0,1,0],3));
    const far = new Mesh(geometry, new Material());
    const near = new Mesh(geometry, new Material());
    near.position.z = 2;
    new Group().add(far,near).updateMatrixWorld();
    const hit = projectSurface([far,near],new Vector3(0,0,4),new Vector3(0,0,-1));
    assert.ok(hit);
    checkVector(hit,0,0,2);
    const reverse = projectSurface([near,far],new Vector3(0,0,-1),new Vector3(0,0,1));
    assert.ok(reverse);
    checkVector(reverse,0,0,0);
    assert.equal(projectSurface([near],new Vector3(2,0,4),new Vector3(0,0,-1)),null);
  });

  it("keeps static world transforms cached while updating changed branches", () => {
    const root = new Group(), branch = new Group(), sibling = new Spatial(), leaf = new Spatial();
    root.add(branch.add(leaf), sibling);
    leaf.position.x = 2;
    const versions = () => [root, branch, leaf, sibling].map(n => n.worldVersion);
    const origin = () => new Vector3().setFromMatrixPosition(leaf.matrixWorld);
    root.updateMatrixWorld();
    const initial = versions();
    root.updateMatrixWorld();
    assert.deepEqual(versions(), initial);

    branch.position.y = 1;
    branch.scale.x = 3;
    branch.rotation.z = Math.PI / 2;
    root.updateMatrixWorld();
    checkVector(origin(), 0, 7, 0);
    assert.deepEqual(versions(), initial.map((v, i) => (i === 1 || i === 2) ? v + 1 : v));

    branch.quaternion.identity();
    root.updateMatrixWorld();
    checkVector(origin(), 6, 1, 0);
    branch.scale.x = 4;
    root.updateMatrixWorld();
    checkVector(origin(), 8, 1, 0);
    root.position.set(5, 3, 2);
    root.updateMatrixWorld();
    checkVector(origin(), 13, 4, 2);
    const beforeForce = versions();
    root.updateMatrixWorld(true);
    assert.deepEqual(versions(), beforeForce.map(v => v + 1));
  });

  it("invalidates a moved subtree even if both parents have the same revision", () => {
    const a = new Group(), b = new Group(), item = new Spatial(), joint = new Bone();
    a.position.x = 3;
    b.position.x = -8;
    item.position.y = 2;
    a.add(item.add(joint));
    a.updateMatrixWorld();
    b.updateMatrixWorld();
    assert.equal(a.worldVersion, b.worldVersion);
    b.add(item);
    b.updateMatrixWorld();
    assert.equal(a.children.length, 0);
    checkVector(new Vector3().setFromMatrixPosition(joint.matrixWorld), -8, 2, 0);
    assert.throws(() => joint.add(b), /cyclic/i);
    item.removeFromParent().updateMatrixWorld();
    checkVector(new Vector3().setFromMatrixPosition(joint.matrixWorld), 0, 2, 0);
  });

  it("morphs before skinning and applies root motion once with a transformed bind pose", () => {
    const geometry = new BufferGeometry()
      .setAttribute("position", new Float32BufferAttribute([2, 0, 0], 3))
      .setAttribute("skinIndex", new Uint16BufferAttribute([0, 1, 0, 0], 4))
      .setAttribute("skinWeight", new Float32BufferAttribute([0.25, 0.75, 0, 0], 4));
    geometry.morphTargetsRelative = true;
    geometry.morphAttributes.position = [new Float32BufferAttribute([2, 0, 0], 3)];
    const mesh = new SkinnedMesh(geometry, new Material());
    const root = new Group(), hip = new Bone(), knee = new Bone();
    root.add(mesh, hip.add(knee));
    root.position.set(10, 20, 3);
    root.rotation.z = Math.PI / 2;
    root.scale.setScalar(2);
    hip.position.x = mesh.position.x = 1;
    knee.position.x = 1;
    hip.visible = false;
    root.updateMatrixWorld();
    const bones = [hip, knee];
    const skeleton = new Skeleton(bones, bones.map(b => b.matrixWorld.clone().invert()));
    mesh.bind(skeleton, mesh.matrixWorld);
    const sample = () => {
      root.updateMatrixWorld();
      skeleton.update();
      return mesh.getVertexPosition(0, new Vector3());
    };
    checkVector(sample(), 2, 0, 0);
    checkVector(sample().applyMatrix4(mesh.matrixWorld), 10, 26, 3);

    // A vertex at x=3 swings about x=1 to (1,2,0) under the knee's 75% influence.
    mesh.morphTargetInfluences[0] = 0.5;
    knee.rotation.z = Math.PI / 2;
    checkVector(sample(), 1.5, 1.5, 0);
    checkVector(sample().applyMatrix4(mesh.matrixWorld), 7, 25, 3);
    root.position.set(-2, 3, 4);
    root.rotation.z = 0;
    root.scale.set(3, 2, 1);
    checkVector(sample(), 1.5, 1.5, 0);
    checkVector(sample().applyMatrix4(mesh.matrixWorld), 5.5, 6, 4);
  });

  it("tracks a perspective camera's direction, inverse view and pixel offsets", () => {
    const camera = new PerspectiveCamera(90, 2, 1, 9);
    camera.position.set(1, 2, 3);
    camera.lookAt(10, 2, 3);
    camera.updateMatrixWorld();
    checkVector(camera.getWorldDirection(new Vector3()), 1, 0, 0);
    const focus = new Vector3(10, 2, 3);
    checkVector(focus.clone().project(camera), 0, 0, 1);
    camera.setViewOffset(800, 400, 100, -100, 800, 400);
    camera.updateProjectionMatrix();
    checkVector(focus.clone().project(camera), -0.25, -0.5, 1);
    camera.clearViewOffset();
    camera.updateProjectionMatrix();
    camera.position.x = 9;
    camera.updateMatrixWorld();
    checkVector(focus.clone().project(camera), 0, 0, -1);
  });

  it("maps a cropped viewport to the full clip range and restores both axes", () => {
    const camera = new PerspectiveCamera(90, 2, 1, 9);
    camera.setViewOffset(800, 400, 0, 0, 400, 100);
    camera.updateProjectionMatrix();
    checkVector(new Vector3(-2, 1, -1).project(camera), -1, 1, -1);
    checkVector(new Vector3(0, 0.5, -1).project(camera), 1, -1, -1);
    checkVector(new Vector3(-1, 0.75, -1).project(camera), 0, 0, -1);
    camera.clearViewOffset();
    camera.updateProjectionMatrix();
    checkVector(new Vector3(-1, 0.75, -1).project(camera), -0.5, 0.75, -1);
  });

  it("tests all six frustum planes and scales local mesh and sprite bounds", () => {
    const camera = new PerspectiveCamera(90, 2, 1, 10);
    camera.position.set(10, 5, 2);
    camera.updateMatrixWorld();
    const frustum = new Frustum();
    frustum.setFromProjectionMatrix(camera.projectionMatrix.clone().multiply(camera.matrixWorldInverse));
    assert.ok(frustum.containsVolume(10, 5, -2, 0));
    for (const center of [
      new Vector3(1, 5, -2), new Vector3(19, 5, -2),
      new Vector3(10, 0, -2), new Vector3(10, 10, -2),
      new Vector3(10, 5, 1.5), new Vector3(10, 5, -8.5),
    ]) {
      assert.equal(frustum.intersectsSphere(new Sphere(center, 0.1)), false);
      assert.equal(frustum.intersectsSphere(new Sphere(center, 1)), true);
    }

    const geometry = new BufferGeometry()
      .setAttribute("position", new Float32BufferAttribute([-0.5, 0, 0, 0.5, 0, 0], 3));
    const mesh = new Mesh(geometry, new Material());
    const sprite = new Sprite(new SpriteMaterial());
    const parent = new Group().add(mesh, sprite);
    parent.position.set(10, 5, -9);
    parent.updateMatrixWorld();
    assert.equal(frustum.intersectsObject(mesh), false);
    assert.equal(frustum.intersectsSprite(sprite), false);
    parent.scale.x = 3;
    parent.updateMatrixWorld();
    assert.equal(frustum.intersectsObject(mesh), true);
    assert.equal(frustum.intersectsSprite(sprite), true);
    assert.equal(geometry.boundingSphere!.radius, 0.5);
  });

  it("preserves per-instance transforms and colors across active count changes", () => {
    const mesh = new InstancedMesh(new BufferGeometry(), new Material(), 2);
    const pose = new Matrix4(), tint = new Color(0);
    mesh.getColorAt(0, tint);
    assert.equal(tint.getHex(), 0xffffff);
    mesh.count = 1;
    mesh.setMatrixAt(0, pose.setPosition(new Vector3(2, 0, 0)));
    mesh.setColorAt(0, new Color(0x336699));
    mesh.count = 2;
    mesh.getColorAt(1, tint);
    assert.equal(tint.getHex(), 0xffffff);
    assert.equal(mesh.instanceMatrix.version, 1);
    assert.equal(mesh.instanceColor!.version, 1);
    mesh.setMatrixAt(1, pose.setPosition(new Vector3(-4, 0, 0)));
    assert.equal(mesh.instanceMatrix.version, 2);
    assert.equal(mesh.instanceColor!.version, 1);
    mesh.setColorAt(1, new Color(0xaadd66));
    assert.equal(mesh.instanceColor!.version, 2);
    for (const i of [0, 1]) {
      mesh.getMatrixAt(i, pose);
      checkVector(new Vector3().applyMatrix4(pose), i === 0 ? 2 : -4, 0, 0);
      mesh.getColorAt(i, tint);
      assert.equal(tint.getHex(), i === 0 ? 0x336699 : 0xaadd66);
    }
  });
});
