import assert from "node:assert/strict";
import { it } from "node:test";
import { fc, propertyOptions } from "../property.test.helpers.js";
import { CharacterAppearance, EquipmentSlots } from "./character.js";
import { Group, type Spatial } from "./scene.js";
import { MeshStandardMaterial, Texture, packPbrMaterial } from "./surface.js";

it("property: traversal, cloning and cached world transforms agree with an independent tree after edits", () => {
  const descriptor = fc.record({
    parent: fc.nat(63), x: fc.integer({ min: -50, max: 50 }), visible: fc.boolean(),
  });
  fc.assert(fc.property(fc.array(descriptor, { minLength: 2, maxLength: 64 }), fc.nat(63),
    (inputs, pivot) => {
      const model = inputs.map(item => ({ ...item }));
      const nodes = model.map(({ x, visible }, i) => {
        const g = new Group();
        g.name = String(i);
        g.position.x = x;
        g.visible = visible;
        return g;
      });
      const root = nodes[0]!;
      const children = model.map(() => [] as number[]);
      const connect = (i: number, parent: number) => {
        nodes[parent]!.add(nodes[i]!);
        children[parent]!.push(i);
      };
      for (let i = 1; i < model.length; i++) connect(i, model[i]!.parent % i);

      const verify = (tree: Spatial) => {
        const all: number[][] = [], visible: number[] = [];
        function visit(i: number, parentX: number, shown: boolean) {
          const item = model[i]!;
          const x = parentX + item.x;
          all.push([i, x]);
          if (shown && item.visible) visible.push(i);
          for (const child of children[i]!) visit(child, x, shown && item.visible);
        }
        visit(0, 0, true);
        tree.updateMatrixWorld();
        const actual: number[][] = [], drawn: number[] = [];
        tree.traverse(n => actual.push([Number(n.name), n.matrixWorld.elements[12]!]));
        tree.traverseVisible(n => drawn.push(Number(n.name)));
        assert.deepEqual(actual, all);
        assert.deepEqual(drawn, visible);
      };
      verify(root);
      const moved = 1 + pivot % (nodes.length - 1);
      const old = children[model[moved]!.parent % moved]!;
      old.splice(old.indexOf(moved), 1);
      connect(moved, moved - 1);
      model[moved]!.x += 3;
      nodes[moved]!.position.x += 3;
      assert.throws(() => nodes[moved]!.add(root), /cyclic/i);
      assert.throws(() => root.traverse(node => {
        if (node === nodes[moved]) {
          verify(root);
          throw new Error("interrupt");
        }
      }), /interrupt/);
      verify(root);
      const versions = nodes.map(g => g.worldVersion);
      const copy = root.clone();
      verify(copy);
      copy.position.x++;
      verify(root);
      assert.deepEqual(nodes.map(g => g.worldVersion), versions);
    }), propertyOptions);
});

it("property: changing one coat or rejecting a marking never changes another character or its atlas", () => {
  const color = fc.integer({ min: 0, max: 0xffffff });
  const look = fc.record({
    actor: fc.nat(13), base: color, leg: color, face: color,
    cutoff: fc.nat(255), opacity: fc.nat(255), clear: fc.boolean(),
  });
  fc.assert(fc.property(fc.array(look, { minLength: 2, maxLength: 24 }), edits => {
    const source = new MeshStandardMaterial({ map: new Texture() });
    const create = () => new CharacterAppearance(source, ["leg"] as const, ["face"] as const);
    const actors = Array.from({ length: 14 }, create);
    const packed = (actor: ReturnType<typeof create>) => packPbrMaterial(actor.material, () => -1).slice();
    const expected = actors.map(packed);
    for (const edit of edits) {
      const actor = actors[edit.actor]!;
      const outfit = edit.clear ? { base: edit.base } : {
        base: edit.base,
        regions: { leg: { color: edit.leg, cutoff: edit.cutoff / 255 } },
        layers: { face: { color: edit.face, opacity: edit.opacity / 255 } },
      };
      actor.set(outfit);
      // Rebuilding the selected look from scratch catches retained leg/face channels.
      expected[edit.actor] = packed(create().set(outfit));
      assert.throws(() => actor.set({ base: 0, layers: { face: { color: edit.face, opacity: 2 } } }));
      assert.equal(actor.material.map, source.map);
      assert.deepEqual(actors.map(packed), expected);
    }
  }), propertyOptions);
});

it("property: equipment has one owner and follows its animated joint across arbitrary swaps", () => {
  const action = fc.record({ socket: fc.constantFrom("eye", "nose"), item: fc.integer({ min: -1, max: 3 }) });
  fc.assert(fc.property(fc.array(action, { minLength: 3, maxLength: 36 }), actions => {
    const head = new Group();
    const slots = new EquipmentSlots({ eye: head, nose: head });
    const items = Array.from({ length: 4 }, () => new Group());
    const model = { eye: -1, nose: -1 };
    slots.anchor("eye").position.y = 2;
    for (const [time, { socket, item }] of actions.entries()) {
      const other = socket === "eye" ? "nose" : "eye";
      if (item === -1) {
        assert.ok(slots.detach(socket) === items[model[socket]]);
        model[socket] = -1;
      } else if (model[other] === item) {
        assert.throws(() => slots.attach(socket, items[item]!), /already attached/);
      } else {
        slots.attach(socket, items[item]!);
        model[socket] = item;
      }
      head.position.y = time;
      head.updateMatrixWorld();
      for (const key of ["eye", "nose"] as const) {
        const current = slots.current(key);
        assert.ok(current === items[model[key]]);
        if (current) assert.equal(current.matrixWorld.elements[13], time + (key === "eye" ? 2 : 0));
      }
      items.forEach((piece, i) => assert.equal(piece.parent !== null, Object.values(model).includes(i)));
    }
  }), propertyOptions);
});

it("property: every tree operation enforces the same depth limit and recovers after detaching the excess", () => {
  const limit = 16_384;
  const leaf = new Group();
  let root = leaf;
  for (let depth = 1; depth < limit; depth++) root = new Group().add(root);
  const visit = (node: Spatial) => {
    let count = 0;
    node.traverse(() => count++);
    return count;
  };
  const operations = [
    (node: Spatial) => visit(node),
    (node: Spatial) => node.traverseVisible(() => {}),
    (node: Spatial) => node.updateMatrixWorld(),
    (node: Spatial) => visit(node.clone()),
  ];
  for (const operation of operations) {
    operation(root);
    const extra = new Group().add(root);
    assert.throws(() => operation(extra), /limit/i);
    extra.remove(root);
    assert.equal(visit(root), limit);
    operation(root);
  }
});
