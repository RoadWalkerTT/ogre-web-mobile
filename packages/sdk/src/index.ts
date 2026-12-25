export {
  OgreOffscreenWorkerClient,
  supportsOffscreenCanvas,
} from "./worker/ogre-worker.js";
export type {
  OgreWorkerClientOptions,
  OgreWorkerInboundMessage,
  OgreWorkerOutboundMessage,
} from "./worker/ogre-worker.js";
export { attachOgreWorkerHost } from "./worker/ogre-worker-host.js";
export type {
  OgreWorkerHostOptions,
  WorkerScopeLike,
} from "./worker/ogre-worker-host.js";
export { WebXrController } from "./xr/webxr-session.js";
export type { WebXrSessionMode } from "./xr/webxr-session.js";
export { mountOgreForReact } from "./adapters/react.js";
export type { MountedOgreSession, OgreMountOptions } from "./adapters/react.js";
export { createOgreVueDirective, mountOgreForVue } from "./adapters/vue.js";
export { OgreRoot } from "./engine.js";
export { OrbitCameraController } from "./orbit-camera.js";
export type { OrbitCameraOptions } from "./orbit-camera.js";
export { SceneManager } from "./scene-manager.js";
export { Entity, SceneNode } from "./scene-node.js";
export {
  detectWebGraphicsBackend,
  hasBrowserWebGpu,
  InMemoryEngineBridge,
  parseBackendKind,
  probeBrowserWebGpuAdapter,
  resolveWebBackendPlan,
} from "./wasm-bridge.js";
export type { WebBackendLoaderStep } from "./wasm-bridge.js";
export type {
  CameraPerspective,
  CompositorOptions,
  EngineResourceStats,
  GpuPassTimings,
  SceneLight,
  EngineOptions,
  EnvironmentPresetName,
  FrameStats,
  GltfTextureLoadOptions,
  GltfTextureLoadResult,
  GraphicsBackend,
  RayPickHit,
  Vec3Tuple,
  WasmEngineBridge,
  WasmModuleExports,
} from "./types.js";
