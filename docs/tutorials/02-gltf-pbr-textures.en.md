# Tutorial 02 · Load glTF 2.0 models with embedded PBR textures

**English** · [繁體中文](02-gltf-pbr-textures.md) · [简体中文](02-gltf-pbr-textures.zh-Hans.md)　|　[Documentation](../README.en.md)

OgreWM keeps PNG and JPEG decoding outside WASM. The browser uses `createImageBitmap`, iOS uses `CGContext` and Android uses `BitmapFactory`. Albedo and emissive textures use sRGB. Normal and ORM textures use linear values.

## 1. Load a `.glb` file and its embedded textures, including `KHR_materials_clearcoat`

```ts
const res = await fetch("/models/helmet.glb");
const bytes = new Uint8Array(await res.arrayBuffer());
const meshCount = await sm.loadGltfWithTextures(bytes);
console.log(`Instantiated ${meshCount} glTF meshes with native-decoded textures`);
```

## 2. Upload additional textures and bind the PBR slots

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

## 3. Change the HDR environment and postprocessing settings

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

[← Tutorial 01](01-hello-cube.en.md) · [Tutorial 03 →](03-migrating-ogre-assets.en.md)
