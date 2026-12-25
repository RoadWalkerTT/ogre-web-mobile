# 教程 03：迁移既有 OGRE 资产（`.material`、`.mesh` 与 DotScene `.scene`）

[English](03-migrating-ogre-assets.en.md) · [繁體中文](03-migrating-ogre-assets.md) · **简体中文**　|　[文档目录](../README.zh-Hans.md)

OgreWM 内置 3 种经典 OGRE 资产解析器，可直接将既有项目资产转换为现代 DOD PBR 场景。

## 1. 解析 OGRE `.material` 脚本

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

## 2. 加载二进制 `.mesh` 或 XML `.mesh.xml`

```ts
// 二进制 .mesh（支持 MeshSerializer_v1.40 至 v1.100）
const binMesh = new Uint8Array(await (await fetch("/assets/ogrehead.mesh")).arrayBuffer());
sm.loadOgreBinaryMesh(binMesh);

// 或 XML .mesh.xml
const xmlMesh = await (await fetch("/assets/ogrehead.mesh.xml")).text();
sm.loadOgreMeshXml(xmlMesh);
```

## 3. 实例化 DotScene（`.scene`）节点阶层

```ts
const dotSceneXml = await (await fetch("/assets/level.scene")).text();
const createdNodes = sm.loadOgreDotSceneXml(dotSceneXml);
console.log(`Created ${createdNodes} scene nodes`);
```

---

[← 教程 02](02-gltf-pbr-textures.zh-Hans.md) · [教程 04 →](04-react-vue-mobile-hud.zh-Hans.md)
