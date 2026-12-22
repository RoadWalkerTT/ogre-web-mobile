pub mod backend;
pub mod compositor;
pub mod error;
pub mod headless;
pub mod pipeline;
pub mod renderer;
pub mod uniforms;

pub use backend::{BackendKind, BackendPreference, RenderConfig};
pub use compositor::{CompositorConfig, CompositorPassKind, EnvironmentPreset};
pub use error::RenderError;
pub use headless::{render_offscreen_rgba, OffscreenFrame};
pub use pipeline::{align_up, GpuMesh, GpuTexture, PbrRenderer};
pub use renderer::{
    DrawCommand, FrameRenderStats, InstanceData, InstancedBatch, RenderQueue, WgpuContext,
    PBR_WGSL_SOURCE, POSTPROCESS_WGSL_SOURCE, SHADOW_WGSL_SOURCE,
};
pub use uniforms::{
    CameraUniform, CompositorUniform, GpuLight, LightArrayUniform, MaterialUniform, ModelUniform,
    MAX_LIGHTS,
};
