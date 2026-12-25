#![cfg(target_os = "android")]

use crate::{
    ogre_mobile_attach_surface, ogre_mobile_clear_pending_images,
    ogre_mobile_copy_pending_image_bytes, ogre_mobile_create, ogre_mobile_destroy,
    ogre_mobile_detach_surface, ogre_mobile_gc_gpu_resources, ogre_mobile_get_gpu_timings,
    ogre_mobile_load_gltf, ogre_mobile_load_hdr_environment, ogre_mobile_load_ktx2_texture,
    ogre_mobile_load_ogre_compositor, ogre_mobile_load_ogre_material,
    ogre_mobile_load_ogre_particle, ogre_mobile_orbit_camera, ogre_mobile_pause,
    ogre_mobile_pending_image_count, ogre_mobile_pending_image_is_srgb,
    ogre_mobile_pending_image_len, ogre_mobile_pending_image_tex_id, ogre_mobile_pick_screen_point,
    ogre_mobile_play_animation, ogre_mobile_play_skeleton_animation, ogre_mobile_render_frame,
    ogre_mobile_replace_texture_rgba, ogre_mobile_resident_asset_bytes, ogre_mobile_resize,
    ogre_mobile_resume, ogre_mobile_set_compositor_v2, ogre_mobile_set_debug_draw,
    ogre_mobile_set_dpr_cap, ogre_mobile_set_environment, ogre_mobile_set_gpu_profiling,
    MobileEngineHandle,
};
use jni::objects::{JByteArray, JClass, JObject, JString};
use jni::sys::{jfloat, jint, jlong};
use jni::JNIEnv;
use std::ffi::{c_char, c_int, c_void, CString};
use std::panic::{self, AssertUnwindSafe};
use std::sync::Once;

#[link(name = "log")]
extern "C" {
    fn __android_log_write(prio: c_int, tag: *const c_char, text: *const c_char) -> c_int;
}

const ANDROID_LOG_INFO: c_int = 4;
const ANDROID_LOG_ERROR: c_int = 6;
static PANIC_HOOK_INIT: Once = Once::new();

pub(crate) fn android_log(prio: c_int, msg: &str) {
    if let (Ok(tag), Ok(text)) = (CString::new("OgreWM"), CString::new(msg)) {
        // SAFETY: Both CString pointers are valid null-terminated UTF-8 strings.
        unsafe {
            __android_log_write(prio, tag.as_ptr(), text.as_ptr());
        }
    }
}

fn ensure_panic_hook() {
    PANIC_HOOK_INIT.call_once(|| {
        panic::set_hook(Box::new(|info| {
            android_log(ANDROID_LOG_ERROR, &format!("Rust panic: {info}"));
        }));
    });
}

/// Releases any previously retained `ANativeWindow*` stored on the engine handle.
pub(crate) unsafe fn release_android_window(window_ptr: *mut c_void) {
    if !window_ptr.is_null() {
        // SAFETY: Pointer was acquired via `ANativeWindow_fromSurface`.
        unsafe {
            ndk_sys::ANativeWindow_release(window_ptr.cast::<ndk_sys::ANativeWindow>());
        }
    }
}

#[no_mangle]
pub extern "system" fn Java_org_ogrewm_mobile_OgreSurfaceView_nativeCreate(
    _env: JNIEnv<'_>,
    _class: JClass<'_>,
    width: jint,
    height: jint,
) -> jlong {
    ensure_panic_hook();
    android_log(ANDROID_LOG_INFO, &format!("nativeCreate({width}x{height})"));
    let ptr = ogre_mobile_create(width.max(1) as u32, height.max(1) as u32);
    ptr as jlong
}

#[no_mangle]
pub unsafe extern "system" fn Java_org_ogrewm_mobile_OgreSurfaceView_nativeAttachSurface(
    env: JNIEnv<'_>,
    _class: JClass<'_>,
    engine_ptr: jlong,
    surface: JObject<'_>,
    width: jint,
    height: jint,
) -> jint {
    ensure_panic_hook();
    if engine_ptr == 0 || surface.is_null() {
        return -1;
    }
    // SAFETY: Converts Java android.view.Surface into a retained ANativeWindow*.
    let native_window = unsafe {
        ndk_sys::ANativeWindow_fromSurface(env.get_native_interface().cast(), surface.as_raw())
    };
    if native_window.is_null() {
        android_log(ANDROID_LOG_ERROR, "ANativeWindow_fromSurface returned null");
        return -2;
    }

    let handle = engine_ptr as *mut MobileEngineHandle;
    let result = panic::catch_unwind(AssertUnwindSafe(|| {
        // SAFETY: Retain handle ownership on `MobileEngineHandle` so detach/destroy releases it.
        unsafe {
            (*handle).replace_android_window(native_window.cast::<c_void>());
            ogre_mobile_attach_surface(
                handle,
                native_window.cast::<c_void>(),
                width.max(1) as u32,
                height.max(1) as u32,
            )
        }
    }));

    match result {
        Ok(0) => {
            android_log(
                ANDROID_LOG_INFO,
                &format!("nativeAttachSurface succeeded ({width}x{height})"),
            );
            0
        }
        Ok(rc) => {
            android_log(
                ANDROID_LOG_ERROR,
                &format!("nativeAttachSurface returned error code {rc}"),
            );
            unsafe {
                (*handle).clear_android_window();
            }
            rc as jint
        }
        Err(_) => {
            android_log(ANDROID_LOG_ERROR, "nativeAttachSurface panicked (caught)");
            unsafe {
                (*handle).clear_android_window();
            }
            -3
        }
    }
}

#[no_mangle]
pub unsafe extern "system" fn Java_org_ogrewm_mobile_OgreSurfaceView_nativePause(
    _env: JNIEnv<'_>,
    _class: JClass<'_>,
    engine_ptr: jlong,
) {
    if engine_ptr != 0 {
        // SAFETY: Validated non-zero pointer from `nativeCreate`.
        unsafe { ogre_mobile_pause(engine_ptr as *mut MobileEngineHandle) };
    }
}

#[no_mangle]
pub unsafe extern "system" fn Java_org_ogrewm_mobile_OgreSurfaceView_nativeResume(
    _env: JNIEnv<'_>,
    _class: JClass<'_>,
    engine_ptr: jlong,
) {
    if engine_ptr != 0 {
        // SAFETY: Validated non-zero pointer from `nativeCreate`.
        unsafe { ogre_mobile_resume(engine_ptr as *mut MobileEngineHandle) };
    }
}

#[no_mangle]
pub unsafe extern "system" fn Java_org_ogrewm_mobile_OgreSurfaceView_nativeDetachSurface(
    _env: JNIEnv<'_>,
    _class: JClass<'_>,
    engine_ptr: jlong,
) {
    if engine_ptr != 0 {
        let handle = engine_ptr as *mut MobileEngineHandle;
        // SAFETY: Detach wgpu surface before releasing ANativeWindow*.
        unsafe {
            ogre_mobile_detach_surface(handle);
            (*handle).clear_android_window();
        }
    }
}

#[no_mangle]
pub unsafe extern "system" fn Java_org_ogrewm_mobile_OgreSurfaceView_nativeResize(
    _env: JNIEnv<'_>,
    _class: JClass<'_>,
    engine_ptr: jlong,
    width: jint,
    height: jint,
    dpr: jfloat,
) {
    if engine_ptr != 0 {
        // SAFETY: Validated non-zero pointer from `nativeCreate`.
        unsafe {
            ogre_mobile_resize(
                engine_ptr as *mut MobileEngineHandle,
                width.max(1) as u32,
                height.max(1) as u32,
                dpr,
            );
        }
    }
}

#[no_mangle]
pub unsafe extern "system" fn Java_org_ogrewm_mobile_OgreSurfaceView_nativeSetDprCap(
    _env: JNIEnv<'_>,
    _class: JClass<'_>,
    engine_ptr: jlong,
    dpr_cap: jfloat,
) {
    if engine_ptr != 0 {
        // SAFETY: Validated non-zero pointer from `nativeCreate`.
        unsafe { ogre_mobile_set_dpr_cap(engine_ptr as *mut MobileEngineHandle, dpr_cap) };
    }
}

#[no_mangle]
pub unsafe extern "system" fn Java_org_ogrewm_mobile_OgreSurfaceView_nativeOrbitCamera(
    _env: JNIEnv<'_>,
    _class: JClass<'_>,
    engine_ptr: jlong,
    delta_yaw: jfloat,
    delta_pitch: jfloat,
    zoom_delta: jfloat,
) {
    if engine_ptr != 0 {
        // SAFETY: Validated non-zero pointer from `nativeCreate`.
        unsafe {
            ogre_mobile_orbit_camera(
                engine_ptr as *mut MobileEngineHandle,
                delta_yaw,
                delta_pitch,
                zoom_delta,
            );
        }
    }
}

#[no_mangle]
pub unsafe extern "system" fn Java_org_ogrewm_mobile_OgreSurfaceView_nativeRenderFrame(
    _env: JNIEnv<'_>,
    _class: JClass<'_>,
    engine_ptr: jlong,
) -> jint {
    if engine_ptr == 0 {
        return 0;
    }
    // SAFETY: Validated non-zero pointer from `nativeCreate`.
    unsafe { ogre_mobile_render_frame(engine_ptr as *mut MobileEngineHandle) as jint }
}

#[no_mangle]
pub unsafe extern "system" fn Java_org_ogrewm_mobile_OgreSurfaceView_nativeSetEnvironment(
    _env: JNIEnv<'_>,
    _class: JClass<'_>,
    engine_ptr: jlong,
    preset: jint,
) {
    if engine_ptr != 0 {
        // SAFETY: Validated non-zero pointer from `nativeCreate`.
        unsafe {
            ogre_mobile_set_environment(engine_ptr as *mut MobileEngineHandle, preset.max(0) as u32)
        };
    }
}

#[no_mangle]
pub unsafe extern "system" fn Java_org_ogrewm_mobile_OgreSurfaceView_nativePlayAnimation(
    _env: JNIEnv<'_>,
    _class: JClass<'_>,
    engine_ptr: jlong,
    clip_index: jint,
    blend_duration_sec: jfloat,
) -> jint {
    if engine_ptr == 0 {
        return -1;
    }
    // SAFETY: Validated non-zero pointer from `nativeCreate`.
    unsafe {
        ogre_mobile_play_animation(
            engine_ptr as *mut MobileEngineHandle,
            clip_index.max(0) as u32,
            blend_duration_sec,
        ) as jint
    }
}

#[no_mangle]
pub unsafe extern "system" fn Java_org_ogrewm_mobile_OgreSurfaceView_nativePlaySkeletonAnimation(
    _env: JNIEnv<'_>,
    _class: JClass<'_>,
    engine_ptr: jlong,
    skin_slot: jint,
    clip_index: jint,
    blend_duration_sec: jfloat,
) -> jint {
    if engine_ptr == 0 {
        return -1;
    }
    // SAFETY: Validated non-zero pointer from `nativeCreate`.
    unsafe {
        ogre_mobile_play_skeleton_animation(
            engine_ptr as *mut MobileEngineHandle,
            skin_slot.max(0) as u32,
            clip_index.max(0) as u32,
            blend_duration_sec,
        ) as jint
    }
}

#[no_mangle]
pub unsafe extern "system" fn Java_org_ogrewm_mobile_OgreSurfaceView_nativePickScreenPoint(
    _env: JNIEnv<'_>,
    _class: JClass<'_>,
    engine_ptr: jlong,
    norm_x: jfloat,
    norm_y: jfloat,
) -> jlong {
    if engine_ptr == 0 {
        return 0;
    }
    // SAFETY: Validated non-zero pointer from `nativeCreate`.
    unsafe {
        ogre_mobile_pick_screen_point(engine_ptr as *mut MobileEngineHandle, norm_x, norm_y)
            as jlong
    }
}

#[no_mangle]
pub unsafe extern "system" fn Java_org_ogrewm_mobile_OgreSurfaceView_nativeLoadGltf(
    env: JNIEnv<'_>,
    _class: JClass<'_>,
    engine_ptr: jlong,
    data: JByteArray<'_>,
) -> jint {
    if engine_ptr == 0 || data.is_null() {
        return -1;
    }
    let Ok(bytes) = env.convert_byte_array(data) else {
        return -2;
    };
    // SAFETY: Validated pointer and byte slice from JVM array.
    unsafe {
        ogre_mobile_load_gltf(
            engine_ptr as *mut MobileEngineHandle,
            bytes.as_ptr(),
            bytes.len(),
        ) as jint
    }
}

#[no_mangle]
pub unsafe extern "system" fn Java_org_ogrewm_mobile_OgreSurfaceView_nativeLoadHdrEnvironment(
    env: JNIEnv<'_>,
    _class: JClass<'_>,
    engine_ptr: jlong,
    data: JByteArray<'_>,
) -> jint {
    if engine_ptr == 0 || data.is_null() {
        return -1;
    }
    let Ok(bytes) = env.convert_byte_array(data) else {
        return -2;
    };
    // SAFETY: Validated pointer and byte slice from JVM array.
    unsafe {
        ogre_mobile_load_hdr_environment(
            engine_ptr as *mut MobileEngineHandle,
            bytes.as_ptr(),
            bytes.len(),
        ) as jint
    }
}

#[no_mangle]
pub unsafe extern "system" fn Java_org_ogrewm_mobile_OgreSurfaceView_nativeLoadKtx2Texture(
    env: JNIEnv<'_>,
    _class: JClass<'_>,
    engine_ptr: jlong,
    data: JByteArray<'_>,
) -> jint {
    if engine_ptr == 0 || data.is_null() {
        return -1;
    }
    let Ok(bytes) = env.convert_byte_array(data) else {
        return -2;
    };
    // SAFETY: Validated pointer and byte slice from JVM array.
    unsafe {
        ogre_mobile_load_ktx2_texture(
            engine_ptr as *mut MobileEngineHandle,
            bytes.as_ptr(),
            bytes.len(),
        ) as jint
    }
}

#[no_mangle]
pub unsafe extern "system" fn Java_org_ogrewm_mobile_OgreSurfaceView_nativeLoadOgreMaterial(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    engine_ptr: jlong,
    script: JString<'_>,
) -> jint {
    if engine_ptr == 0 || script.is_null() {
        return -1;
    }
    let Ok(java_str) = env.get_string(&script) else {
        return -2;
    };
    let Ok(cstr) = CString::new(java_str.to_string_lossy().as_ref()) else {
        return -2;
    };
    // SAFETY: Validated pointer and null-terminated UTF-8 CString.
    unsafe {
        ogre_mobile_load_ogre_material(engine_ptr as *mut MobileEngineHandle, cstr.as_ptr()) as jint
    }
}

#[no_mangle]
pub unsafe extern "system" fn Java_org_ogrewm_mobile_OgreSurfaceView_nativePendingImageCount(
    _env: JNIEnv<'_>,
    _class: JClass<'_>,
    engine_ptr: jlong,
) -> jint {
    if engine_ptr == 0 {
        return 0;
    }
    // SAFETY: Validated non-zero pointer from `nativeCreate`.
    unsafe { ogre_mobile_pending_image_count(engine_ptr as *const MobileEngineHandle) as jint }
}

#[no_mangle]
pub unsafe extern "system" fn Java_org_ogrewm_mobile_OgreSurfaceView_nativePendingImageTexId(
    _env: JNIEnv<'_>,
    _class: JClass<'_>,
    engine_ptr: jlong,
    index: jint,
) -> jint {
    if engine_ptr == 0 || index < 0 {
        return -1;
    }
    // SAFETY: Validated non-zero pointer from `nativeCreate`.
    unsafe {
        ogre_mobile_pending_image_tex_id(engine_ptr as *const MobileEngineHandle, index as u32)
            as jint
    }
}

#[no_mangle]
pub unsafe extern "system" fn Java_org_ogrewm_mobile_OgreSurfaceView_nativePendingImageIsSrgb(
    _env: JNIEnv<'_>,
    _class: JClass<'_>,
    engine_ptr: jlong,
    index: jint,
) -> jint {
    if engine_ptr == 0 || index < 0 {
        return 1;
    }
    // SAFETY: Validated non-zero pointer from `nativeCreate`.
    let srgb = unsafe {
        ogre_mobile_pending_image_is_srgb(engine_ptr as *const MobileEngineHandle, index as u32)
    };
    if srgb {
        1
    } else {
        0
    }
}

#[no_mangle]
pub unsafe extern "system" fn Java_org_ogrewm_mobile_OgreSurfaceView_nativePendingImageBytes<'a>(
    env: JNIEnv<'a>,
    _class: JClass<'a>,
    engine_ptr: jlong,
    index: jint,
) -> JByteArray<'a> {
    if engine_ptr == 0 || index < 0 {
        return env
            .byte_array_from_slice(&[])
            .unwrap_or_else(|_| JByteArray::default());
    }
    let handle = engine_ptr as *const MobileEngineHandle;
    // SAFETY: Validated non-zero pointer from `nativeCreate`.
    let len = unsafe { ogre_mobile_pending_image_len(handle, index as u32) };
    let mut buf = vec![0u8; len];
    if len > 0 {
        // SAFETY: `buf` is freshly allocated with exact length `len`.
        let copied = unsafe {
            ogre_mobile_copy_pending_image_bytes(handle, index as u32, buf.as_mut_ptr(), len)
        };
        buf.truncate(copied);
    }
    env.byte_array_from_slice(&buf)
        .unwrap_or_else(|_| JByteArray::default())
}

#[no_mangle]
pub unsafe extern "system" fn Java_org_ogrewm_mobile_OgreSurfaceView_nativeClearPendingImages(
    _env: JNIEnv<'_>,
    _class: JClass<'_>,
    engine_ptr: jlong,
) {
    if engine_ptr != 0 {
        // SAFETY: Validated non-zero pointer from `nativeCreate`.
        unsafe { ogre_mobile_clear_pending_images(engine_ptr as *mut MobileEngineHandle) };
    }
}

#[no_mangle]
pub unsafe extern "system" fn Java_org_ogrewm_mobile_OgreSurfaceView_nativeReplaceTextureRgba(
    env: JNIEnv<'_>,
    _class: JClass<'_>,
    engine_ptr: jlong,
    texture_id: jint,
    width: jint,
    height: jint,
    rgba: JByteArray<'_>,
    srgb: jint,
) -> jint {
    if engine_ptr == 0 || rgba.is_null() || texture_id < 0 || width <= 0 || height <= 0 {
        return -1;
    }
    let Ok(bytes) = env.convert_byte_array(rgba) else {
        return -2;
    };
    // SAFETY: Validated pointer and byte slice from JVM array.
    unsafe {
        ogre_mobile_replace_texture_rgba(
            engine_ptr as *mut MobileEngineHandle,
            texture_id as u32,
            width as u32,
            height as u32,
            bytes.as_ptr(),
            bytes.len(),
            srgb != 0,
        ) as jint
    }
}

#[no_mangle]
pub unsafe extern "system" fn Java_org_ogrewm_mobile_OgreSurfaceView_nativeSetDebugDraw(
    _env: JNIEnv<'_>,
    _class: JClass<'_>,
    engine_ptr: jlong,
    wireframe_aabb: jint,
    light_gizmos: jint,
) {
    if engine_ptr != 0 {
        // SAFETY: Validated non-zero pointer from `nativeCreate`.
        unsafe {
            ogre_mobile_set_debug_draw(
                engine_ptr as *mut MobileEngineHandle,
                wireframe_aabb != 0,
                light_gizmos != 0,
            );
        }
    }
}

#[no_mangle]
pub unsafe extern "system" fn Java_org_ogrewm_mobile_OgreSurfaceView_nativeLoadOgreCompositor(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    engine_ptr: jlong,
    script: JString<'_>,
) -> jint {
    if engine_ptr == 0 || script.is_null() {
        return -1;
    }
    let Ok(java_str) = env.get_string(&script) else {
        return -2;
    };
    let Ok(cstr) = CString::new(java_str.to_string_lossy().as_ref()) else {
        return -2;
    };
    // SAFETY: Validated pointer and null-terminated UTF-8 CString.
    unsafe {
        ogre_mobile_load_ogre_compositor(engine_ptr as *mut MobileEngineHandle, cstr.as_ptr())
            as jint
    }
}

#[no_mangle]
pub unsafe extern "system" fn Java_org_ogrewm_mobile_OgreSurfaceView_nativeLoadOgreParticle(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    engine_ptr: jlong,
    script: JString<'_>,
    x: jfloat,
    y: jfloat,
    z: jfloat,
    material_id: jint,
) -> jint {
    if engine_ptr == 0 || script.is_null() {
        return -1;
    }
    let Ok(java_str) = env.get_string(&script) else {
        return -2;
    };
    let Ok(cstr) = CString::new(java_str.to_string_lossy().as_ref()) else {
        return -2;
    };
    // SAFETY: Validated pointer and null-terminated UTF-8 CString.
    unsafe {
        ogre_mobile_load_ogre_particle(
            engine_ptr as *mut MobileEngineHandle,
            cstr.as_ptr(),
            x,
            y,
            z,
            material_id.max(0) as u32,
        ) as jint
    }
}

#[no_mangle]
pub unsafe extern "system" fn Java_org_ogrewm_mobile_OgreSurfaceView_nativeGcGpuResources(
    _env: JNIEnv<'_>,
    _class: JClass<'_>,
    engine_ptr: jlong,
) -> jint {
    if engine_ptr == 0 {
        return 0;
    }
    // SAFETY: Validated non-zero pointer from `nativeCreate`.
    unsafe { ogre_mobile_gc_gpu_resources(engine_ptr as *mut MobileEngineHandle) as jint }
}

#[no_mangle]
pub unsafe extern "system" fn Java_org_ogrewm_mobile_OgreSurfaceView_nativeSetCompositorV2(
    _env: JNIEnv<'_>,
    _class: JClass<'_>,
    engine_ptr: jlong,
    skybox_enabled: jint,
    skybox_roughness: jfloat,
    msaa_samples: jint,
) {
    if engine_ptr == 0 {
        return;
    }
    // SAFETY: Validated non-zero pointer from `nativeCreate`.
    unsafe {
        ogre_mobile_set_compositor_v2(
            engine_ptr as *mut MobileEngineHandle,
            skybox_enabled != 0,
            skybox_roughness,
            msaa_samples.max(1) as u32,
        );
    }
}

#[no_mangle]
pub unsafe extern "system" fn Java_org_ogrewm_mobile_OgreSurfaceView_nativeSetGpuProfiling(
    _env: JNIEnv<'_>,
    _class: JClass<'_>,
    engine_ptr: jlong,
    enabled: jint,
) -> jint {
    if engine_ptr == 0 {
        return 0;
    }
    // SAFETY: Validated non-zero pointer from `nativeCreate`.
    unsafe {
        i32::from(ogre_mobile_set_gpu_profiling(
            engine_ptr as *mut MobileEngineHandle,
            enabled != 0,
        ))
    }
}

#[no_mangle]
pub unsafe extern "system" fn Java_org_ogrewm_mobile_OgreSurfaceView_nativeGetGpuTimings(
    env: JNIEnv<'_>,
    _class: JClass<'_>,
    engine_ptr: jlong,
) -> jni::sys::jdoubleArray {
    let mut timings = [0.0f64; 5];
    let ok = if engine_ptr != 0 {
        // SAFETY: Validated non-zero pointer and stack-allocated 5-element buffer.
        unsafe {
            ogre_mobile_get_gpu_timings(engine_ptr as *mut MobileEngineHandle, timings.as_mut_ptr())
        }
    } else {
        false
    };
    let len = if ok { 5 } else { 0 };
    let Ok(arr) = env.new_double_array(len) else {
        return std::ptr::null_mut();
    };
    if ok {
        let _ = env.set_double_array_region(&arr, 0, &timings);
    }
    arr.into_raw()
}

#[no_mangle]
pub unsafe extern "system" fn Java_org_ogrewm_mobile_OgreSurfaceView_nativeResidentAssetBytes(
    _env: JNIEnv<'_>,
    _class: JClass<'_>,
    engine_ptr: jlong,
) -> jlong {
    if engine_ptr == 0 {
        return 0;
    }
    // SAFETY: Validated non-zero pointer from `nativeCreate`.
    unsafe { ogre_mobile_resident_asset_bytes(engine_ptr as *const MobileEngineHandle) as jlong }
}

#[no_mangle]
pub unsafe extern "system" fn Java_org_ogrewm_mobile_OgreSurfaceView_nativeDestroy(
    _env: JNIEnv<'_>,
    _class: JClass<'_>,
    engine_ptr: jlong,
) {
    if engine_ptr != 0 {
        let handle = engine_ptr as *mut MobileEngineHandle;
        // SAFETY: Drop wgpu surface first, release ANativeWindow*, then free engine box.
        unsafe {
            ogre_mobile_detach_surface(handle);
            (*handle).clear_android_window();
            ogre_mobile_destroy(handle);
        }
    }
}
