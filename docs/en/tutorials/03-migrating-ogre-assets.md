# Tutorial 03: Migrate existing OGRE assets (`.material`, `.mesh`, and DotScene `.scene`)

[繁體中文](../../tutorials/03-migrating-ogre-assets.md) · **English** · [Documentation](../README.md)

OgreWM includes classic asset parsers that let you import existing project assets into a modern DOD PBR scene.

## 1. Parse an OGRE `.material` script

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

## 2. Load binary `.mesh` or XML `.mesh.xml`

```ts
// Binary .mesh (supports MeshSerializer_v1.40 through v1.100)
const binMesh = new Uint8Array(await (await fetch("/assets/ogrehead.mesh")).arrayBuffer());
sm.loadOgreBinaryMesh(binMesh);

// Or XML .mesh.xml
const xmlMesh = await (await fetch("/assets/ogrehead.mesh.xml")).text();
sm.loadOgreMeshXml(xmlMesh);
```

## 3. Instantiate a DotScene (`.scene`) node hierarchy

```ts
const dotSceneXml = await (await fetch("/assets/level.scene")).text();
const createdNodes = sm.loadOgreDotSceneXml(dotSceneXml);
console.log(`Created ${createdNodes} scene nodes`);
```
