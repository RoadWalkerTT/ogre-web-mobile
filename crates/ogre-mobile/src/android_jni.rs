#![cfg(target_os = "android")]

use crate::{
    ogre_mobile_attach_surface, ogre_mobile_create, ogre_mobile_destroy,
    ogre_mobile_detach_surface, ogre_mobile_orbit_camera, ogre_mobile_pause,
    ogre_mobile_render_frame, ogre_mobile_resize, ogre_mobile_resume, ogre_mobile_set_dpr_cap,
    MobileEngineHandle,
};
use jni::objects::{JClass, JObject};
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
