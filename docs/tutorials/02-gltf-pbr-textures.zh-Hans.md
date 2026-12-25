# 教程 02：加载 glTF 2.0 模型与自动解码内嵌 PBR 贴图

[English](02-gltf-pbr-textures.en.md) · [繁體中文](02-gltf-pbr-textures.md) · **简体中文**　|　[文档目录](../README.zh-Hans.md)

OgreWM 刻意不在 WASM 内打包软件 PNG / JPEG 解码器以维持轻量，改由平台原生接口（Web `createImageBitmap`、iOS `CGContext`、Android `BitmapFactory`）自动解码内嵌纹理并依材质用途自动套用 sRGB（Albedo / Emissive）与 Linear（Normal / ORM）色彩空间。

## 1. 一键加载 `.glb` 模型与所有内嵌贴图（含 `KHR_materials_clearcoat`）

```ts
const res = await fetch("/models/helmet.glb");
const bytes = new Uint8Array(await res.arrayBuffer());
const meshCount = await sm.loadGltfWithTextures(bytes);
console.log(`Instantiated ${meshCount} glTF meshes with native-decoded textures`);
```

## 2. 手动上传额外 PBR 贴图并绑定 ORM / Normal / Emissive 插槽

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

## 3. 切换 Compositor HDRI 环境与后处理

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

[← 教程 01](01-hello-cube.zh-Hans.md) · [教程 03 →](03-migrating-ogre-assets.zh-Hans.md)
