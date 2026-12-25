# Tutorial 03 · Import OGRE `.material`, `.mesh` and DotScene `.scene` files

**English** · [繁體中文](03-migrating-ogre-assets.md) · [简体中文](03-migrating-ogre-assets.zh-Hans.md)　|　[Documentation](../README.en.md)

These three examples show how the built-in importers convert existing OGRE assets into a PBR scene.

## 1. Parse a `.material` script

```ts
sm.loadOgreMaterialScript(`
  material Examples/SteelPlate {
    technique {
      pass {
        diffuse 0.72 0.76 0.82 1.0
        specular 1.0 1.0 1.0 96.0
        alpha_rejection greater_equal 128
        texture_unit {
          texture steel_plate.png
        }
      }
    }
  }
`);
```

## 2. Load a binary `.mesh` or XML `.mesh.xml` mesh

```ts
// Binary .mesh (MeshSerializer_v1.40 through v1.100)
const binMesh = new Uint8Array(await (await fetch("/assets/ogrehead.mesh")).arrayBuffer());
sm.loadOgreBinaryMesh(binMesh);

// Alternatively, use .mesh.xml
const xmlMesh = await (await fetch("/assets/ogrehead.mesh.xml")).text();
sm.loadOgreMeshXml(xmlMesh);
```

## 3. Instantiate a DotScene (`.scene`) node hierarchy

```ts
const dotSceneXml = await (await fetch("/assets/level.scene")).text();
const createdNodes = sm.loadOgreDotSceneXml(dotSceneXml);
console.log(`Created ${createdNodes} scene nodes`);
```

---

[← Tutorial 02](02-gltf-pbr-textures.en.md) · [Tutorial 04 →](04-react-vue-mobile-hud.en.md)
