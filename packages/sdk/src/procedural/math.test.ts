import { strict as assert } from "node:assert";
import { describe, it } from "node:test";
import { Euler, Matrix3, Matrix4, Quaternion, Sphere, Vector2, Vector3 } from "./math.js";

function near(actual: number, expected: number, eps = 1e-10): void {
  assert.ok(Math.abs(actual - expected) < eps, `${actual} versus ${expected}`);
}

function identity(matrix: Matrix4): void {
  matrix.elements.forEach((v, i) => near(v, i % 5 === 0 ? 1 : 0));
}

describe("procedural transform math", () => {
  it("matches intrinsic rotations in all six orders, including singular orientations", () => {
    for (const order of ["XYZ", "XZY", "YZX", "YXZ", "ZXY", "ZYX"] as const) {
      for (const turn of [0, 0.55, 1.31, Math.PI / 2, -Math.PI / 2]) {
        const e = new Euler(-1.2, .9, -.45, order);
        const middle = order[1]!.toLowerCase() as "x" | "y" | "z";
        e[middle] = turn;
        const axes = {
          X: new Matrix4().makeRotationX(e.x),
          Y: new Matrix4().makeRotationY(e.y),
          Z: new Matrix4().makeRotationZ(e.z),
        };
        const product = new Matrix4();
        for (const axis of order) product.multiply(axes[axis as keyof typeof axes]);
        const q = new Quaternion().setFromEuler(e);
        const v = new Vector3(2.2, -1, 4);
        near(v.clone().applyMatrix4(product).distanceTo(v.clone().applyQuaternion(q)), 0);
        const e2 = new Euler().setFromQuaternion(q, order);
        const back = new Matrix4().makeRotationFromEuler(e2);
        product.elements.forEach((x,i) => near(x, back.elements[i]!, 1e-7));
      }
    }
  });

  it("coalesces rotation updates with explicit feedback suppression", () => {
    const e = new Euler();
    const q = new Quaternion();
    let fromEuler = 0, fromQ = 0;
    e._onChange(() => { fromEuler++; q.setFromEuler(e,false); });
    q._onChange(() => { fromQ++; e.setFromQuaternion(q,e.order,false); });
    e.set(Math.PI / 2,0,0,"ZXY");
    near(q.x,Math.SQRT1_2);
    q.setFromUnitVectors(new Vector3(1,0,0),new Vector3(-1,0,0));
    near(new Vector3(1,0,0).applyQuaternion(q).x,-1);
    assert.deepEqual([fromEuler,fromQ],[1,1]);
  });

  it("composes signed scales, inverts affine matrices and round-trips poses", () => {
    for (const axis of [new Vector3(1,0,0),new Vector3(0,1,0),new Vector3(0,0,1),new Vector3(2,-1,3).normalize()]) {
      const transform = new Matrix4().compose(
        new Vector3(1,2,3),new Quaternion().setFromAxisAngle(axis,2.83),new Vector3(.01,-.02,.015)
      );
      const p = new Vector3(), q = new Quaternion(), s = new Vector3();
      transform.decompose(p,q,s);
      const inverse = new Matrix4().compose(p,q,s).invert();
      identity(transform.clone().multiply(inverse));
      identity(transform.clone().premultiply(inverse));
      identity(new Matrix4().multiplyMatrices(inverse,transform));
      const bounds = new Sphere(new Vector3(),2).applyMatrix4(transform);
      near(bounds.center.distanceTo(p),0);
      near(bounds.radius,.04);
      const target = new Float32Array(24);
      transform.toArray(target,5);
      const result = new Matrix4().fromArray(target,5);
      transform.elements.forEach((value,i)=> near(result.elements[i]!,value,1e-6));
    }
  });

  it("inverts off-center projection-view products and maps near/far clip depths", () => {
    const p = new Matrix4().makePerspective(-.1,.12,.08,-.05,.15,670);
    near(new Vector3(-.1,.08,-.15).applyMatrix4(p).x,-1);
    near(new Vector3(-.1,.08,-.15).applyMatrix4(p).y,1);
    near(new Vector3(0,0,-.15).applyMatrix4(p).z,-1);
    near(new Vector3(0,0,-670).applyMatrix4(p).z,1);
    const origin = new Vector3(6,7,-9), target = new Vector3(-2,10,4);
    const rotation = new Matrix4().lookAt(origin,target,new Vector3(0,1,0));
    const camera = rotation.setPosition(origin);
    const view = camera.clone().invert();
    const focus = target.clone().applyMatrix4(view);
    near(focus.x,0);
    near(focus.y,0);
    near(focus.z,-origin.distanceTo(target));
    const combined = p.clone().multiply(view);
    identity(combined.clone().multiply(combined.clone().invert()));
    const clip = target.clone().project({matrixWorldInverse:view,projectionMatrix:p});
    near(clip.applyMatrix4(combined.clone().invert()).distanceTo(target),0);
    const double = camera.clone();
    double.multiply(double);
    identity(double.multiply(view).multiply(view));
  });

  it("keeps transformed normals orthogonal and applies UV rotation about the pivot", () => {
    const matrix = new Matrix4().makeRotationY(.71).scale(new Vector3(.002,.3,.2));
    const tangent = new Vector3(2,1,-2).transformDirection(matrix);
    const normal = new Vector3(1,2,2).applyMatrix3(new Matrix3().getNormalMatrix(matrix)).normalize();
    near(tangent.dot(normal),0);
    const uv = new Vector2(.8,.4).applyMatrix3(new Matrix3().setUvTransform(.1,.2,2,3,Math.PI/2,.6,.4));
    near(uv.x,.7);
    near(uv.y,0);
  });
});
