# 教學 02：載入 glTF 2.0 模型與上傳瀏覽器原生貼圖

OgreWM 刻意不在 WASM 內打包軟體 PNG / JPEG 解碼器以維持輕量（201.7 KB gzip），改由瀏覽器原生 `createImageBitmap` 解碼後直接上傳至 GPU。

## 1. 載入 `.glb` 模型並自動建構場景樹

```ts
const res = await fetch("/models/helmet.glb");
const bytes = new Uint8Array(await res.arrayBuffer());
const meshCount = sm.loadGltf(bytes);
console.log(`Instantiated ${meshCount} glTF meshes`);
```

## 2. 上傳 PBR 貼圖並綁定 ORM / Normal / Emissive 插槽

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
