export { FramePacer, type SubmissionQueue } from "./procedural/frame-pacer.js";
export { FrameProfiler, type FrameSample, type HostStage } from "./frame-profiler.js";
export { FrameBudget } from "./frame-budget.js";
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
export { SurfaceUnavailableError } from "./lifecycle.js";
export { FrameProjection } from "./frame-projection.js";
export type {
  EntityQuery, FrameViewport, ProjectedPoint, ScreenPickHit, ScreenPickOptions, ScreenRay,
} from "./frame-projection.js";
export { OgreRoot } from "./engine.js";
export { OrbitCameraController } from "./orbit-camera.js";
export type { OrbitCameraOptions } from "./orbit-camera.js";
export type { BoxInstance, BoxInstanceGroup } from "./scene-manager.js";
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
  GpuProfile,
  GpuProfileDetails,
  SceneLight,
  EngineOptions,
  RendererLoss,
  RendererReady,
  EnvironmentPresetName,
  FrameStats,
  MeshHandle,
  GltfTextureLoadOptions,
  InstancePatch,
  InstanceUploadStats,
  InstanceCopyStats,
  GltfTextureLoadResult,
  GraphicsBackend,
  RayPickHit,
  Vec3Tuple,
  WasmEngineBridge,
  WasmModuleExports,
} from "./types.js";
