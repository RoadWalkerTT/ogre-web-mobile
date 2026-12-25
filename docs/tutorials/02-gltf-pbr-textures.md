# 教學 02：載入 glTF 2.0 模型與自動解碼內嵌 PBR 貼圖

[English](02-gltf-pbr-textures.en.md) · **繁體中文** · [简体中文](02-gltf-pbr-textures.zh-Hans.md)　|　[文件目錄](../README.md)

OgreWM 刻意不在 WASM 內打包軟體 PNG / JPEG 解碼器以維持輕量，改由平台原生介面（Web `createImageBitmap`、iOS `CGContext`、Android `BitmapFactory`）自動解碼內嵌紋理並依材質用途自動套用 sRGB（Albedo / Emissive）與 Linear（Normal / ORM）色彩空間。

## 1. 一鍵載入 `.glb` 模型與所有內嵌貼圖（含 `KHR_materials_clearcoat`）

```ts
const res = await fetch("/models/helmet.glb");
const bytes = new Uint8Array(await res.arrayBuffer());
const meshCount = await sm.loadGltfWithTextures(bytes);
console.log(`Instantiated ${meshCount} glTF meshes with native-decoded textures`);
```

## 2. 手動上傳額外 PBR 貼圖並綁定 ORM / Normal / Emissive 插槽

```ts
const albedoId = await sm.loadTextureFromUrl("/textures/helmet_albedo.png", true);
const normalId = await sm.loadTextureFromUrl("/textures/helmet_normal.png", false);
const ormId = await sm.loadTextureFromUrl("/textures/helmet_orm.png", false);

sm.bindMaterialTextures(1, {
  albedo: albedoId,
  normal: normalId,
  orm: ormId,
});
```

## 3. 切換 Compositor HDRI 環境與後處理

```ts
root.setCompositor({
  shadowsEnabled: true,
  toneMappingEnabled: true,
  exposure: 1.25,
  bloomIntensity: 0.3,
  fxaaEnabled: true,
  iblIntensity: 0.45,
  environment: "sunset",
});
```

---

[← 教學 01](01-hello-cube.md) · [教學 03 →](03-migrating-ogre-assets.md)
