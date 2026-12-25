import assert from "node:assert/strict";
import { it } from "node:test";
import { CharacterAppearance, EquipmentSlots } from "./character.js";
import { Group } from "./scene.js";
import { MeshStandardMaterial, Texture, packPbrMaterial } from "./surface.js";
import { MaterialSlots } from "./render-device.js";

it("reuses one mutable slot per character, shares atlases and rejects partial writes", () => {
  const source = new MeshStandardMaterial({map:new Texture()});
  const make = () => new CharacterAppearance(source, ["left","right"] as const, ["face"] as const);
  const a=make(), b=make(), slots=new MaterialSlots();
  const rows: Float32Array[]=[];
  const api={material:(p:Float32Array)=>rows.push(p)-1,update_material:(id:number,p:Float32Array)=>{rows[id]=p;}};
  const id=(m:typeof source)=>slots.resolve(api,m,()=>packPbrMaterial(m,()=>-1));
  assert.equal(id(b.material),0);
  const saved=rows[0];
  for(let i=1;i<=1000;i++){
    a.set({base:i,regions:{left:{color:0xffffff,cutoff:i/1000}},layers:{face:{color:0xff0000,opacity:0.5}}});
    assert.equal(id(a.material),1);
  }
  assert.equal(a.material.map,source.map);
  assert.equal(rows.length,2);
  assert.equal(rows[0],saved);
  assert.equal(rows[1]!.length,55);
  assert.equal(rows[1]![51],0.5);
  assert.equal(rows[1]![22],1);
  const before=rows[1];
  assert.throws(()=>a.set({base:0,layers:{face:{color:0,opacity:NaN}}}));
  assert.equal(id(a.material),1);
  assert.equal(rows[1],before);
  a.set({base:0});
  assert.equal(id(a.material),1);
  assert.ok(rows[1]!.slice(19).every(n=>n===0));
  assert.throws(()=>new CharacterAppearance(source,["a","a"],[]));
});

it("swaps named attachments without losing the animated joint transform",()=>{
  const head=new Group(), a=new Group(), b=new Group(), child=new Group();
  head.add(child);
  const slots=new EquipmentSlots({eyes:head,nose:head});
  slots.anchor("eyes").position.y=2;
  slots.attach("eyes",a).attach("eyes",b);
  head.position.y=3; head.updateMatrixWorld();
  assert.equal(b.matrixWorld.elements[13],5);
  assert.equal(a.parent,null);
  assert.equal(child.parent,head);
  assert.throws(()=>slots.attach("nose",b));
  assert.equal(slots.detach("eyes"),b);
  assert.equal(slots.current("eyes"),undefined);
});
