# Tutorial 02: Load glTF 2.0 models and decode embedded PBR textures

[繁體中文](../../tutorials/02-gltf-pbr-textures.md) · **English** · [Documentation](../README.md)

OgreWM keeps WASM slim by leaving software PNG/JPEG decoding out of the bundle (historical v1.0.0 WebGPU core: 252 KB gzip). It uses native platform decoders (web `createImageBitmap`, iOS `CGContext`, Android `BitmapFactory`) for embedded textures and selects sRGB for albedo/emissive or linear for normal/ORM according to material usage.

## 1. Load a `.glb` model with embedded textures (including `KHR_materials_clearcoat`)

```ts
const res = await fetch("/models/helmet.glb");
const bytes = new Uint8Array(await res.arrayBuffer());
const meshCount = await sm.loadGltfWithTextures(bytes);
console.log(`Instantiated ${meshCount} glTF meshes with native-decoded textures`);
```

## 2. Upload additional PBR textures and bind material slots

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

## 3. Switch compositor HDRI environment and post-processing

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
