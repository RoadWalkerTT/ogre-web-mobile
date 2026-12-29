//! Native mobile FFI bridge for iOS (Metal via SwiftPM) and Android (Vulkan/GLES via JNI).
//!
//! # Threading & Ownership Contract
//!
//! [`MobileEngineHandle`] is **not** internally synchronized for concurrent C ABI mutation.
//! Every host wrapper (including Android `OgreSurfaceView` via `nativeLock` and iOS
//! `OgreMobileEngine` via `NSLock`) MUST serialize all C ABI calls for a given handle and MUST
//! guarantee that [`ogre_mobile_destroy`] never runs concurrently with any other FFI call and that
//! the pointer is never dereferenced after destruction.

#[cfg(target_os = "android")]
mod android_jni;

use ogre_assets::{
    load_gltf_from_slice_with_budget, parse_ogre_compositor_script, parse_ogre_material_script,
    parse_ogre_particle_script, AnimationPlayer, MeshData, ParticleSystem, PbrMaterial, Skeleton,
    SkinAnimationTable, TextureData, TextureFormat,
};
use ogre_core::{Aabb, EulerRot, Light, MaterialId, MeshId, NodeHandle, Quat, SceneManager, Vec3};
#[cfg(any(target_os = "ios", target_os = "android"))]
use ogre_render::{BackendPreference, RenderConfig};
use ogre_render::{
    CompositorConfig, DebugDrawFlags, EnvironmentPreset, FrameRenderStats, PbrRenderer, RenderQueue,
};
use std::ffi::{c_char, c_void, CStr};

/// Strict surface lifecycle state machine preventing Metal background commits and
/// Android ANativeWindow use-after-destroy crashes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub enum SurfaceLifecycleState {
    Detached = 0,
    Attached = 1,
    Paused = 2,
}

/// Default engine-wide cumulative resident asset byte budget on mobile (256 MiB).
const DEFAULT_MOBILE_RESIDENT_BUDGET_BYTES: usize = 256 * 1024 * 1024;
/// Engine-wide maximum live scene nodes allowed on mobile across repeated imports.
const MAX_MOBILE_LIVE_NODES: usize = 65_536;
/// Engine-wide maximum live skeletons allowed on mobile across repeated imports.
const MAX_MOBILE_LIVE_SKELETONS: usize = 256;

/// Opaque engine handle owned by iOS (Swift) or Android (Kotlin / JNI).
pub struct MobileEngineHandle {
    scene: SceneManager,
    meshes: Vec<MeshData>,
    materials: Vec<PbrMaterial>,
    textures: Vec<TextureData>,
    pending_embedded_images: Vec<(u32, String, bool, Vec<u8>)>,
    resident_asset_bytes: usize,
    max_resident_asset_bytes: usize,
    queue: RenderQueue,
    renderer: Option<PbrRenderer>,
    lifecycle: SurfaceLifecycleState,
    compositor: CompositorConfig,
    debug_flags: DebugDrawFlags,
    gpu_profiling_enabled: bool,
    particles: Vec<(ParticleSystem, u32)>,
    last_stats: FrameRenderStats,
    dpr_cap: f32,
    orbit_yaw: f32,
    orbit_pitch: f32,
    orbit_distance: f32,
    demo_pivot: Option<NodeHandle>,
    demo_satellite: Option<NodeHandle>,
    skeletons: Vec<(Skeleton, SkinAnimationTable, AnimationPlayer)>,
    frame_counter: u64,
    width: u32,
    height: u32,
    #[cfg(target_os = "android")]
    android_window: *mut c_void,
}

impl MobileEngineHandle {
    fn new(width: u32, height: u32) -> Self {
        let w = width.max(1);
        let h = height.max(1);
        let mut scene = SceneManager::new("MobileScene");
        scene.create_camera("MobileCamera", (w as f32) / (h as f32));
        scene.create_light(Light::directional(
            "MobileSun",
            Vec3::new(-0.5, -1.0, -0.4),
            Vec3::new(1.0, 0.96, 0.9),
            2.2,
        ));

        let root = scene.root_scene_node();
        if let Ok(floor) = scene.create_scene_node(root, "ShadowFloor") {
            let _ = scene
                .nodes_mut()
                .set_position(floor, Vec3::new(0.0, -1.5, 0.0));
            let _ = scene
                .nodes_mut()
                .set_scale(floor, Vec3::new(10.0, 0.2, 10.0));
            let e = scene.create_entity("FloorEntity", MeshId(0), MaterialId(2));
            let _ = scene.set_entity_cast_shadows(e, false);
            let _ = scene.attach_entity_to_node(e, floor);
        }

        let demo_pivot = scene.create_scene_node(root, "DemoPivotNode").ok();
        let mut demo_satellite = None;
        if let Some(pivot) = demo_pivot {
            if let Ok(hero) = scene.create_scene_node(pivot, "HeroCubeNode") {
                let _ = scene
                    .nodes_mut()
                    .set_position(hero, Vec3::new(0.0, 0.2, 0.0));
                let _ = scene.nodes_mut().set_scale(hero, Vec3::splat(1.35));
                let entity = scene.create_entity("HeroCube", MeshId(0), MaterialId(0));
                let _ = scene.attach_entity_to_node(entity, hero);
            }
            if let Ok(sat) = scene.create_scene_node(pivot, "SatelliteCubeNode") {
                let _ = scene
                    .nodes_mut()
                    .set_position(sat, Vec3::new(1.85, 0.45, 0.0));
                let _ = scene.nodes_mut().set_scale(sat, Vec3::splat(0.55));
                let entity = scene.create_entity("SatelliteCube", MeshId(0), MaterialId(1));
                let _ = scene.attach_entity_to_node(entity, sat);
                demo_satellite = Some(sat);
            }
        }

        if let Ok(beam_node) = scene.create_scene_node(root, "SkinnedBeamNode") {
            let _ = scene
                .nodes_mut()
                .set_position(beam_node, Vec3::new(-1.65, -1.4, -0.35));
            let beam_bounds = Aabb::new(Vec3::new(-0.9, 0.0, -0.5), Vec3::new(0.9, 2.5, 0.5));
            let e = scene.create_entity_with_bounds(
                "SkinnedBeam",
                MeshId(1),
                MaterialId(3),
                beam_bounds,
            );
            let _ = scene.set_entity_skin(e, Some(1));
            let _ = scene.attach_entity_to_node(e, beam_node);
        }

        let meshes = vec![
            MeshData::unit_cube("MobileUnitCube"),
            MeshData::skinned_beam("MobileSkinnedBeam", 10),
        ];
        let (skeleton, animations) = Skeleton::procedural_wave_rig();
        let anim_player = AnimationPlayer::default();
        let textures = vec![
            TextureData::procedural_checkerboard(
                "MobileChecker",
                128,
                8,
                [235, 240, 248, 255],
                [160, 178, 205, 255],
            ),
            TextureData::procedural_panel_normal("MobilePanelNormal", 128),
        ];
        let cobalt_mat = PbrMaterial {
            name: "MobileCobalt".to_string(),
            base_color: [0.22, 0.56, 0.94, 1.0],
            metallic: 0.28,
            roughness: 0.28,
            base_color_texture: Some(0),
            normal_texture: Some(1),
            ..PbrMaterial::default()
        };
        let copper_mat = PbrMaterial {
            name: "MobileCopper".to_string(),
            base_color: [0.92, 0.48, 0.24, 1.0],
            metallic: 0.55,
            roughness: 0.25,
            normal_texture: Some(1),
            ..PbrMaterial::default()
        };
        let floor_mat = PbrMaterial {
            name: "MobileSlateFloor".to_string(),
            base_color: [0.24, 0.28, 0.36, 1.0],
            metallic: 0.05,
            roughness: 0.72,
            ..PbrMaterial::default()
        };
        let skin_mat = PbrMaterial {
            name: "MobileSkinnedTeal".to_string(),
            base_color: [0.16, 0.84, 0.72, 1.0],
            metallic: 0.35,
            roughness: 0.26,
            normal_texture: Some(1),
            ..PbrMaterial::default()
        };
        let materials = vec![cobalt_mat, copper_mat, floor_mat, skin_mat];

        let mut engine = Self {
            scene,
            meshes,
            materials,
            textures,
            pending_embedded_images: Vec::new(),
            resident_asset_bytes: 0,
            max_resident_asset_bytes: DEFAULT_MOBILE_RESIDENT_BUDGET_BYTES,
            queue: RenderQueue::new(),
            renderer: None,
            lifecycle: SurfaceLifecycleState::Detached,
            compositor: CompositorConfig::default(),
            debug_flags: DebugDrawFlags::default(),
            gpu_profiling_enabled: false,
            particles: Vec::new(),
            last_stats: FrameRenderStats::default(),
            dpr_cap: 2.0,
            orbit_yaw: 0.55,
            orbit_pitch: 0.42,
            orbit_distance: 6.0,
            demo_pivot,
            demo_satellite,
            skeletons: vec![(
                skeleton,
                SkinAnimationTable::from_dense(animations),
                anim_player,
            )],
            frame_counter: 0,
            width: w,
            height: h,
            #[cfg(target_os = "android")]
            android_window: std::ptr::null_mut(),
        };
        engine.apply_orbit_camera();
        engine
    }

    #[cfg(target_os = "android")]
    pub(crate) unsafe fn replace_android_window(&mut self, window_ptr: *mut c_void) {
        // SAFETY: Releases any prior retained ANativeWindow* before replacing.
        unsafe {
            self.clear_android_window();
        }
        self.android_window = window_ptr;
    }

    #[cfg(target_os = "android")]
    pub(crate) unsafe fn clear_android_window(&mut self) {
        if !self.android_window.is_null() {
            let ptr = self.android_window;
            self.android_window = std::ptr::null_mut();
            // SAFETY: Releases the ANativeWindow* acquired via `ANativeWindow_fromSurface`.
            unsafe {
                android_jni::release_android_window(ptr);
            }
        }
    }

    fn apply_orbit_camera(&mut self) {
        let pitch = self.orbit_pitch.clamp(-1.45, 1.45);
        let dist = self.orbit_distance.clamp(1.2, 50.0);
        let x = dist * pitch.cos() * self.orbit_yaw.sin();
        let y = dist * pitch.sin();
        let z = dist * pitch.cos() * self.orbit_yaw.cos();
        if let Some(cam) = self.scene.active_camera_mut() {
            cam.position = Vec3::new(x, y, z);
            cam.target = Vec3::ZERO;
        }
    }

    fn effective_dimensions(&self, logical_w: u32, logical_h: u32, dpr: f32) -> (u32, u32) {
        let safe_dpr = if dpr.is_finite() { dpr } else { 1.0 };
        let clamped_dpr = safe_dpr.clamp(1.0, self.dpr_cap);
        let pw = ((logical_w.max(1) as f32) * clamped_dpr).round() as u32;
        let ph = ((logical_h.max(1) as f32) * clamped_dpr).round() as u32;
        (pw.max(1), ph.max(1))
    }

    /// Initializes a native `wgpu::Surface` from a raw platform window handle on iOS or Android.
    ///
    /// On Android, an `ANativeWindow` can only be connected to one graphics API at a time
    /// (`VK_ERROR_NATIVE_WINDOW_IN_USE_KHR` occurs if Vulkan and EGL initialize simultaneously).
    /// We therefore probe single-backend instances sequentially: Vulkan first, then GLES fallback.
    #[cfg(any(target_os = "ios", target_os = "android"))]
    unsafe fn attach_native_wgpu_surface(
        &mut self,
        native_handle: *mut c_void,
        width: u32,
        height: u32,
    ) -> Result<(), String> {
        use raw_window_handle::{RawDisplayHandle, RawWindowHandle};
        use std::ptr::NonNull;

        let non_null =
            NonNull::new(native_handle).ok_or_else(|| "null native handle".to_string())?;

        #[cfg(target_os = "ios")]
        let (raw_window_handle, raw_display_handle, preferences) = {
            let handle = raw_window_handle::UiKitWindowHandle::new(non_null);
            (
                RawWindowHandle::UiKit(handle),
                RawDisplayHandle::UiKit(raw_window_handle::UiKitDisplayHandle::new()),
                vec![BackendPreference::MetalOnly],
            )
        };

        #[cfg(target_os = "android")]
        let (raw_window_handle, raw_display_handle, preferences) = {
            let handle = raw_window_handle::AndroidNdkWindowHandle::new(non_null);
            (
                RawWindowHandle::AndroidNdk(handle),
                RawDisplayHandle::Android(raw_window_handle::AndroidDisplayHandle::new()),
                vec![
                    BackendPreference::VulkanOnly,
                    BackendPreference::WebGl2Fallback,
                ],
            )
        };

        let mut last_error = String::from("no compatible graphics backend initialized");

        for preference in preferences {
            let attempt = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let config = RenderConfig {
                    width: width.max(1),
                    height: height.max(1),
                    preference,
                    ..RenderConfig::default()
                };

                let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor {
                    backends: preference.to_wgpu_backends(),
                    ..Default::default()
                });

                // SAFETY: Caller guarantees `native_handle` points to a live UIView (iOS) or
                // ANativeWindow (Android) that remains valid until `ogre_mobile_detach_surface`.
                let surface = unsafe {
                    instance.create_surface_unsafe(wgpu::SurfaceTargetUnsafe::RawHandle {
                        raw_display_handle,
                        raw_window_handle,
                    })
                }
                .map_err(|err| err.to_string())?;

                pollster::block_on(PbrRenderer::from_surface(instance, surface, &config))
                    .map_err(|err| err.to_string())
            }));

            match attempt {
                Ok(Ok(mut renderer)) => {
                    #[cfg(target_os = "android")]
                    android_jni::android_log(
                        4,
                        &format!(
                            "PbrRenderer initialized on backend: {:?} ({width}x{height})",
                            renderer.backend()
                        ),
                    );
                    renderer.set_compositor(self.compositor);
                    renderer.set_debug_flags(self.debug_flags);
                    if self.gpu_profiling_enabled {
                        let _ = renderer.profile(true);
                    }
                    self.renderer = Some(renderer);
                    return Ok(());
                }
                Ok(Err(err)) => {
                    #[cfg(target_os = "android")]
                    android_jni::android_log(
                        4,
                        &format!("Backend {:?} unavailable ({err}), trying next", preference),
                    );
                    last_error = err;
                }
                Err(_) => {
                    #[cfg(target_os = "android")]
                    android_jni::android_log(
                        4,
                        &format!("Backend {:?} panicked during init, trying next", preference),
                    );
                    last_error = format!("backend {:?} panicked during initialization", preference);
                }
            }
        }

        Err(last_error)
    }

    pub fn render_step(&mut self) -> u32 {
        if self.lifecycle != SurfaceLifecycleState::Attached {
            return 0;
        }
        self.frame_counter = self.frame_counter.wrapping_add(1);
        let t = (self.frame_counter as f32) * 0.016;
        if let Some(pivot) = self.demo_pivot {
            let _ = self
                .scene
                .nodes_mut()
                .set_rotation(pivot, Quat::from_euler(EulerRot::YXZ, t * 0.7, 0.2, 0.0));
        }
        if let Some(sat) = self.demo_satellite {
            let _ = self
                .scene
                .nodes_mut()
                .set_rotation(sat, Quat::from_euler(EulerRot::YXZ, t * 1.4, t * 1.1, 0.0));
        }
        let mut evaluated_palettes: Vec<Vec<ogre_core::Mat4>> =
            Vec::with_capacity(self.skeletons.len());
        for (skel, clips, player) in &mut self.skeletons {
            player.advance_sparse(0.016, clips);
            evaluated_palettes.push(player.evaluate_skin_matrices_sparse(skel, clips));
        }

        self.scene.update_scene_graph();
        self.queue.extract_visible_from_scene(&mut self.scene);

        for (ps, mat_id) in &mut self.particles {
            ps.step(0.016);
            let mats = ps.collect_instance_matrices();
            self.queue
                .push_extra_instances(MeshId(0), MaterialId(*mat_id), &mats);
        }

        if let Some(renderer) = &mut self.renderer {
            for (slot_idx, mats) in evaluated_palettes.iter().enumerate() {
                renderer.update_skin_palette((slot_idx as u32) + 1, mats);
            }
            if let Ok(stats) = renderer.render_instanced(
                &self.scene,
                self.queue.instances(),
                self.queue.batches(),
                &self.meshes,
                &self.materials,
                &self.textures,
            ) {
                self.last_stats = stats;
                return stats.draw_calls;
            }
            return 0;
        }

        self.last_stats = FrameRenderStats {
            draw_calls: self.queue.batches().len() as u32,
            instance_count: self.queue.instances().len() as u32,
            culled_entities: self.scene.last_culling_stats().culled_entities as u32,
            debug_line_count: 0,
        };
        self.last_stats.draw_calls
    }
}

impl Drop for MobileEngineHandle {
    fn drop(&mut self) {
        // Ensure wgpu surface is dropped BEFORE releasing any retained Android ANativeWindow*.
        self.renderer = None;
        #[cfg(target_os = "android")]
        // SAFETY: `self.renderer` has been dropped, so no GPU surface holds `android_window`.
        unsafe {
            self.clear_android_window();
        }
    }
}

/// Allocates a new mobile engine instance and returns an opaque pointer.
#[no_mangle]
pub extern "C" fn ogre_mobile_create(width: u32, height: u32) -> *mut MobileEngineHandle {
    Box::into_raw(Box::new(MobileEngineHandle::new(width, height)))
}

/// Attaches a platform native surface (`UIView*` hosting `CAMetalLayer` on iOS or `ANativeWindow*` on Android).
///
/// # Safety
/// - `engine` must be a valid non-null pointer created by [`ogre_mobile_create`].
/// - `native_surface` must remain valid until [`ogre_mobile_detach_surface`] or [`ogre_mobile_destroy`].
#[no_mangle]
pub unsafe extern "C" fn ogre_mobile_attach_surface(
    engine: *mut MobileEngineHandle,
    native_surface: *mut c_void,
    width: u32,
    height: u32,
) -> i32 {
    if engine.is_null() || native_surface.is_null() {
        return -1;
    }
    // SAFETY: Caller guarantees `engine` is a valid live pointer from `ogre_mobile_create`.
    let handle = unsafe { &mut *engine };
    let w = width.max(1);
    let h = height.max(1);
    handle.width = w;
    handle.height = h;
    handle
        .scene
        .update_active_camera_aspect((w as f32) / (h as f32));

    #[cfg(any(target_os = "ios", target_os = "android"))]
    {
        let attach_res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            // SAFETY: Forwarded from FFI contract above.
            unsafe { handle.attach_native_wgpu_surface(native_surface, w, h) }
        }));
        match attach_res {
            Ok(Ok(())) => {}
            Ok(Err(_msg)) => {
                #[cfg(target_os = "android")]
                android_jni::android_log(6, &format!("attach_native_wgpu_surface error: {_msg}"));
                handle.lifecycle = SurfaceLifecycleState::Detached;
                return -2;
            }
            Err(_) => {
                #[cfg(target_os = "android")]
                android_jni::android_log(6, "attach_native_wgpu_surface panicked inside Rust");
                handle.lifecycle = SurfaceLifecycleState::Detached;
                return -3;
            }
        }
    }

    handle.lifecycle = SurfaceLifecycleState::Attached;
    0
}

/// Transitions the engine into `Paused` state (blocks all GPU submissions during backgrounding).
///
/// # Safety
/// - `engine` must be null or a valid pointer from [`ogre_mobile_create`].
#[no_mangle]
pub unsafe extern "C" fn ogre_mobile_pause(engine: *mut MobileEngineHandle) {
    if engine.is_null() {
        return;
    }
    // SAFETY: Validated non-null pointer owned by caller.
    let handle = unsafe { &mut *engine };
    if handle.lifecycle == SurfaceLifecycleState::Attached {
        handle.lifecycle = SurfaceLifecycleState::Paused;
    }
}

/// Resumes rendering after [`ogre_mobile_pause`] when the surface is still attached.
///
/// # Safety
/// - `engine` must be null or a valid pointer from [`ogre_mobile_create`].
#[no_mangle]
pub unsafe extern "C" fn ogre_mobile_resume(engine: *mut MobileEngineHandle) {
    if engine.is_null() {
        return;
    }
    // SAFETY: Validated non-null pointer owned by caller.
    let handle = unsafe { &mut *engine };
    if handle.lifecycle == SurfaceLifecycleState::Paused {
        handle.lifecycle = SurfaceLifecycleState::Attached;
    }
}

/// Detaches and drops the native GPU surface (required on Android `surfaceDestroyed`).
///
/// # Safety
/// - `engine` must be null or a valid pointer from [`ogre_mobile_create`].
#[no_mangle]
pub unsafe extern "C" fn ogre_mobile_detach_surface(engine: *mut MobileEngineHandle) {
    if engine.is_null() {
        return;
    }
    // SAFETY: Validated non-null pointer owned by caller.
    let handle = unsafe { &mut *engine };
    handle.renderer = None;
    handle.lifecycle = SurfaceLifecycleState::Detached;
}

/// Queries the current [`SurfaceLifecycleState`] (`0 = Detached`, `1 = Attached`, `2 = Paused`).
///
/// # Safety
/// - `engine` must be null or a valid pointer from [`ogre_mobile_create`].
#[no_mangle]
pub unsafe extern "C" fn ogre_mobile_lifecycle_state(engine: *const MobileEngineHandle) -> u32 {
    if engine.is_null() {
        return SurfaceLifecycleState::Detached as u32;
    }
    // SAFETY: Validated non-null pointer owned by caller.
    let handle = unsafe { &*engine };
    handle.lifecycle as u32
}

/// Updates logical viewport dimensions with DPR capping for thermal/battery protection.
///
/// # Safety
/// - `engine` must be null or a valid pointer from [`ogre_mobile_create`].
#[no_mangle]
pub unsafe extern "C" fn ogre_mobile_resize(
    engine: *mut MobileEngineHandle,
    logical_width: u32,
    logical_height: u32,
    dpr: f32,
) {
    if engine.is_null() {
        return;
    }
    // SAFETY: Validated non-null pointer owned by caller.
    let handle = unsafe { &mut *engine };
    let (w, h) = handle.effective_dimensions(logical_width, logical_height, dpr);
    handle.width = w;
    handle.height = h;
    handle
        .scene
        .update_active_camera_aspect((w as f32) / (h as f32));
    if let Some(renderer) = &mut handle.renderer {
        renderer.resize(w, h);
    }
}

/// Sets the maximum DPR cap (default `2.0`) to prevent mobile GPU thermal throttling.
///
/// # Safety
/// - `engine` must be null or a valid pointer from [`ogre_mobile_create`].
#[no_mangle]
pub unsafe extern "C" fn ogre_mobile_set_dpr_cap(engine: *mut MobileEngineHandle, dpr_cap: f32) {
    if engine.is_null() {
        return;
    }
    // SAFETY: Validated non-null pointer owned by caller.
    let handle = unsafe { &mut *engine };
    if dpr_cap.is_finite() {
        handle.dpr_cap = dpr_cap.clamp(1.0, 3.0);
    }
}

/// Applies touch gesture orbit deltas (`delta_yaw`, `delta_pitch`, `zoom_scale`).
///
/// # Safety
/// - `engine` must be null or a valid pointer from [`ogre_mobile_create`].
#[no_mangle]
pub unsafe extern "C" fn ogre_mobile_orbit_camera(
    engine: *mut MobileEngineHandle,
    delta_yaw: f32,
    delta_pitch: f32,
    zoom_delta: f32,
) {
    if engine.is_null() {
        return;
    }
    // SAFETY: Validated non-null pointer owned by caller.
    let handle = unsafe { &mut *engine };
    if !delta_yaw.is_finite() || !delta_pitch.is_finite() || !zoom_delta.is_finite() {
        return;
    }
    handle.orbit_yaw += delta_yaw;
    handle.orbit_pitch = (handle.orbit_pitch + delta_pitch).clamp(-1.45, 1.45);
    handle.orbit_distance = (handle.orbit_distance + zoom_delta).clamp(1.2, 50.0);
    handle.apply_orbit_camera();
}

/// Creates a child scene node and returns its 64-bit generational handle (`0` on error).
///
/// # Safety
/// - `engine` must be a valid pointer from [`ogre_mobile_create`].
/// - `name_utf8` must be a valid null-terminated UTF-8 C string.
#[no_mangle]
pub unsafe extern "C" fn ogre_mobile_create_node(
    engine: *mut MobileEngineHandle,
    parent_raw: u64,
    name_utf8: *const c_char,
) -> u64 {
    if engine.is_null() || name_utf8.is_null() {
        return 0;
    }
    // SAFETY: Validated pointers per FFI contract.
    let handle = unsafe { &mut *engine };
    let Ok(name) = unsafe { CStr::from_ptr(name_utf8) }.to_str() else {
        return 0;
    };
    let parent = NodeHandle::from_u64(parent_raw);
    handle
        .scene
        .create_scene_node(parent, name)
        .map(NodeHandle::to_u64)
        .unwrap_or(0)
}

/// Sets rotation of a scene node using Euler angles (radians).
///
/// # Safety
/// - `engine` must be a valid pointer from [`ogre_mobile_create`].
#[no_mangle]
pub unsafe extern "C" fn ogre_mobile_set_node_rotation(
    engine: *mut MobileEngineHandle,
    node_raw: u64,
    pitch_rad: f32,
    yaw_rad: f32,
    roll_rad: f32,
) -> i32 {
    if engine.is_null() {
        return -1;
    }
    // SAFETY: Validated non-null pointer.
    let handle = unsafe { &mut *engine };
    let quat = Quat::from_euler(EulerRot::YXZ, yaw_rad, pitch_rad, roll_rad);
    if handle
        .scene
        .nodes_mut()
        .set_rotation(NodeHandle::from_u64(node_raw), quat)
        .is_ok()
    {
        0
    } else {
        -1
    }
}

/// Parses an OGRE `.material` UTF-8 script and appends its PBR materials.
///
/// # Safety
/// - `engine` must be a valid pointer and `script_utf8` a valid null-terminated UTF-8 string.
#[no_mangle]
pub unsafe extern "C" fn ogre_mobile_load_ogre_material(
    engine: *mut MobileEngineHandle,
    script_utf8: *const c_char,
) -> i32 {
    if engine.is_null() || script_utf8.is_null() {
        return -1;
    }
    // SAFETY: Validated pointers per FFI contract.
    let handle = unsafe { &mut *engine };
    let Ok(script) = unsafe { CStr::from_ptr(script_utf8) }.to_str() else {
        return -1;
    };
    match parse_ogre_material_script(script) {
        Ok(mats) => {
            let count = mats.len() as i32;
            handle.materials.extend(mats);
            count
        }
        Err(_) => -2,
    }
}

/// Decodes a binary `.glb` buffer and adds its meshes/materials into the mobile scene.
///
/// # Safety
/// - `engine` must be valid, and `data` must point to `len` readable bytes.
#[no_mangle]
pub unsafe extern "C" fn ogre_mobile_load_gltf(
    engine: *mut MobileEngineHandle,
    data: *const u8,
    len: usize,
) -> i32 {
    if engine.is_null() || data.is_null() || len == 0 {
        return -1;
    }
    // SAFETY: Caller guarantees `data` is valid for `len` bytes.
    let handle = unsafe { &mut *engine };
    let bytes = unsafe { std::slice::from_raw_parts(data, len) };
    let remaining_budget = handle
        .max_resident_asset_bytes
        .saturating_sub(handle.resident_asset_bytes);
    match load_gltf_from_slice_with_budget(bytes, remaining_budget) {
        Ok(mut asset) => {
            let live_nodes = handle.scene.nodes().active_node_count();
            if live_nodes
                .checked_add(asset.nodes.len())
                .is_none_or(|n| n > MAX_MOBILE_LIVE_NODES)
            {
                return -2;
            }
            if handle
                .skeletons
                .len()
                .checked_add(asset.skeletons.len())
                .is_none_or(|s| s > MAX_MOBILE_LIVE_SKELETONS)
            {
                return -2;
            }
            let Some(next_resident) = handle
                .resident_asset_bytes
                .checked_add(asset.estimated_decoded_bytes)
            else {
                return -2;
            };
            if next_resident > handle.max_resident_asset_bytes {
                return -2;
            }
            handle.resident_asset_bytes = next_resident;

            let mesh_base = handle.meshes.len() as u32;
            let mat_base = handle.materials.len() as u32;
            let tex_base = handle.textures.len() as u32;
            let count = asset.meshes.len() as i32;

            // Reserve 1x1 placeholder texture slots for embedded glTF images so platform
            // decoders (UIImage / BitmapFactory) can hydrate them via `ogre_mobile_replace_texture_rgba`.
            for (img_idx, img) in asset.images.into_iter().enumerate() {
                let tex_id = tex_base + img_idx as u32;
                handle.textures.push(TextureData {
                    name: img.name,
                    width: 1,
                    height: 1,
                    format: if img.srgb {
                        TextureFormat::Rgba8UnormSrgb
                    } else {
                        TextureFormat::Rgba8Unorm
                    },
                    bytes: vec![255, 255, 255, 255],
                });
                if !img.bytes.is_empty() {
                    handle.pending_embedded_images.push((
                        tex_id,
                        img.mime_type,
                        img.srgb,
                        img.bytes,
                    ));
                }
            }

            if tex_base > 0 {
                for mat in &mut asset.materials {
                    if let Some(t) = mat.base_color_texture.as_mut() {
                        *t += tex_base;
                    }
                    if let Some(t) = mat.normal_texture.as_mut() {
                        *t += tex_base;
                    }
                    if let Some(t) = mat.metallic_roughness_texture.as_mut() {
                        *t += tex_base;
                    }
                    if let Some(t) = mat.occlusion_texture.as_mut() {
                        *t += tex_base;
                    }
                    if let Some(t) = mat.emissive_texture.as_mut() {
                        *t += tex_base;
                    }
                }
            }

            // Match the Web importer and reuse local rest bounds across instances.
            let mesh_bounds: Vec<_> = asset
                .meshes
                .iter()
                .map(|mesh| Aabb::from_positions(mesh.vertices.iter().map(|v| v.position)))
                .collect();
            handle.meshes.extend(asset.meshes);
            handle.materials.extend(asset.materials);
            // Append each loaded skeleton into its own dynamic GPU skin slot (`1..N`) with its
            // isolated animation clips, without clobbering previously registered characters.
            let skin_slot_base = (handle.skeletons.len() as u32) + 1;
            let loaded_skin_count = asset.skeletons.len();
            for (skel, clips) in asset.skeletons.into_iter().zip(asset.skin_animations) {
                let mut player = AnimationPlayer::default();
                if !clips.is_empty() {
                    player.play(0, true);
                }
                handle.skeletons.push((skel, clips, player));
            }

            let root = handle.scene.root_scene_node();
            let mut node_handles: Vec<NodeHandle> = Vec::with_capacity(asset.nodes.len());
            for (idx, node_def) in asset.nodes.iter().enumerate() {
                let parent = match node_def.parent {
                    Some(pi) if pi < idx => node_handles[pi],
                    Some(_) => return -2,
                    None => root,
                };
                let Ok(h) = handle
                    .scene
                    .create_scene_node(parent, node_def.name.clone())
                else {
                    return -2;
                };
                let _ = handle
                    .scene
                    .nodes_mut()
                    .set_position(h, Vec3::from_array(node_def.translation));
                let _ = handle
                    .scene
                    .nodes_mut()
                    .set_rotation(h, Quat::from_array(node_def.rotation));
                let _ = handle
                    .scene
                    .nodes_mut()
                    .set_scale(h, Vec3::from_array(node_def.scale));
                for (m_idx, mat_idx) in node_def
                    .mesh_indices
                    .iter()
                    .zip(node_def.material_indices.iter())
                {
                    let e = handle.scene.create_entity_with_bounds(
                        format!("{}_Ent_{m_idx}", node_def.name),
                        MeshId(mesh_base + *m_idx as u32),
                        MaterialId(mat_base + *mat_idx as u32),
                        mesh_bounds[*m_idx],
                    );
                    if let Some(s_idx) = node_def.skin_index {
                        if s_idx < loaded_skin_count {
                            let _ = handle
                                .scene
                                .set_entity_skin(e, Some(skin_slot_base + s_idx as u32));
                        }
                    }
                    let _ = handle.scene.attach_entity_to_node(e, h);
                }
                node_handles.push(h);
            }
            count
        }
        Err(_) => -2,
    }
}

/// Switches the Split-Sum HDRI environment preset (`0 = Studio`, `1 = Sunset`, `2 = Night`).
///
/// # Safety
/// - `engine` must be null or a valid pointer from [`ogre_mobile_create`].
#[no_mangle]
pub unsafe extern "C" fn ogre_mobile_set_environment(engine: *mut MobileEngineHandle, preset: u32) {
    if engine.is_null() {
        return;
    }
    // SAFETY: Validated non-null pointer owned by caller.
    let handle = unsafe { &mut *engine };
    handle.compositor.environment = match preset {
        1 => EnvironmentPreset::Sunset,
        2 => EnvironmentPreset::Night,
        _ => EnvironmentPreset::Studio,
    };
    if let Some(renderer) = &mut handle.renderer {
        renderer.set_compositor(handle.compositor);
    }
}

/// Uploads a custom Radiance `.hdr` environment map into the mobile Split-Sum IBL pipeline.
///
/// # Safety
/// - `engine` must be valid, and `data` must point to `len` readable bytes.
#[no_mangle]
pub unsafe extern "C" fn ogre_mobile_load_hdr_environment(
    engine: *mut MobileEngineHandle,
    data: *const u8,
    len: usize,
) -> i32 {
    if engine.is_null() || data.is_null() || len == 0 {
        return -1;
    }
    // SAFETY: Caller guarantees `data` is valid for `len` bytes.
    let handle = unsafe { &mut *engine };
    let bytes = unsafe { std::slice::from_raw_parts(data, len) };
    if let Some(renderer) = &mut handle.renderer {
        if renderer.load_hdr_environment(bytes).is_ok() {
            0
        } else {
            -2
        }
    } else if ogre_render::parse_radiance_hdr(bytes).is_ok() {
        0
    } else {
        -2
    }
}

/// Decodes a KTX2 texture buffer and appends it to the mobile texture pool (returns texture ID or `< 0`).
///
/// # Safety
/// - `engine` must be valid, and `data` must point to `len` readable bytes.
#[no_mangle]
pub unsafe extern "C" fn ogre_mobile_load_ktx2_texture(
    engine: *mut MobileEngineHandle,
    data: *const u8,
    len: usize,
) -> i32 {
    if engine.is_null() || data.is_null() || len == 0 {
        return -1;
    }
    // SAFETY: Caller guarantees `data` is valid for `len` bytes.
    let handle = unsafe { &mut *engine };
    let bytes = unsafe { std::slice::from_raw_parts(data, len) };
    match TextureData::from_ktx2_bytes(format!("MobileKtx2_{}", handle.textures.len()), bytes) {
        Ok(tex) => {
            let Some(next_resident) = handle.resident_asset_bytes.checked_add(tex.bytes.len())
            else {
                return -2;
            };
            if next_resident > handle.max_resident_asset_bytes {
                return -2;
            }
            handle.resident_asset_bytes = next_resident;
            let id = handle.textures.len() as i32;
            handle.textures.push(tex);
            id
        }
        Err(_) => -2,
    }
}

/// Plays or cross-fades to skeletal animation clip `clip_index` over `blend_duration_sec`.
///
/// # Safety
/// - `engine` must be null or a valid pointer from [`ogre_mobile_create`].
#[no_mangle]
pub unsafe extern "C" fn ogre_mobile_play_animation(
    engine: *mut MobileEngineHandle,
    clip_index: u32,
    blend_duration_sec: f32,
) -> i32 {
    if engine.is_null() {
        return -1;
    }
    // SAFETY: Validated non-null pointer owned by caller.
    let handle = unsafe { &mut *engine };
    let idx = clip_index as usize;
    let blend = if blend_duration_sec.is_finite() {
        blend_duration_sec.max(0.0)
    } else {
        0.0
    };
    let mut switched = false;
    for (_, clips, player) in &mut handle.skeletons {
        if idx < clips.slot_count() {
            if blend > 0.0 {
                player.blend_to(idx, blend);
            } else {
                player.play(idx, true);
            }
            switched = true;
        }
    }
    if switched {
        0
    } else {
        -2
    }
}

/// Plays or cross-fades a specific skeleton (`skin_slot` is 1-based) to `clip_index`.
///
/// # Safety
/// - `engine` must be null or a valid pointer from [`ogre_mobile_create`].
#[no_mangle]
pub unsafe extern "C" fn ogre_mobile_play_skeleton_animation(
    engine: *mut MobileEngineHandle,
    skin_slot: u32,
    clip_index: u32,
    blend_duration_sec: f32,
) -> i32 {
    if engine.is_null() {
        return -1;
    }
    // SAFETY: Validated non-null pointer owned by caller.
    let handle = unsafe { &mut *engine };
    let Some(slot_idx) = skin_slot.checked_sub(1).map(|v| v as usize) else {
        return -2;
    };
    let Some((_, clips, player)) = handle.skeletons.get_mut(slot_idx) else {
        return -2;
    };
    let idx = clip_index as usize;
    if idx >= clips.slot_count() {
        return -2;
    }
    let blend = if blend_duration_sec.is_finite() {
        blend_duration_sec.max(0.0)
    } else {
        0.0
    };
    if blend > 0.0 {
        player.blend_to(idx, blend);
    } else {
        player.play(idx, true);
    }
    0
}

/// Casts a picking ray through normalized screen coordinates (`[0, 1]`) and returns the hit
/// entity's 64-bit handle (`0` if no entity was hit).
///
/// # Safety
/// - `engine` must be null or a valid pointer from [`ogre_mobile_create`].
#[no_mangle]
pub unsafe extern "C" fn ogre_mobile_pick_screen_point(
    engine: *mut MobileEngineHandle,
    norm_x: f32,
    norm_y: f32,
) -> u64 {
    if engine.is_null() || !norm_x.is_finite() || !norm_y.is_finite() {
        return 0;
    }
    // SAFETY: Validated non-null pointer owned by caller.
    let handle = unsafe { &mut *engine };
    handle
        .scene
        .pick_entity_at_screen(norm_x, norm_y)
        .map(|hit| hit.entity.to_u64())
        .unwrap_or(0)
}

/// Updates Compositor post-processing parameters at runtime.
///
/// # Safety
/// - `engine` must be null or a valid pointer from [`ogre_mobile_create`].
#[no_mangle]
pub unsafe extern "C" fn ogre_mobile_set_compositor(
    engine: *mut MobileEngineHandle,
    shadows_enabled: bool,
    tone_mapping_enabled: bool,
    exposure: f32,
    bloom_intensity: f32,
    fxaa_enabled: bool,
) {
    if engine.is_null() {
        return;
    }
    // SAFETY: Validated non-null pointer owned by caller.
    let handle = unsafe { &mut *engine };
    let safe_clamp = |v: f32, lo: f32, hi: f32, default: f32| {
        if v.is_finite() {
            v.clamp(lo, hi)
        } else {
            default
        }
    };
    handle.compositor = CompositorConfig {
        shadows_enabled,
        tone_mapping_enabled,
        exposure: safe_clamp(exposure, 0.1, 4.0, 1.15),
        bloom_intensity: safe_clamp(bloom_intensity, 0.0, 2.0, 0.22),
        fxaa_enabled,
        ..handle.compositor
    };
    if let Some(renderer) = &mut handle.renderer {
        renderer.set_compositor(handle.compositor);
    }
}

/// Configures v1.2+ compositor extensions (HDRI Skybox background and optional MSAA 4x).
///
/// # Safety
/// - `engine` must be null or a valid pointer from [`ogre_mobile_create`].
#[no_mangle]
pub unsafe extern "C" fn ogre_mobile_set_compositor_v2(
    engine: *mut MobileEngineHandle,
    skybox_enabled: bool,
    skybox_roughness: f32,
    msaa_samples: u32,
) {
    if engine.is_null() {
        return;
    }
    // SAFETY: Validated non-null pointer owned by caller.
    let handle = unsafe { &mut *engine };
    handle.compositor.skybox_enabled = skybox_enabled;
    handle.compositor.skybox_roughness = if skybox_roughness.is_finite() {
        skybox_roughness.clamp(0.0, 1.0)
    } else {
        0.15
    };
    handle.compositor.msaa_samples = if msaa_samples >= 4 { 4 } else { 1 };
    if let Some(renderer) = &mut handle.renderer {
        renderer.set_compositor(handle.compositor);
    }
}

/// Enables or disables GPU `TIMESTAMP_QUERY` pass profiling when supported by the native GPU.
///
/// # Safety
/// - `engine` must be null or a valid pointer from [`ogre_mobile_create`].
#[no_mangle]
pub unsafe extern "C" fn ogre_mobile_set_gpu_profiling(
    engine: *mut MobileEngineHandle,
    enabled: bool,
) -> bool {
    if engine.is_null() {
        return false;
    }
    // SAFETY: Validated non-null pointer owned by caller.
    let handle = unsafe { &mut *engine };
    handle.gpu_profiling_enabled = enabled;
    handle
        .renderer
        .as_mut()
        .is_some_and(|renderer| renderer.profile(enabled))
}

/// Writes the latest resolved GPU pass timings `[frame, pre_skin_ms, shadow_ms, scene_ms, post_ms]`
/// into `out_five_f64`. Returns `true` when a valid sample was written.
///
/// # Safety
/// - `engine` must be null or a valid pointer from [`ogre_mobile_create`].
/// - `out_five_f64` must be null or point to writable memory for at least 5 `f64` values.
#[no_mangle]
pub unsafe extern "C" fn ogre_mobile_get_gpu_timings(
    engine: *mut MobileEngineHandle,
    out_five_f64: *mut f64,
) -> bool {
    if engine.is_null() || out_five_f64.is_null() {
        return false;
    }
    // SAFETY: Validated non-null pointers owned by caller.
    let handle = unsafe { &mut *engine };
    let Some(t) = handle
        .renderer
        .as_mut()
        .and_then(|renderer| renderer.gpu_times())
    else {
        return false;
    };
    let slice = unsafe { std::slice::from_raw_parts_mut(out_five_f64, 5) };
    slice[0] = t.frame as f64;
    slice[1] = t.pre_skin_ms;
    slice[2] = t.shadow_ms;
    slice[3] = t.scene_ms;
    slice[4] = t.post_ms;
    true
}

/// Returns the currently tracked resident asset bytes inside the mobile engine.
///
/// # Safety
/// - `engine` must be null or a valid pointer from [`ogre_mobile_create`].
#[no_mangle]
pub unsafe extern "C" fn ogre_mobile_resident_asset_bytes(
    engine: *const MobileEngineHandle,
) -> u64 {
    if engine.is_null() {
        return 0;
    }
    // SAFETY: Validated non-null pointer owned by caller.
    let handle = unsafe { &*engine };
    handle.resident_asset_bytes as u64
}

/// Returns the number of queued embedded glTF images awaiting native decode.
///
/// # Safety
/// - `engine` must be null or a valid pointer from [`ogre_mobile_create`].
#[no_mangle]
pub unsafe extern "C" fn ogre_mobile_pending_image_count(engine: *const MobileEngineHandle) -> u32 {
    if engine.is_null() {
        return 0;
    }
    // SAFETY: Validated non-null pointer owned by caller.
    let handle = unsafe { &*engine };
    handle.pending_embedded_images.len() as u32
}

/// Returns the reserved GPU texture ID for pending embedded image `index` (`-1` if out of range).
///
/// # Safety
/// - `engine` must be null or a valid pointer from [`ogre_mobile_create`].
#[no_mangle]
pub unsafe extern "C" fn ogre_mobile_pending_image_tex_id(
    engine: *const MobileEngineHandle,
    index: u32,
) -> i32 {
    if engine.is_null() {
        return -1;
    }
    // SAFETY: Validated non-null pointer owned by caller.
    let handle = unsafe { &*engine };
    handle
        .pending_embedded_images
        .get(index as usize)
        .map(|(tex_id, _, _, _)| *tex_id as i32)
        .unwrap_or(-1)
}

/// Returns whether pending embedded image `index` should be uploaded as sRGB (`true`) or linear (`false`).
///
/// # Safety
/// - `engine` must be null or a valid pointer from [`ogre_mobile_create`].
#[no_mangle]
pub unsafe extern "C" fn ogre_mobile_pending_image_is_srgb(
    engine: *const MobileEngineHandle,
    index: u32,
) -> bool {
    if engine.is_null() {
        return true;
    }
    // SAFETY: Validated non-null pointer owned by caller.
    let handle = unsafe { &*engine };
    handle
        .pending_embedded_images
        .get(index as usize)
        .map(|(_, _, srgb, _)| *srgb)
        .unwrap_or(true)
}

/// Returns the encoded byte length of pending embedded image `index` (`0` if out of range).
///
/// # Safety
/// - `engine` must be null or a valid pointer from [`ogre_mobile_create`].
#[no_mangle]
pub unsafe extern "C" fn ogre_mobile_pending_image_len(
    engine: *const MobileEngineHandle,
    index: u32,
) -> usize {
    if engine.is_null() {
        return 0;
    }
    // SAFETY: Validated non-null pointer owned by caller.
    let handle = unsafe { &*engine };
    handle
        .pending_embedded_images
        .get(index as usize)
        .map(|(_, _, _, bytes)| bytes.len())
        .unwrap_or(0)
}

/// Copies the encoded bytes of pending embedded image `index` into caller-provided `out_buf`.
/// Returns number of bytes copied (`0` on error or insufficient capacity).
///
/// # Safety
/// - `engine` must be valid, and `out_buf` must be writable for `out_cap` bytes.
#[no_mangle]
pub unsafe extern "C" fn ogre_mobile_copy_pending_image_bytes(
    engine: *const MobileEngineHandle,
    index: u32,
    out_buf: *mut u8,
    out_cap: usize,
) -> usize {
    if engine.is_null() || out_buf.is_null() || out_cap == 0 {
        return 0;
    }
    // SAFETY: Validated pointers per FFI contract.
    let handle = unsafe { &*engine };
    let Some((_, _, _, bytes)) = handle.pending_embedded_images.get(index as usize) else {
        return 0;
    };
    if out_cap < bytes.len() {
        return 0;
    }
    // SAFETY: Caller guarantees `out_buf` has at least `bytes.len()` writable bytes.
    unsafe {
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), out_buf, bytes.len());
    }
    bytes.len()
}

/// Clears the pending embedded glTF image queue after native hydration.
///
/// # Safety
/// - `engine` must be null or a valid pointer from [`ogre_mobile_create`].
#[no_mangle]
pub unsafe extern "C" fn ogre_mobile_clear_pending_images(engine: *mut MobileEngineHandle) {
    if engine.is_null() {
        return;
    }
    // SAFETY: Validated non-null pointer owned by caller.
    let handle = unsafe { &mut *engine };
    handle.pending_embedded_images.clear();
}

/// Replaces a reserved texture slot with native-decoded RGBA8 pixels and uploads it to the GPU.
///
/// # Safety
/// - `engine` must be valid, and `rgba_data` must point to `len` readable bytes.
#[no_mangle]
pub unsafe extern "C" fn ogre_mobile_replace_texture_rgba(
    engine: *mut MobileEngineHandle,
    texture_id: u32,
    width: u32,
    height: u32,
    rgba_data: *const u8,
    len: usize,
    srgb: bool,
) -> i32 {
    if engine.is_null() || rgba_data.is_null() || width == 0 || height == 0 {
        return -1;
    }
    let Some(expected) = (width as usize)
        .checked_mul(height as usize)
        .and_then(|n| n.checked_mul(4))
    else {
        return -2;
    };
    if len < expected {
        return -2;
    }
    // SAFETY: Caller guarantees `rgba_data` is valid for `len` bytes.
    let handle = unsafe { &mut *engine };
    let bytes = unsafe { std::slice::from_raw_parts(rgba_data, expected) };
    let existing_len = match handle.textures.get(texture_id as usize) {
        Some(s) => s.bytes.len(),
        None => return -3,
    };
    let added = expected.saturating_sub(existing_len);
    let Some(next_resident) = handle.resident_asset_bytes.checked_add(added) else {
        return -2;
    };
    if next_resident > handle.max_resident_asset_bytes {
        return -2;
    }
    handle.resident_asset_bytes =
        next_resident.saturating_sub(existing_len.saturating_sub(expected));
    let slot = &mut handle.textures[texture_id as usize];
    slot.width = width;
    slot.height = height;
    slot.format = if srgb {
        TextureFormat::Rgba8UnormSrgb
    } else {
        TextureFormat::Rgba8Unorm
    };
    slot.bytes = bytes.to_vec();
    if let Some(renderer) = &mut handle.renderer {
        renderer.upload_texture(texture_id, slot);
    }
    0
}

/// Toggles world-space debug overlays (AABB wireframes & light gizmos) on mobile.
///
/// # Safety
/// - `engine` must be null or a valid pointer from [`ogre_mobile_create`].
#[no_mangle]
pub unsafe extern "C" fn ogre_mobile_set_debug_draw(
    engine: *mut MobileEngineHandle,
    wireframe_aabb: bool,
    light_gizmos: bool,
) {
    if engine.is_null() {
        return;
    }
    // SAFETY: Validated non-null pointer owned by caller.
    let handle = unsafe { &mut *engine };
    handle.debug_flags = DebugDrawFlags {
        wireframe_aabb,
        light_gizmos,
    };
    if let Some(renderer) = &mut handle.renderer {
        renderer.set_debug_flags(handle.debug_flags);
    }
}

/// Parses and applies an OGRE `.compositor` UTF-8 script on mobile (`0` on success).
///
/// # Safety
/// - `engine` must be a valid pointer and `script_utf8` a valid null-terminated UTF-8 string.
#[no_mangle]
pub unsafe extern "C" fn ogre_mobile_load_ogre_compositor(
    engine: *mut MobileEngineHandle,
    script_utf8: *const c_char,
) -> i32 {
    if engine.is_null() || script_utf8.is_null() {
        return -1;
    }
    // SAFETY: Validated pointers per FFI contract.
    let handle = unsafe { &mut *engine };
    let Ok(script) = unsafe { CStr::from_ptr(script_utf8) }.to_str() else {
        return -1;
    };
    match parse_ogre_compositor_script(script) {
        Ok(defs) => {
            let Some(first) = defs.first() else {
                return -2;
            };
            let cfg = CompositorConfig::from_ogre_def(first);
            handle.compositor = cfg;
            if let Some(renderer) = &mut handle.renderer {
                renderer.set_compositor(cfg);
            }
            0
        }
        Err(_) => -2,
    }
}

/// Parses an OGRE `.particle` UTF-8 script and spawns instanced GPU emitters on mobile.
///
/// # Safety
/// - `engine` must be a valid pointer and `script_utf8` a valid null-terminated UTF-8 string.
#[no_mangle]
pub unsafe extern "C" fn ogre_mobile_load_ogre_particle(
    engine: *mut MobileEngineHandle,
    script_utf8: *const c_char,
    x: f32,
    y: f32,
    z: f32,
    material_id: u32,
) -> i32 {
    if engine.is_null() || script_utf8.is_null() {
        return -1;
    }
    // SAFETY: Validated pointers per FFI contract.
    let handle = unsafe { &mut *engine };
    let Ok(script) = unsafe { CStr::from_ptr(script_utf8) }.to_str() else {
        return -1;
    };
    match parse_ogre_particle_script(script) {
        Ok(defs) => {
            let count = defs.len() as i32;
            for def in defs {
                handle
                    .particles
                    .push((ParticleSystem::new(def, Vec3::new(x, y, z)), material_id));
            }
            count
        }
        Err(_) => -2,
    }
}

/// Runs GPU resource garbage collection on mobile and returns count of evicted GPU buffers/textures.
///
/// # Safety
/// - `engine` must be null or a valid pointer from [`ogre_mobile_create`].
#[no_mangle]
pub unsafe extern "C" fn ogre_mobile_gc_gpu_resources(engine: *mut MobileEngineHandle) -> u32 {
    if engine.is_null() {
        return 0;
    }
    // SAFETY: Validated non-null pointer owned by caller.
    let handle = unsafe { &mut *engine };
    let Some(renderer) = &mut handle.renderer else {
        return 0;
    };
    let renderables = handle.scene.collect_renderables();
    let mut active_meshes: std::collections::HashSet<u32> =
        renderables.iter().map(|r| r.mesh_id.0).collect();
    let mut active_materials: std::collections::HashSet<u32> =
        renderables.iter().map(|r| r.material_id.0).collect();
    if !handle.particles.is_empty() {
        active_meshes.insert(0);
        for (_, mat_id) in &handle.particles {
            active_materials.insert(*mat_id);
        }
    }
    let mut active_textures = std::collections::HashSet::new();
    for mat_id in active_materials {
        if let Some(mat) = handle.materials.get(mat_id as usize) {
            if let Some(t) = mat.base_color_texture {
                active_textures.insert(t);
            }
            if let Some(t) = mat.normal_texture {
                active_textures.insert(t);
            }
            if let Some(t) = mat.metallic_roughness_texture {
                active_textures.insert(t);
            }
            if let Some(t) = mat.occlusion_texture {
                active_textures.insert(t);
            }
            if let Some(t) = mat.emissive_texture {
                active_textures.insert(t);
            }
        }
    }
    let (freed_m, freed_t) = renderer.gc_unused_resources(&active_meshes, &active_textures);
    (freed_m + freed_t) as u32
}

/// Advances scene graph transforms and submits a frame only when `Attached`.
///
/// # Safety
/// - `engine` must be a valid non-null pointer created by [`ogre_mobile_create`].
#[no_mangle]
pub unsafe extern "C" fn ogre_mobile_render_frame(engine: *mut MobileEngineHandle) -> u32 {
    if engine.is_null() {
        return 0;
    }
    // SAFETY: Caller guarantees exclusive mutable access during the render callback.
    let handle = unsafe { &mut *engine };
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| handle.render_step())).unwrap_or(0)
}

/// Releases the engine handle allocated by [`ogre_mobile_create`].
///
/// # Safety
/// - `engine` must be null or a pointer previously returned by [`ogre_mobile_create`].
/// - Must not be called more than once for the same pointer.
#[no_mangle]
pub unsafe extern "C" fn ogre_mobile_destroy(engine: *mut MobileEngineHandle) {
    if engine.is_null() {
        return;
    }
    // SAFETY: Reclaims ownership of the Box created via `Box::into_raw`.
    unsafe {
        drop(Box::from_raw(engine));
    }
}

#[cfg(all(
    test,
    not(any(target_arch = "wasm32", target_os = "ios", target_os = "android"))
))]
mod properties;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lifecycle_fsm_handles_repeated_background_rotate_detach_cycles() {
        let engine = ogre_mobile_create(1080, 1920);
        assert!(!engine.is_null());

        let mut dummy_surface: usize = 0xDEAD_BEEF;
        let surface_ptr = (&mut dummy_surface as *mut usize).cast::<c_void>();

        // SAFETY: Test owns `engine` and `dummy_surface` exclusively on this thread.
        unsafe {
            // Detached blocks rendering.
            assert_eq!(
                ogre_mobile_lifecycle_state(engine),
                SurfaceLifecycleState::Detached as u32
            );
            assert_eq!(ogre_mobile_render_frame(engine), 0);

            for cycle in 0..15 {
                assert_eq!(
                    ogre_mobile_attach_surface(engine, surface_ptr, 1080, 1920),
                    0
                );
                assert_eq!(
                    ogre_mobile_lifecycle_state(engine),
                    SurfaceLifecycleState::Attached as u32
                );
                assert!(ogre_mobile_render_frame(engine) >= 2);

                // Rotate viewport & apply touch orbit gesture.
                ogre_mobile_resize(engine, 1920, 1080, 3.0);
                ogre_mobile_orbit_camera(engine, 0.1 * (cycle as f32), 0.05, -0.1);
                assert!(ogre_mobile_render_frame(engine) >= 2);

                // Background pause blocks GPU submission.
                ogre_mobile_pause(engine);
                assert_eq!(
                    ogre_mobile_lifecycle_state(engine),
                    SurfaceLifecycleState::Paused as u32
                );
                assert_eq!(ogre_mobile_render_frame(engine), 0);

                // Resume restores rendering.
                ogre_mobile_resume(engine);
                assert!(ogre_mobile_render_frame(engine) >= 2);

                // Surface destroyed (Android surfaceDestroyed).
                ogre_mobile_detach_surface(engine);
                assert_eq!(
                    ogre_mobile_lifecycle_state(engine),
                    SurfaceLifecycleState::Detached as u32
                );
                assert_eq!(ogre_mobile_render_frame(engine), 0);
            }

            ogre_mobile_destroy(engine);
        }
    }

    #[test]
    fn phase2_mobile_environment_animation_and_raycast_api() {
        let engine = ogre_mobile_create(1080, 1920);
        assert!(!engine.is_null());
        // SAFETY: Test owns `engine` exclusively.
        unsafe {
            ogre_mobile_set_environment(engine, 1);
            assert_eq!(ogre_mobile_play_animation(engine, 1, 0.3), 0);
            assert_eq!(ogre_mobile_play_animation(engine, 99, 0.0), -2);
            // Center of screen aims straight at the hero cube at origin.
            let hit_handle = ogre_mobile_pick_screen_point(engine, 0.5, 0.5);
            assert_ne!(
                hit_handle, 0,
                "expected center screen raycast to hit hero cube"
            );
            ogre_mobile_destroy(engine);
        }
    }

    #[test]
    fn v07_mobile_debug_compositor_particles_and_gc_parity() {
        use std::ffi::CString;
        let engine = ogre_mobile_create(1080, 1920);
        assert!(!engine.is_null());
        let mut dummy_surface: usize = 0xCAFE_BABE;
        let surface_ptr = (&mut dummy_surface as *mut usize).cast::<c_void>();
        let comp = CString::new(
            "compositor MobileNight { technique { shadows on exposure 1.25 environment night } }",
        )
        .unwrap();
        let part = CString::new(
            "particle_system MobileSparks { quota 16 emitter Point { emission_rate 120 velocity 2.0 } }",
        )
        .unwrap();
        // SAFETY: Test owns `engine` and CStrings exclusively.
        unsafe {
            assert_eq!(
                ogre_mobile_attach_surface(engine, surface_ptr, 1080, 1920),
                0
            );
            ogre_mobile_set_debug_draw(engine, true, true);
            assert_eq!(ogre_mobile_load_ogre_compositor(engine, comp.as_ptr()), 0);
            assert_eq!(
                ogre_mobile_load_ogre_particle(engine, part.as_ptr(), 0.0, 1.0, 0.0, 1),
                1
            );
            assert!(ogre_mobile_render_frame(engine) >= 2);
            assert_eq!(ogre_mobile_gc_gpu_resources(engine), 0);
            ogre_mobile_destroy(engine);
        }
    }

    #[test]
    fn v09_mobile_gltf_pending_image_decode_bridge() {
        let positions: [f32; 9] = [0.0, 0.5, 0.0, -0.5, -0.5, 0.0, 0.5, -0.5, 0.0];
        let payload_albedo: [u8; 4] = [1, 2, 3, 4];
        let payload_normal: [u8; 4] = [5, 6, 7, 8];
        let mut bin = Vec::new();
        for p in positions {
            bin.extend_from_slice(&p.to_le_bytes());
        }
        bin.extend_from_slice(&payload_albedo);
        bin.extend_from_slice(&payload_normal);
        let json = format!(
            r#"{{
                "asset": {{"version": "2.0"}},
                "scene": 0, "scenes": [{{"nodes": [0]}}],
                "nodes": [{{"name": "TexturedTri", "mesh": 0}}],
                "images": [
                    {{"mimeType": "image/png", "bufferView": 1}},
                    {{"mimeType": "image/png", "bufferView": 2}}
                ],
                "textures": [{{"source": 0}}, {{"source": 1}}],
                "materials": [{{
                    "pbrMetallicRoughness": {{"baseColorTexture": {{"index": 0}}}},
                    "normalTexture": {{"index": 1}}
                }}],
                "meshes": [{{"primitives": [{{"attributes": {{"POSITION": 0}}, "material": 0}}]}}],
                "buffers": [{{"byteLength": {}}}],
                "bufferViews": [
                    {{"buffer": 0, "byteOffset": 0, "byteLength": 36}},
                    {{"buffer": 0, "byteOffset": 36, "byteLength": 4}},
                    {{"buffer": 0, "byteOffset": 40, "byteLength": 4}}
                ],
                "accessors": [{{"bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3", "min": [-0.5, -0.5, 0.0], "max": [0.5, 0.5, 0.0]}}]
            }}"#,
            bin.len()
        );
        let mut jp = json.into_bytes();
        while jp.len() % 4 != 0 {
            jp.push(b' ');
        }
        let total = 12 + 8 + jp.len() + 8 + bin.len();
        let mut glb = Vec::with_capacity(total);
        glb.extend_from_slice(b"glTF");
        glb.extend_from_slice(&2u32.to_le_bytes());
        glb.extend_from_slice(&(total as u32).to_le_bytes());
        glb.extend_from_slice(&(jp.len() as u32).to_le_bytes());
        glb.extend_from_slice(&0x4E4F534Au32.to_le_bytes());
        glb.extend_from_slice(&jp);
        glb.extend_from_slice(&(bin.len() as u32).to_le_bytes());
        glb.extend_from_slice(&0x004E4942u32.to_le_bytes());
        glb.extend_from_slice(&bin);

        let engine = ogre_mobile_create(640, 480);
        // SAFETY: Test owns `engine` and buffers exclusively.
        unsafe {
            assert_eq!(ogre_mobile_load_gltf(engine, glb.as_ptr(), glb.len()), 1);
            assert_eq!(ogre_mobile_pending_image_count(engine), 2);
            let tex0 = ogre_mobile_pending_image_tex_id(engine, 0);
            let tex1 = ogre_mobile_pending_image_tex_id(engine, 1);
            assert!(tex0 >= 2 && tex1 == tex0 + 1);
            assert!(ogre_mobile_pending_image_is_srgb(engine, 0));
            assert!(!ogre_mobile_pending_image_is_srgb(engine, 1));
            assert_eq!(ogre_mobile_pending_image_len(engine, 0), 4);
            let mut out = [0u8; 4];
            assert_eq!(
                ogre_mobile_copy_pending_image_bytes(engine, 0, out.as_mut_ptr(), 4),
                4
            );
            assert_eq!(out, payload_albedo);
            let rgba = [255u8, 0, 0, 255];
            assert_eq!(
                ogre_mobile_replace_texture_rgba(
                    engine,
                    tex0 as u32,
                    1,
                    1,
                    rgba.as_ptr(),
                    rgba.len(),
                    true
                ),
                0
            );
            ogre_mobile_clear_pending_images(engine);
            assert_eq!(ogre_mobile_pending_image_count(engine), 0);
            ogre_mobile_destroy(engine);
        }
    }

    #[test]
    fn guards_nan_inputs_across_mobile_ffi_boundaries() {
        let engine = ogre_mobile_create(800, 600);
        assert!(!engine.is_null());
        // SAFETY: Test owns `engine` exclusively.
        unsafe {
            ogre_mobile_set_dpr_cap(engine, f32::NAN);
            ogre_mobile_orbit_camera(engine, f32::NAN, f32::INFINITY, f32::NEG_INFINITY);
            ogre_mobile_set_compositor(engine, true, true, f32::NAN, f32::INFINITY, true);
            ogre_mobile_set_compositor_v2(engine, true, f32::NAN, 4);
            assert!(!ogre_mobile_set_gpu_profiling(engine, true));
            let mut timings = [0.0f64; 5];
            assert!(!ogre_mobile_get_gpu_timings(engine, timings.as_mut_ptr()));
            let _ = ogre_mobile_resident_asset_bytes(engine);
            ogre_mobile_resize(engine, 800, 600, f32::NAN);
            assert_eq!(ogre_mobile_pick_screen_point(engine, f32::NAN, 0.5), 0);
            // Center screen raycast must still hit hero cube because NaN orbit was rejected!
            assert_ne!(ogre_mobile_pick_screen_point(engine, 0.5, 0.5), 0);
            let h = &*engine;
            assert!(h.dpr_cap.is_finite());
            assert!(h.compositor.exposure.is_finite());
            assert!(h.compositor.bloom_intensity.is_finite());
            assert!(h.compositor.skybox_enabled);
            assert!(h.compositor.skybox_roughness.is_finite());
            assert_eq!(h.compositor.msaa_samples, 4);
            ogre_mobile_destroy(engine);
        }
    }

    #[test]
    fn native_gltf_preserves_child_before_parent_world_transform() {
        let positions: [f32; 9] = [0.0, 0.5, 0.0, -0.5, -0.5, 0.0, 0.5, -0.5, 0.0];
        let mut bin = Vec::with_capacity(positions.len() * 4);
        for p in positions {
            bin.extend_from_slice(&p.to_le_bytes());
        }
        let json = format!(
            r#"{{
                "asset": {{"version": "2.0"}},
                "scene": 0,
                "scenes": [{{"nodes": [1]}}],
                "nodes": [
                    {{"name": "ChildNode", "translation": [0.0, 3.0, 0.0], "mesh": 0}},
                    {{"name": "ParentNode", "translation": [5.0, 0.0, 0.0], "children": [0]}}
                ],
                "meshes": [{{"primitives": [{{"attributes": {{"POSITION": 0}}}}]}}],
                "buffers": [{{"byteLength": {}}}],
                "bufferViews": [{{"buffer": 0, "byteOffset": 0, "byteLength": {}}}],
                "accessors": [{{"bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3", "min": [-0.5,-0.5,0], "max": [0.5,0.5,0]}}]
            }}"#,
            bin.len(),
            bin.len()
        );
        let mut jp = json.into_bytes();
        while jp.len() % 4 != 0 {
            jp.push(b' ');
        }
        let mut bp = bin.clone();
        while bp.len() % 4 != 0 {
            bp.push(0);
        }
        let total = 12 + 8 + jp.len() + 8 + bp.len();
        let mut glb = Vec::with_capacity(total);
        glb.extend_from_slice(b"glTF");
        glb.extend_from_slice(&2u32.to_le_bytes());
        glb.extend_from_slice(&(total as u32).to_le_bytes());
        glb.extend_from_slice(&(jp.len() as u32).to_le_bytes());
        glb.extend_from_slice(&0x4E4F534Au32.to_le_bytes());
        glb.extend_from_slice(&jp);
        glb.extend_from_slice(&(bp.len() as u32).to_le_bytes());
        glb.extend_from_slice(&0x004E4942u32.to_le_bytes());
        glb.extend_from_slice(&bp);

        let engine = ogre_mobile_create(640, 480);
        // SAFETY: Test owns `engine` exclusively.
        unsafe {
            assert_eq!(ogre_mobile_load_gltf(engine, glb.as_ptr(), glb.len()), 1);
            let h = &mut *engine;
            h.scene.update_scene_graph();
            let renderables = h.scene.collect_renderables();
            // The newly attached ChildNode entity must inherit ParentNode translation (5,0,0) + local (0,3,0) = (5,3,0).
            let child_found = renderables.iter().any(|r| {
                let t = r.world_matrix.w_axis;
                (t.x - 5.0).abs() < 1e-4 && (t.y - 3.0).abs() < 1e-4 && t.z.abs() < 1e-4
            });
            assert!(
                child_found,
                "expected ChildNode world transform at (5, 3, 0) inheriting ParentNode"
            );
            ogre_mobile_destroy(engine);
        }
    }

    #[test]
    fn native_gltf_enforces_parse_time_remaining_budget_and_node_metadata() {
        let long_name = "N".repeat(100);
        let json = format!(
            r#"{{"asset":{{"version":"2.0"}},"scene":0,"scenes":[{{"nodes":[0]}}],"nodes":[{{"name":"{long_name}"}}]}}"#
        );
        let mut jp = json.into_bytes();
        while jp.len() % 4 != 0 {
            jp.push(b' ');
        }
        let total = 12 + 8 + jp.len() + 8;
        let mut glb = Vec::with_capacity(total);
        glb.extend_from_slice(b"glTF");
        glb.extend_from_slice(&2u32.to_le_bytes());
        glb.extend_from_slice(&(total as u32).to_le_bytes());
        glb.extend_from_slice(&(jp.len() as u32).to_le_bytes());
        glb.extend_from_slice(&0x4E4F534Au32.to_le_bytes());
        glb.extend_from_slice(&jp);
        glb.extend_from_slice(&0u32.to_le_bytes());
        glb.extend_from_slice(&0x004E4942u32.to_le_bytes());

        let engine = ogre_mobile_create(640, 480);
        // SAFETY: Test owns `engine` exclusively.
        unsafe {
            let h = &mut *engine;
            h.max_resident_asset_bytes = 1;
            let nodes_before = h.scene.nodes().active_node_count();
            assert_eq!(ogre_mobile_load_gltf(engine, glb.as_ptr(), glb.len()), -2);
            assert_eq!(h.scene.nodes().active_node_count(), nodes_before);
            assert_eq!(h.resident_asset_bytes, 0);
            ogre_mobile_destroy(engine);
        }
    }
}
