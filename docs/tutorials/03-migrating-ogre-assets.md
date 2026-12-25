# 教學 03：遷移既有 OGRE 資產（`.material`、`.mesh` 與 DotScene `.scene`）

[English](03-migrating-ogre-assets.en.md) · **繁體中文** · [简体中文](03-migrating-ogre-assets.zh-Hans.md)　|　[文件目錄](../README.md)

OgreWM 內建 3 種經典 OGRE 資產解析器，可直接將既有專案資產轉換為現代 DOD PBR 場景。

## 1. 解析 OGRE `.material` 腳本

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

## 2. 載入二進位 `.mesh` 或 XML `.mesh.xml`

```ts
// 二進位 .mesh（支援 MeshSerializer_v1.40 至 v1.100）
const binMesh = new Uint8Array(await (await fetch("/assets/ogrehead.mesh")).arrayBuffer());
sm.loadOgreBinaryMesh(binMesh);

// 或 XML .mesh.xml
const xmlMesh = await (await fetch("/assets/ogrehead.mesh.xml")).text();
sm.loadOgreMeshXml(xmlMesh);
```

## 3. 實例化 DotScene（`.scene`）節點階層

```ts
const dotSceneXml = await (await fetch("/assets/level.scene")).text();
const createdNodes = sm.loadOgreDotSceneXml(dotSceneXml);
console.log(`Created ${createdNodes} scene nodes`);
```

---

[← 教學 02](02-gltf-pbr-textures.md) · [教學 04 →](04-react-vue-mobile-hud.md)
