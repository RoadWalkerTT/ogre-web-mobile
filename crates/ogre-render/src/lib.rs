pub mod backend;
pub mod compositor;
pub mod debug_draw;
pub mod error;
mod gpu_timer;
pub mod headless;
pub mod ibl;
pub mod pipeline;
pub mod renderer;
mod shadow_cache;
pub mod uniforms;

pub use backend::{BackendKind, BackendPreference, RenderConfig};
pub use compositor::{CompositorConfig, CompositorPassKind, EnvironmentPreset};
pub use debug_draw::{DebugDrawFlags, DebugLineBatch, DebugVertex};
pub use error::RenderError;
pub use gpu_timer::{GpuProfile, GpuTimings};
pub use headless::{
    render_offscreen_rgba, render_offscreen_rgba_multi_skin, render_offscreen_rgba_skinned,
    OffscreenFrame,
};
pub use ibl::{
    build_prefiltered_mips, generate_ggx_brdf_lut_rgba8, parse_radiance_hdr,
    parse_radiance_hdr_with_budget, synthesize_preset_hdr, GpuIblResources, HdrImage,
    DEFAULT_HDR_MAX_DECODED_BYTES,
};
pub use pipeline::{align_up, GpuMesh, GpuResourceStats, GpuTexture, PbrRenderer, StreamVertex};
pub use renderer::{
    DrawCommand, FrameRenderStats, InstanceData, InstancedBatch, RenderQueue, WgpuContext,
    DEBUG_WGSL_SOURCE, PBR_WGSL_SOURCE, POSTPROCESS_WGSL_SOURCE, SHADOW_WGSL_SOURCE,
};
pub use uniforms::{
    compute_csm_light_vps, compute_directional_light_vp, CameraUniform, CompositorUniform,
    GpuLight, LightArrayUniform, MaterialUniform, ModelUniform, ShadowCascadeUniform, SkinUniform,
    MAX_LIGHTS, MAX_SKIN_JOINTS, SHADOW_ATLAS_HEIGHT, SHADOW_ATLAS_WIDTH, SHADOW_CASCADE_COUNT,
    SHADOW_TILE_SIZE,
};

#[cfg(all(test, not(target_arch = "wasm32")))]
mod properties;
