#ifndef OGRE_MOBILE_H
#define OGRE_MOBILE_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

/**
 * Threading & Ownership Contract (C ABI):
 * - A `MobileEngineHandle*` is NOT internally synchronized for concurrent C ABI calls.
 * - Callers MUST serialize all accesses to a given handle (e.g., confine to a single render/UI
 *   thread or guard every call and `ogre_mobile_destroy` with an external mutex).
 * - Never invoke any function concurrently with `ogre_mobile_destroy`, and never use a handle
 *   after `ogre_mobile_destroy` returns.
 */

#ifdef __cplusplus
extern "C" {
#endif

typedef struct MobileEngineHandle MobileEngineHandle;

typedef enum OgreSurfaceLifecycleState {
    OGRE_SURFACE_DETACHED = 0,
    OGRE_SURFACE_ATTACHED = 1,
    OGRE_SURFACE_PAUSED = 2
} OgreSurfaceLifecycleState;

MobileEngineHandle* ogre_mobile_create(uint32_t width, uint32_t height);
int32_t ogre_mobile_attach_surface(
    MobileEngineHandle* engine,
    void* native_surface,
    uint32_t width,
    uint32_t height
);
void ogre_mobile_pause(MobileEngineHandle* engine);
void ogre_mobile_resume(MobileEngineHandle* engine);
void ogre_mobile_detach_surface(MobileEngineHandle* engine);
uint32_t ogre_mobile_lifecycle_state(const MobileEngineHandle* engine);

void ogre_mobile_resize(
    MobileEngineHandle* engine,
    uint32_t logical_width,
    uint32_t logical_height,
    float dpr
);
void ogre_mobile_set_dpr_cap(MobileEngineHandle* engine, float dpr_cap);
void ogre_mobile_orbit_camera(
    MobileEngineHandle* engine,
    float delta_yaw,
    float delta_pitch,
    float zoom_delta
);

uint64_t ogre_mobile_create_node(
    MobileEngineHandle* engine,
    uint64_t parent_raw,
    const char* name_utf8
);
int32_t ogre_mobile_set_node_rotation(
    MobileEngineHandle* engine,
    uint64_t node_raw,
    float pitch_rad,
    float yaw_rad,
    float roll_rad
);
int32_t ogre_mobile_load_ogre_material(
    MobileEngineHandle* engine,
    const char* script_utf8
);
int32_t ogre_mobile_load_gltf(
    MobileEngineHandle* engine,
    const uint8_t* data,
    size_t len
);
void ogre_mobile_set_compositor(
    MobileEngineHandle* engine,
    bool shadows_enabled,
    bool tone_mapping_enabled,
    float exposure,
    float bloom_intensity,
    bool fxaa_enabled
);
void ogre_mobile_set_compositor_v2(
    MobileEngineHandle* engine,
    bool skybox_enabled,
    float skybox_roughness,
    uint32_t msaa_samples
);
bool ogre_mobile_set_gpu_profiling(MobileEngineHandle* engine, bool enabled);
bool ogre_mobile_get_gpu_timings(MobileEngineHandle* engine, double* out_five_f64);
uint64_t ogre_mobile_resident_asset_bytes(const MobileEngineHandle* engine);
void ogre_mobile_set_environment(MobileEngineHandle* engine, uint32_t preset);
int32_t ogre_mobile_load_hdr_environment(
    MobileEngineHandle* engine,
    const uint8_t* data,
    size_t len
);
int32_t ogre_mobile_load_ktx2_texture(
    MobileEngineHandle* engine,
    const uint8_t* data,
    size_t len
);
int32_t ogre_mobile_play_animation(
    MobileEngineHandle* engine,
    uint32_t clip_index,
    float blend_duration_sec
);
int32_t ogre_mobile_play_skeleton_animation(
    MobileEngineHandle* engine,
    uint32_t skin_slot,
    uint32_t clip_index,
    float blend_duration_sec
);
uint64_t ogre_mobile_pick_screen_point(
    MobileEngineHandle* engine,
    float norm_x,
    float norm_y
);
uint32_t ogre_mobile_pending_image_count(const MobileEngineHandle* engine);
int32_t ogre_mobile_pending_image_tex_id(const MobileEngineHandle* engine, uint32_t index);
bool ogre_mobile_pending_image_is_srgb(const MobileEngineHandle* engine, uint32_t index);
size_t ogre_mobile_pending_image_len(const MobileEngineHandle* engine, uint32_t index);
size_t ogre_mobile_copy_pending_image_bytes(
    const MobileEngineHandle* engine,
    uint32_t index,
    uint8_t* out_buf,
    size_t out_cap
);
void ogre_mobile_clear_pending_images(MobileEngineHandle* engine);
int32_t ogre_mobile_replace_texture_rgba(
    MobileEngineHandle* engine,
    uint32_t texture_id,
    uint32_t width,
    uint32_t height,
    const uint8_t* rgba_data,
    size_t len,
    bool srgb
);
void ogre_mobile_set_debug_draw(
    MobileEngineHandle* engine,
    bool wireframe_aabb,
    bool light_gizmos
);
int32_t ogre_mobile_load_ogre_compositor(
    MobileEngineHandle* engine,
    const char* script_utf8
);
int32_t ogre_mobile_load_ogre_particle(
    MobileEngineHandle* engine,
    const char* script_utf8,
    float x,
    float y,
    float z,
    uint32_t material_id
);
uint32_t ogre_mobile_gc_gpu_resources(MobileEngineHandle* engine);

uint32_t ogre_mobile_render_frame(MobileEngineHandle* engine);
void ogre_mobile_destroy(MobileEngineHandle* engine);

#ifdef __cplusplus
}
#endif

#endif // OGRE_MOBILE_H
