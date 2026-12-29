mod managed_mesh;
mod mesh_renderer;
mod screen;
pub use mesh_renderer::MeshRenderer;

use ogre_assets::{
    load_gltf_from_slice_with_budget, parse_ogre_binary_mesh, parse_ogre_compositor_script,
    parse_ogre_dotscene, parse_ogre_material_script, parse_ogre_mesh_xml,
    parse_ogre_particle_script, parse_ogre_skeleton_xml, AnimationPlayer, EmbeddedImage, Joint,
    MeshData, ParticleSystem, PbrMaterial, Skeleton, SkinAnimationTable, TextureData,
    TextureFormat, Vertex,
};
use ogre_core::{
    Aabb, EntityHandle, EulerRot, Light, LightType, MaterialId, MeshId, NodeHandle, PhysicsWorld,
    Quat, RigidBodyDesc, SceneManager, SimplePhysicsWorld, Vec3,
};
use ogre_render::{
    BackendKind, BackendPreference, CompositorConfig, DebugDrawFlags, EnvironmentPreset,
    FrameRenderStats, PbrRenderer, RenderConfig, RenderQueue,
};
use std::collections::{HashMap, HashSet};
use wasm_bindgen::prelude::*;
use web_sys::{HtmlCanvasElement, OffscreenCanvas};

/// Default engine-wide cumulative resident asset byte budget (256 MiB across repeated/parallel imports).
const DEFAULT_RESIDENT_ASSET_BUDGET_BYTES: usize = 256 * 1024 * 1024;
/// Engine-wide maximum live scene nodes allowed across repeated imports.
const MAX_ENGINE_LIVE_NODES: usize = 65_536;
/// Engine-wide maximum live skeletons allowed across repeated imports.
const MAX_ENGINE_LIVE_SKELETONS: usize = 256;
/// Number of permanent built-in meshes (`[0] = BuiltinUnitCube`).
const BUILTIN_MESH_COUNT: usize = 1;
/// Number of permanent built-in materials (`[0] = Default`).
const BUILTIN_MATERIAL_COUNT: usize = 1;
/// Number of permanent built-in textures (`[0] = Checker`, `[1] = Normal`).
const BUILTIN_TEXTURE_COUNT: usize = 2;

// Both WASM clients expose the same extended record. Keep the existing
// five-value exports intact. Missing passes use -1, distinct from a
// recorded duration below timestamp resolution.
fn profile_values(sample: ogre_render::GpuProfile) -> Vec<f64> {
    let t = sample.times;
    vec![
        t.frame as f64,
        t.pre_skin_ms,
        t.shadow_ms,
        t.scene_ms,
        t.post_ms,
        sample.main_ms,
        sample.visibility_ms.unwrap_or(-1.),
        sample.bloom_ms.unwrap_or(-1.),
        u8::from(sample.pre_skin_recorded) as f64,
        sample.skipped_frames as f64,
    ]
}

struct GltfImportRecord {
    nodes: Vec<NodeHandle>,
    meshes: Vec<(u32, usize)>,
    materials: Vec<(u32, usize)>,
    textures: Vec<u32>,
    /// `(1-based skin_slot, accounted_bytes)`
    skeletons: Vec<(u32, usize)>,
    overhead_bytes: usize,
}

/// WebAssembly engine facade exposed to `@ogre-wm/sdk`.
#[wasm_bindgen]
pub struct WasmOgreEngine {
    scene: SceneManager,
    meshes: Vec<MeshData>,
    mesh_alive: Vec<bool>,
    managed_meshes: HashSet<u32>,
    materials: Vec<PbrMaterial>,
    material_alive: Vec<bool>,
    textures: Vec<TextureData>,
    texture_alive: Vec<bool>,
    texture_accounted_bytes: Vec<usize>,
    texture_decoded_rgba_bytes: Vec<usize>,
    pending_embedded_images: Vec<(u32, String, bool, Vec<u8>)>,
    last_gltf_spawned_roots: Vec<NodeHandle>,
    last_gltf_import_id: u64,
    next_gltf_import_id: u64,
    gltf_imports: HashMap<u64, GltfImportRecord>,
    resident_asset_bytes: usize,
    resident_decoded_texture_bytes: usize,
    max_resident_asset_bytes: usize,
    skeletons: Vec<Option<(Skeleton, SkinAnimationTable, AnimationPlayer)>>,
    particles: Vec<(ParticleSystem, u32)>,
    physics: SimplePhysicsWorld,
    render_queue: RenderQueue,
    pick_frame: Option<screen::Frame>,
    changed_rows: Vec<(usize, ogre_core::Mat4)>,
    renderer: Option<PbrRenderer>,
    compositor: CompositorConfig,
    last_stats: FrameRenderStats,
    width: u32,
    height: u32,
}

#[wasm_bindgen]
impl WasmOgreEngine {
    /// Creates a headless engine instance without a GPU surface.
    #[wasm_bindgen(constructor)]
    pub fn new(scene_name: String, width: u32, height: u32) -> Self {
        Self::build_internal(scene_name, width, height, None)
    }

    /// Asynchronously initializes the engine with a live `wgpu` PBR renderer bound to `canvas`.
    ///
    /// `preferred_backend` accepts `"auto"`, `"webgpu"`, or `"webgl2"`.
    pub async fn create_with_canvas(
        canvas: HtmlCanvasElement,
        scene_name: String,
        preferred_backend: String,
    ) -> Result<WasmOgreEngine, JsValue> {
        let width = canvas.width().max(1);
        let height = canvas.height().max(1);
        let preference = match preferred_backend.as_str() {
            "webgpu" => BackendPreference::WebGpuOnly,
            "webgl2" => BackendPreference::WebGl2Fallback,
            _ => BackendPreference::Auto,
        };

        let config = RenderConfig {
            width,
            height,
            preference,
            ..RenderConfig::default()
        };

        #[cfg(target_arch = "wasm32")]
        {
            let renderer = PbrRenderer::from_canvas(canvas, &config)
                .await
                .map_err(|err| JsValue::from_str(&err.to_string()))?;
            Ok(Self::build_internal(
                scene_name,
                width,
                height,
                Some(renderer),
            ))
        }

        #[cfg(not(target_arch = "wasm32"))]
        {
            let _ = (canvas, scene_name, config);
            Err(JsValue::from_str(
                "create_with_canvas is only supported on wasm32 targets",
            ))
        }
    }

    /// Asynchronously initializes the engine bound to a Web Worker `OffscreenCanvas`.
    pub async fn create_with_offscreen_canvas(
        canvas: OffscreenCanvas,
        scene_name: String,
        preferred_backend: String,
    ) -> Result<WasmOgreEngine, JsValue> {
        let width = canvas.width().max(1);
        let height = canvas.height().max(1);
        let preference = match preferred_backend.as_str() {
            "webgpu" => BackendPreference::WebGpuOnly,
            "webgl2" => BackendPreference::WebGl2Fallback,
            _ => BackendPreference::Auto,
        };

        let config = RenderConfig {
            width,
            height,
            preference,
            ..RenderConfig::default()
        };

        #[cfg(target_arch = "wasm32")]
        {
            let renderer = PbrRenderer::from_offscreen_canvas(canvas, &config)
                .await
                .map_err(|err| JsValue::from_str(&err.to_string()))?;
            Ok(Self::build_internal(
                scene_name,
                width,
                height,
                Some(renderer),
            ))
        }

        #[cfg(not(target_arch = "wasm32"))]
        {
            let _ = (canvas, scene_name, config);
            Err(JsValue::from_str(
                "create_with_offscreen_canvas is only supported on wasm32 targets",
            ))
        }
    }

    fn build_internal(
        scene_name: String,
        width: u32,
        height: u32,
        renderer: Option<PbrRenderer>,
    ) -> Self {
        let w = width.max(1);
        let h = height.max(1);
        let mut scene = SceneManager::new(scene_name);
        let aspect = (w as f32) / (h as f32);
        scene.create_camera("MainCamera", aspect);
        scene.create_light(Light::directional(
            "SunKeyLight",
            Vec3::new(-0.55, -1.0, -0.45),
            Vec3::new(1.0, 0.96, 0.90),
            2.4,
        ));
        scene.create_light(Light {
            name: "CoolRimPoint".to_string(),
            light_type: LightType::Point { range: 18.0 },
            position: Vec3::new(-4.0, 3.0, -3.0),
            direction: Vec3::NEG_Y,
            color: Vec3::new(0.45, 0.72, 1.0),
            intensity: 3.0,
        });

        let meshes = vec![MeshData::unit_cube("BuiltinUnitCube")];
        let textures = vec![
            TextureData::procedural_checkerboard(
                "BuiltinCheckerAlbedo",
                128,
                8,
                [235, 240, 248, 255],
                [160, 178, 205, 255],
            ),
            TextureData::procedural_panel_normal("BuiltinPanelNormal", 128),
        ];

        let default_mat = PbrMaterial {
            normal_texture: Some(1),
            ..PbrMaterial::default()
        };
        let materials = vec![default_mat];

        Self {
            scene,
            mesh_alive: vec![true; meshes.len()],
            managed_meshes: HashSet::new(),
            meshes,
            material_alive: vec![true; materials.len()],
            materials,
            texture_alive: vec![true; textures.len()],
            texture_accounted_bytes: vec![0; textures.len()],
            texture_decoded_rgba_bytes: vec![0; textures.len()],
            textures,
            pending_embedded_images: Vec::new(),
            last_gltf_spawned_roots: Vec::new(),
            last_gltf_import_id: 0,
            next_gltf_import_id: 1,
            gltf_imports: HashMap::new(),
            resident_asset_bytes: 0,
            resident_decoded_texture_bytes: 0,
            max_resident_asset_bytes: DEFAULT_RESIDENT_ASSET_BUDGET_BYTES,
            skeletons: Vec::new(),
            particles: Vec::new(),
            physics: SimplePhysicsWorld::default(),
            render_queue: RenderQueue::new(),
            pick_frame: None,
            changed_rows: Vec::new(),
            renderer,
            compositor: CompositorConfig::default(),
            last_stats: FrameRenderStats::default(),
            width: w,
            height: h,
        }
    }

    fn alloc_mesh_slot(&mut self, mesh: MeshData) -> u32 {
        for idx in BUILTIN_MESH_COUNT..self.mesh_alive.len() {
            if !self.mesh_alive[idx] {
                self.meshes[idx] = mesh;
                self.mesh_alive[idx] = true;
                return idx as u32;
            }
        }
        let id = self.meshes.len() as u32;
        self.meshes.push(mesh);
        self.mesh_alive.push(true);
        id
    }

    fn alloc_material_slot(&mut self, mat: PbrMaterial) -> u32 {
        for idx in BUILTIN_MATERIAL_COUNT..self.material_alive.len() {
            if !self.material_alive[idx] {
                self.materials[idx] = mat;
                self.material_alive[idx] = true;
                return idx as u32;
            }
        }
        let id = self.materials.len() as u32;
        self.materials.push(mat);
        self.material_alive.push(true);
        id
    }

    fn alloc_texture_slot(
        &mut self,
        tex: TextureData,
        accounted_bytes: usize,
        decoded_rgba_bytes: usize,
    ) -> u32 {
        for idx in BUILTIN_TEXTURE_COUNT..self.texture_alive.len() {
            if !self.texture_alive[idx] {
                self.textures[idx] = tex;
                self.texture_alive[idx] = true;
                self.texture_accounted_bytes[idx] = accounted_bytes;
                self.texture_decoded_rgba_bytes[idx] = decoded_rgba_bytes;
                return idx as u32;
            }
        }
        let id = self.textures.len() as u32;
        self.textures.push(tex);
        self.texture_alive.push(true);
        self.texture_accounted_bytes.push(accounted_bytes);
        self.texture_decoded_rgba_bytes.push(decoded_rgba_bytes);
        id
    }

    fn alloc_skeleton_slot(
        &mut self,
        skel: Skeleton,
        clips: SkinAnimationTable,
        player: AnimationPlayer,
    ) -> Result<u32, JsValue> {
        let active = self.skeletons.iter().filter(|s| s.is_some()).count();
        if active >= MAX_ENGINE_LIVE_SKELETONS {
            return Err(JsValue::from_str(&format!(
                "engine live skeleton limit exceeded ({MAX_ENGINE_LIVE_SKELETONS})"
            )));
        }
        for (idx, slot) in self.skeletons.iter_mut().enumerate() {
            if slot.is_none() {
                *slot = Some((skel, clips, player));
                return Ok((idx as u32) + 1);
            }
        }
        let skin_slot = (self.skeletons.len() as u32) + 1;
        self.skeletons.push(Some((skel, clips, player)));
        Ok(skin_slot)
    }

    fn pop_trailing_tombstones(&mut self) {
        while self.meshes.len() > BUILTIN_MESH_COUNT && !*self.mesh_alive.last().unwrap_or(&true) {
            self.meshes.pop();
            self.mesh_alive.pop();
        }
        while self.materials.len() > BUILTIN_MATERIAL_COUNT
            && !*self.material_alive.last().unwrap_or(&true)
        {
            self.materials.pop();
            self.material_alive.pop();
        }
        while self.textures.len() > BUILTIN_TEXTURE_COUNT
            && !*self.texture_alive.last().unwrap_or(&true)
        {
            self.textures.pop();
            self.texture_alive.pop();
            self.texture_accounted_bytes.pop();
            self.texture_decoded_rgba_bytes.pop();
        }
        while matches!(self.skeletons.last(), Some(None)) {
            self.skeletons.pop();
        }
    }

    fn enforce_live_node_cap(&self, additional_nodes: usize) -> Result<(), JsValue> {
        let current = self.scene.nodes().active_node_count();
        let next = current
            .checked_add(additional_nodes)
            .ok_or_else(|| JsValue::from_str("engine live scene node count overflow"))?;
        if next > MAX_ENGINE_LIVE_NODES {
            return Err(JsValue::from_str(&format!(
                "engine live scene node limit exceeded ({next} > {MAX_ENGINE_LIVE_NODES})"
            )));
        }
        Ok(())
    }

    pub fn backend_name(&self) -> String {
        match self.renderer.as_ref().map(PbrRenderer::backend) {
            Some(BackendKind::WebGpu) => "webgpu".to_string(),
            Some(BackendKind::WebGl2) => "webgl2".to_string(),
            Some(BackendKind::Metal) => "metal".to_string(),
            Some(BackendKind::Vulkan) => "vulkan".to_string(),
            Some(BackendKind::Dx12) => "dx12".to_string(),
            Some(BackendKind::Other) => "other".to_string(),
            None => "headless".to_string(),
        }
    }

    pub fn root_scene_node(&self) -> u64 {
        self.scene.root_scene_node().to_u64()
    }

    pub fn create_child_scene_node(
        &mut self,
        parent_raw: u64,
        name: String,
    ) -> Result<u64, JsValue> {
        self.enforce_live_node_cap(1)?;
        let parent = NodeHandle::from_u64(parent_raw);
        self.scene
            .create_scene_node(parent, name)
            .map(NodeHandle::to_u64)
            .map_err(|err| JsValue::from_str(&err.to_string()))
    }

    /// Validates the entire batch (including generations) before writing local TRS.
    pub fn set_node_transforms(
        &mut self,
        handles: &[u64],
        transforms: &[f32],
    ) -> Result<(), JsValue> {
        self.scene
            .nodes_mut()
            .set_transforms(handles, transforms)
            .map_err(|err| JsValue::from_str(&err.to_string()))
    }

    /// Sparse property columns keyed by generational entity handles. An
    /// empty column leaves the corresponding property unchanged.
    pub fn update_instances(
        &mut self,
        handles: &[u64],
        transforms: &[f32],
        euler: bool,
        materials: &[u32],
        visibility: &[u8],
    ) -> Result<u32, JsValue> {
        if materials
            .iter()
            .any(|&id| self.material_alive.get(id as usize) != Some(&true))
        {
            return Err(JsValue::from_str("invalid or released instance material"));
        }
        self.scene
            .update_instances(handles, transforms, euler, materials, visibility)
            .map(|count| count as u32)
            .map_err(JsValue::from_str)
    }

    /// Changed draw rows, actual instance buffer bytes and GPU write calls.
    pub fn instance_upload_stats(&self) -> Vec<u32> {
        self.renderer
            .as_ref()
            .and_then(PbrRenderer::instance_upload_stats)
            .unwrap_or_default()
            .to_vec()
    }

    /// Enable bounded on-device relocation of byte-identical instance rows.
    pub fn set_instance_relocation(&mut self, enabled: bool) -> bool {
        self.renderer
            .as_mut()
            .is_some_and(|renderer| renderer.set_instance_relocation(enabled))
    }

    /// Rows relocated, bytes copied on-device and copy command count.
    pub fn instance_copy_stats(&self) -> Vec<u32> {
        self.renderer
            .as_ref()
            .map(PbrRenderer::instance_copy_stats)
            .unwrap_or_default()
            .to_vec()
    }

    /// Scalar status for hot single-component edits. Avoid a short-lived
    /// multi-value JS result for every successful transform assignment.
    pub fn try_set_node_component(
        &mut self,
        node_raw: u64,
        column: u32,
        x: f32,
        y: f32,
        z: f32,
    ) -> bool {
        let node = NodeHandle::from_u64(node_raw);
        let nodes = self.scene.nodes_mut();
        match column {
            0 => nodes.set_position(node, Vec3::new(x, y, z)),
            1 => nodes.set_rotation(node, Quat::from_euler(EulerRot::YXZ, y, x, z)),
            2 => nodes.set_scale(node, Vec3::new(x, y, z)),
            _ => return false,
        }
        .is_ok()
    }

    pub fn set_node_position(
        &mut self,
        node_raw: u64,
        x: f32,
        y: f32,
        z: f32,
    ) -> Result<(), JsValue> {
        let handle = NodeHandle::from_u64(node_raw);
        self.scene
            .nodes_mut()
            .set_position(handle, Vec3::new(x, y, z))
            .map_err(|err| JsValue::from_str(&err.to_string()))
    }

    pub fn translate_node(
        &mut self,
        node_raw: u64,
        dx: f32,
        dy: f32,
        dz: f32,
    ) -> Result<(), JsValue> {
        let handle = NodeHandle::from_u64(node_raw);
        self.scene
            .nodes_mut()
            .translate(handle, Vec3::new(dx, dy, dz))
            .map_err(|err| JsValue::from_str(&err.to_string()))
    }

    pub fn set_node_rotation_euler(
        &mut self,
        node_raw: u64,
        pitch_rad: f32,
        yaw_rad: f32,
        roll_rad: f32,
    ) -> Result<(), JsValue> {
        let handle = NodeHandle::from_u64(node_raw);
        let quat = Quat::from_euler(EulerRot::YXZ, yaw_rad, pitch_rad, roll_rad);
        self.scene
            .nodes_mut()
            .set_rotation(handle, quat)
            .map_err(|err| JsValue::from_str(&err.to_string()))
    }

    pub fn set_node_scale(
        &mut self,
        node_raw: u64,
        sx: f32,
        sy: f32,
        sz: f32,
    ) -> Result<(), JsValue> {
        let handle = NodeHandle::from_u64(node_raw);
        self.scene
            .nodes_mut()
            .set_scale(handle, Vec3::new(sx, sy, sz))
            .map_err(|err| JsValue::from_str(&err.to_string()))
    }

    pub fn set_camera_position(&mut self, x: f32, y: f32, z: f32) {
        if let Some(cam) = self.scene.active_camera_mut() {
            cam.position = Vec3::new(x, y, z);
        }
    }

    pub fn set_camera_target(&mut self, x: f32, y: f32, z: f32) {
        if let Some(cam) = self.scene.active_camera_mut() {
            cam.target = Vec3::new(x, y, z);
        }
    }

    /// Vertical FOV in radians, positive near/far distances, and optical axis shift in NDC.
    pub fn set_camera_perspective(
        &mut self,
        fov_y_radians: f32,
        z_near: f32,
        z_far: f32,
        shift_x: f32,
        shift_y: f32,
    ) -> bool {
        let aspect = self.width as f32 / self.height as f32;
        self.scene.active_camera_mut().is_some_and(|camera| {
            if matches!(
                camera.projection,
                ogre_core::ProjectionType::Orthographic { .. }
            ) {
                let mut lens = ogre_core::Camera::new_perspective("", aspect);
                if !lens.set_perspective(fov_y_radians, z_near, z_far, [shift_x, shift_y]) {
                    return false;
                }
                camera.projection = lens.projection;
                return true;
            }
            camera.set_perspective(fov_y_radians, z_near, z_far, [shift_x, shift_y])
        })
    }

    /// Atomically replace up to MAX_LIGHTS packed directional or point lights.
    pub fn set_lights_packed(&mut self, data: &[f32]) -> bool {
        data.len() <= ogre_render::MAX_LIGHTS * 8 && self.scene.set_lights_packed(data)
    }

    pub fn set_ambient_light(&mut self, r: f32, g: f32, b: f32) -> bool {
        let color = Vec3::new(r, g, b);
        if !color.is_finite() || color.min_element() < 0.0 {
            return false;
        }
        self.scene.set_ambient_light(color);
        true
    }

    pub fn set_clear_color(&mut self, r: f64, g: f64, b: f64, a: f64) {
        if let Some(renderer) = &mut self.renderer {
            renderer.set_clear_color(r, g, b, a);
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn set_compositor_params(
        &mut self,
        shadows_enabled: bool,
        tone_mapping_enabled: bool,
        exposure: f32,
        bloom_intensity: f32,
        fxaa_enabled: bool,
        ibl_intensity: f32,
        environment_preset: u32,
    ) {
        let safe_clamp = |v: f32, lo: f32, hi: f32, default: f32| {
            if v.is_finite() {
                v.clamp(lo, hi)
            } else {
                default
            }
        };
        self.compositor = CompositorConfig {
            shadows_enabled,
            tone_mapping_enabled,
            exposure: safe_clamp(exposure, 0.1, 4.0, 1.15),
            bloom_intensity: safe_clamp(bloom_intensity, 0.0, 2.0, 0.22),
            fxaa_enabled,
            ibl_intensity: safe_clamp(ibl_intensity, 0.0, 2.0, 0.35),
            environment: EnvironmentPreset::from_u32(environment_preset),
            ..self.compositor
        };
        if let Some(renderer) = &mut self.renderer {
            renderer.set_compositor(self.compositor);
        }
    }

    /// Configures v1.2+ compositor extensions (HDRI Skybox background & optional MSAA 4x).
    pub fn set_compositor_v2(
        &mut self,
        skybox_enabled: bool,
        skybox_roughness: f32,
        msaa_samples: u32,
    ) {
        self.compositor.skybox_enabled = skybox_enabled;
        self.compositor.skybox_roughness = if skybox_roughness.is_finite() {
            skybox_roughness.clamp(0.0, 1.0)
        } else {
            0.15
        };
        self.compositor.msaa_samples = if msaa_samples >= 4 { 4 } else { 1 };
        if let Some(renderer) = &mut self.renderer {
            renderer.set_compositor(self.compositor);
        }
    }

    pub fn set_shadow_receiver_culling(&mut self, enabled: bool) -> bool {
        let Some(r) = &mut self.renderer else {
            return false;
        };
        r.set_shadow_receiver_culling(enabled);
        true
    }

    pub fn set_scene_reuse(&mut self, enabled: bool) -> bool {
        let Some(r) = &mut self.renderer else {
            return false;
        };
        r.set_scene_reuse(enabled);
        true
    }

    pub fn last_scene_reused(&self) -> bool {
        self.renderer
            .as_ref()
            .is_some_and(PbrRenderer::last_scene_reused)
    }

    /// 0 adaptive, 1 direct, 2 shadow cascades only, 3 main and shadow.
    pub fn set_bundle_policy(&mut self, mode: u32) -> bool {
        use ogre_render::pipeline::BundlePolicy;
        let policy = match mode {
            0 => BundlePolicy::Adaptive,
            1 => BundlePolicy::Direct,
            2 => BundlePolicy::Shadows,
            3 => BundlePolicy::Full,
            _ => return false,
        };
        self.renderer
            .as_mut()
            .is_some_and(|r| r.set_bundle_policy(policy))
    }

    /// Enables or disables non-blocking GPU `TIMESTAMP_QUERY` pass profiling when supported.
    pub fn set_gpu_profiling_enabled(&mut self, enabled: bool) -> bool {
        self.renderer
            .as_mut()
            .is_some_and(|renderer| renderer.profile(enabled))
    }

    /// Returns the most recently resolved GPU pass timing sample as
    /// `[frame, pre_skin_ms, shadow_ms, scene_ms, post_ms]`, or an empty array when unavailable.
    pub fn gpu_timings(&mut self) -> Vec<f64> {
        self.renderer
            .as_mut()
            .and_then(|renderer| renderer.gpu_times())
            .map_or_else(Vec::new, |t| {
                vec![
                    t.frame as f64,
                    t.pre_skin_ms,
                    t.shadow_ms,
                    t.scene_ms,
                    t.post_ms,
                ]
            })
    }

    /// Latest GPU sample plus main, visibility, bloom, pre-skin recorded
    /// and skipped-frame count. An empty vector indicates no sample.
    pub fn gpu_profile(&mut self) -> Vec<f64> {
        self.renderer
            .as_mut()
            .and_then(PbrRenderer::gpu_profile)
            .map_or_else(Vec::new, profile_values)
    }

    /// Returns the active MSAA sample count (`1` or `4`) currently bound by the GPU renderer.
    pub fn active_msaa_samples(&self) -> u32 {
        self.renderer
            .as_ref()
            .map_or(1, |renderer| renderer.active_msaa_samples())
    }

    /// Uploads raw RGBA8 pixel bytes (e.g. from browser `createImageBitmap`) and returns its texture ID.
    pub fn upload_texture_rgba(
        &mut self,
        name: String,
        width: u32,
        height: u32,
        rgba_bytes: &[u8],
        srgb: bool,
    ) -> Result<u32, JsValue> {
        let expected = (width as usize)
            .checked_mul(height as usize)
            .and_then(|n| n.checked_mul(4))
            .ok_or_else(|| JsValue::from_str("RGBA texture dimensions overflow"))?;
        if width == 0 || height == 0 || rgba_bytes.len() < expected {
            return Err(JsValue::from_str(
                "invalid RGBA texture dimensions or byte length",
            ));
        }
        self.check_and_add_resident_bytes(expected, "uploaded RGBA texture")?;
        self.resident_decoded_texture_bytes =
            self.resident_decoded_texture_bytes.saturating_add(expected);
        let id = self.alloc_texture_slot(
            TextureData {
                name,
                width,
                height,
                format: if srgb {
                    TextureFormat::Rgba8UnormSrgb
                } else {
                    TextureFormat::Rgba8Unorm
                },
                bytes: rgba_bytes[..expected].to_vec(),
            },
            expected,
            expected,
        );
        Ok(id)
    }

    /// Binds texture IDs to a PBR material (`-1` leaves a slot unbound / default).
    pub fn bind_material_textures(
        &mut self,
        material_id: u32,
        albedo_tex: i32,
        normal_tex: i32,
        orm_tex: i32,
        emissive_tex: i32,
    ) -> Result<(), JsValue> {
        let idx = material_id as usize;
        if self.material_alive.get(idx) != Some(&true) {
            return Err(JsValue::from_str("invalid material_id"));
        }
        let mat = self
            .materials
            .get_mut(idx)
            .ok_or_else(|| JsValue::from_str("invalid material_id"))?;
        mat.base_color_texture = u32::try_from(albedo_tex).ok();
        mat.normal_texture = u32::try_from(normal_tex).ok();
        mat.metallic_roughness_texture = u32::try_from(orm_tex).ok();
        mat.occlusion_texture = u32::try_from(orm_tex).ok();
        mat.emissive_texture = u32::try_from(emissive_tex).ok();
        Ok(())
    }

    fn check_and_add_resident_bytes(&mut self, bytes: usize, label: &str) -> Result<(), JsValue> {
        let next = self
            .resident_asset_bytes
            .checked_add(bytes)
            .ok_or_else(|| JsValue::from_str("engine resident asset budget overflow"))?;
        if next > self.max_resident_asset_bytes {
            return Err(JsValue::from_str(&format!(
                "engine resident asset budget exceeded while loading {label} ({next} > {} bytes)",
                self.max_resident_asset_bytes
            )));
        }
        self.resident_asset_bytes = next;
        Ok(())
    }

    /// Configures the engine-wide cumulative resident asset budget (in bytes) enforced across repeated imports.
    pub fn set_resident_asset_budget_bytes(&mut self, max_bytes: u32) {
        self.max_resident_asset_bytes = max_bytes as usize;
    }

    /// Returns the currently accounted cumulative resident asset bytes in this engine instance.
    pub fn resident_asset_bytes(&self) -> u32 {
        self.resident_asset_bytes.min(u32::MAX as usize) as u32
    }

    /// Returns the currently resident decoded RGBA texture bytes held in live texture slots.
    pub fn resident_decoded_texture_bytes(&self) -> u32 {
        self.resident_decoded_texture_bytes.min(u32::MAX as usize) as u32
    }

    /// Returns the number of live (non-tombstoned) meshes in the CPU mesh pool.
    pub fn active_mesh_count(&self) -> u32 {
        self.mesh_alive.iter().filter(|&&alive| alive).count() as u32
    }

    /// Returns the number of live (non-tombstoned) materials in the CPU material pool.
    pub fn active_material_count(&self) -> u32 {
        self.material_alive.iter().filter(|&&alive| alive).count() as u32
    }

    /// Returns the number of live (non-tombstoned) textures in the CPU texture pool.
    pub fn active_texture_count(&self) -> u32 {
        self.texture_alive.iter().filter(|&&alive| alive).count() as u32
    }

    /// Parses classic OGRE binary `.mesh` bytes and appends submeshes, returning count added.
    pub fn load_ogre_binary_mesh(&mut self, bytes: &[u8]) -> Result<u32, JsValue> {
        let parsed =
            parse_ogre_binary_mesh(bytes).map_err(|err| JsValue::from_str(&err.to_string()))?;
        let footprint: usize = parsed.iter().map(mesh_accounted_bytes).sum();
        self.check_and_add_resident_bytes(footprint, "OGRE binary mesh")?;
        let count = parsed.len() as u32;
        for mesh in parsed {
            self.alloc_mesh_slot(mesh);
        }
        Ok(count)
    }

    pub fn create_entity_and_attach(
        &mut self,
        name: String,
        mesh_id: u32,
        material_id: u32,
        node_raw: u64,
    ) -> Result<u64, JsValue> {
        let node = NodeHandle::from_u64(node_raw);
        if !self.scene.nodes().is_valid(node)
            || self.mesh_alive.get(mesh_id as usize) != Some(&true)
        {
            return Err(JsValue::from_str("invalid or expired scene node or mesh"));
        }
        let entity = self
            .scene
            .create_entity(name, MeshId(mesh_id), MaterialId(material_id));
        self.scene
            .attach_entity_to_node(entity, node)
            .map_err(|err| JsValue::from_str(&err.to_string()))?;
        Ok(entity.to_u64())
    }

    pub fn set_entity_material(
        &mut self,
        entity_raw: u64,
        material_id: u32,
    ) -> Result<(), JsValue> {
        let handle = EntityHandle::from_u64(entity_raw);
        self.scene
            .set_entity_material(handle, MaterialId(material_id))
            .map_err(|err| JsValue::from_str(&err.to_string()))
    }

    /// Parses classic OGRE `.material` script and appends PBR materials (binds panel normal map by default).
    pub fn load_ogre_material_script(&mut self, script: &str) -> Result<u32, JsValue> {
        let mut parsed = parse_ogre_material_script(script)
            .map_err(|err| JsValue::from_str(&err.to_string()))?;
        let footprint: usize = parsed.iter().map(material_accounted_bytes).sum();
        self.check_and_add_resident_bytes(footprint, "OGRE material script")?;
        for mat in &mut parsed {
            if mat.source_texture_uri.is_some() && mat.base_color_texture.is_none() {
                mat.base_color_texture = Some(0);
            }
            if mat.normal_texture.is_none() {
                mat.normal_texture = Some(1);
            }
        }
        let count = parsed.len() as u32;
        for mat in parsed {
            self.alloc_material_slot(mat);
        }
        Ok(count)
    }

    /// Parses classic OGRE `.mesh.xml` and appends submeshes, returning count added.
    pub fn load_ogre_mesh_xml(&mut self, xml: &str) -> Result<u32, JsValue> {
        let parsed = parse_ogre_mesh_xml(xml).map_err(|err| JsValue::from_str(&err.to_string()))?;
        let footprint: usize = parsed.iter().map(mesh_accounted_bytes).sum();
        self.check_and_add_resident_bytes(footprint, "OGRE mesh XML")?;
        let count = parsed.len() as u32;
        for mesh in parsed {
            self.alloc_mesh_slot(mesh);
        }
        Ok(count)
    }

    /// Parses classic OGRE DotScene (`.scene`) XML and instantiates its node hierarchy under `parent_raw`.
    pub fn load_ogre_dotscene_xml(&mut self, parent_raw: u64, xml: &str) -> Result<u32, JsValue> {
        let dot = parse_ogre_dotscene(xml).map_err(|err| JsValue::from_str(&err.to_string()))?;
        self.enforce_live_node_cap(dot.nodes.len())?;
        let base_parent = NodeHandle::from_u64(parent_raw);
        let mut created_handles: Vec<NodeHandle> = Vec::with_capacity(dot.nodes.len());

        for node_def in &dot.nodes {
            let parent_handle = node_def
                .parent
                .and_then(|p_idx| created_handles.get(p_idx).copied())
                .unwrap_or(base_parent);
            let h = self
                .scene
                .create_scene_node(parent_handle, node_def.name.clone())
                .map_err(|err| JsValue::from_str(&err.to_string()))?;
            let _ = self
                .scene
                .nodes_mut()
                .set_position(h, Vec3::from_array(node_def.position));
            let _ = self
                .scene
                .nodes_mut()
                .set_rotation(h, Quat::from_array(node_def.rotation));
            let _ = self
                .scene
                .nodes_mut()
                .set_scale(h, Vec3::from_array(node_def.scale));

            for ent in &node_def.entities {
                let mat_id = ent
                    .material_name
                    .as_deref()
                    .and_then(|m_name| {
                        self.materials
                            .iter()
                            .enumerate()
                            .position(|(i, m)| self.material_alive[i] && m.name == m_name)
                    })
                    .unwrap_or(0) as u32;
                let e = self
                    .scene
                    .create_entity(ent.name.clone(), MeshId(0), MaterialId(mat_id));
                let _ = self.scene.attach_entity_to_node(e, h);
            }
            created_handles.push(h);
        }

        Ok(created_handles.len() as u32)
    }

    /// Loads a `.glb` / embedded `.gltf` asset and instantiates its full node hierarchy under `parent_raw`.
    pub fn load_gltf_bytes(&mut self, bytes: &[u8]) -> Result<u32, JsValue> {
        let root = self.scene.root_scene_node().to_u64();
        self.instantiate_gltf_bytes(root, bytes)
    }

    pub fn instantiate_gltf_bytes(
        &mut self,
        parent_raw: u64,
        bytes: &[u8],
    ) -> Result<u32, JsValue> {
        // Never reuse an import identity, even if its resources have all been reclaimed.
        let import_id = self.next_gltf_import_id;
        let next_import_id = import_id
            .checked_add(1)
            .ok_or_else(|| JsValue::from_str("glTF import identity exhausted"))?;
        let base_parent = NodeHandle::from_u64(parent_raw);
        // Validate parent handle upfront so failed calls leave zero partial meshes/textures/nodes.
        self.scene
            .nodes()
            .world_matrix(base_parent)
            .map_err(|err| JsValue::from_str(&err.to_string()))?;

        // Enforce combined parse + resident byte budget BEFORE parsing allocates oversized payloads.
        let remaining_budget = self
            .max_resident_asset_bytes
            .saturating_sub(self.resident_asset_bytes);
        let mut asset = load_gltf_from_slice_with_budget(bytes, remaining_budget)
            .map_err(|err| JsValue::from_str(&err.to_string()))?;
        for (idx, node_def) in asset.nodes.iter().enumerate() {
            if let Some(p) = node_def.parent {
                if p >= idx {
                    return Err(JsValue::from_str(
                        "glTF node list is not topologically parent-first",
                    ));
                }
            }
        }

        // Enforce engine-wide live node and skeleton caps BEFORE mutating any pools or scene state.
        self.enforce_live_node_cap(asset.nodes.len())?;
        let active_skeletons = self.skeletons.iter().filter(|s| s.is_some()).count();
        if active_skeletons
            .checked_add(asset.skeletons.len())
            .is_none_or(|n| n > MAX_ENGINE_LIVE_SKELETONS)
        {
            return Err(JsValue::from_str(&format!(
                "engine live skeleton limit exceeded ({} + {} > {MAX_ENGINE_LIVE_SKELETONS})",
                active_skeletons,
                asset.skeletons.len()
            )));
        }

        // Compute exact per-resource byte footprints so partial/full rollback decrements
        // ONLY the bytes of resources genuinely freed.
        let mesh_byte_list: Vec<usize> = asset.meshes.iter().map(mesh_accounted_bytes).collect();
        let mat_byte_list: Vec<usize> = asset
            .materials
            .iter()
            .map(material_accounted_bytes)
            .collect();
        let img_byte_list: Vec<usize> = asset.images.iter().map(image_accounted_bytes).collect();
        let skel_byte_list: Vec<usize> = asset
            .skeletons
            .iter()
            .zip(asset.skin_animations.iter())
            .map(|(s, c)| skeleton_accounted_bytes(s, c))
            .collect();

        let resource_sum = mesh_byte_list
            .iter()
            .chain(mat_byte_list.iter())
            .chain(img_byte_list.iter())
            .chain(skel_byte_list.iter())
            .copied()
            .fold(0usize, usize::saturating_add);
        let total_accounted = asset.estimated_decoded_bytes.max(resource_sum);
        let overhead_bytes = total_accounted.saturating_sub(resource_sum);

        self.check_and_add_resident_bytes(total_accounted, "glTF asset")?;

        let mesh_count = asset.meshes.len() as u32;

        // Reserve 1x1 placeholder textures for embedded glTF images so JS can decode them
        // asynchronously via `createImageBitmap` and call `replace_texture_rgba` with exact sRGB/linear format.
        let mut assigned_tex_ids: Vec<u32> = Vec::with_capacity(asset.images.len());
        for (img, img_bytes) in asset.images.into_iter().zip(img_byte_list) {
            let tex_id = self.alloc_texture_slot(
                TextureData {
                    name: img.name,
                    width: 1,
                    height: 1,
                    format: if img.srgb {
                        TextureFormat::Rgba8UnormSrgb
                    } else {
                        TextureFormat::Rgba8Unorm
                    },
                    bytes: vec![255, 255, 255, 255],
                },
                img_bytes,
                0,
            );
            assigned_tex_ids.push(tex_id);
            if !img.bytes.is_empty() {
                self.pending_embedded_images
                    .push((tex_id, img.mime_type, img.srgb, img.bytes));
            }
        }

        let remap_tex = |slot: &mut Option<u32>| {
            if let Some(local_idx) = *slot {
                *slot = assigned_tex_ids.get(local_idx as usize).copied();
            }
        };
        for mat in &mut asset.materials {
            remap_tex(&mut mat.base_color_texture);
            remap_tex(&mut mat.normal_texture);
            remap_tex(&mut mat.metallic_roughness_texture);
            remap_tex(&mut mat.occlusion_texture);
            remap_tex(&mut mat.emissive_texture);
        }

        // Compute the local rest bounds once per primitive, shared by all node instances.
        let mut assigned_meshes = Vec::with_capacity(asset.meshes.len());
        let mut owned_meshes: Vec<(u32, usize)> = Vec::with_capacity(asset.meshes.len());
        for (mesh, bytes_est) in asset.meshes.into_iter().zip(mesh_byte_list) {
            let bounds = Aabb::from_positions(mesh.vertices.iter().map(|v| v.position));
            let mesh_id = self.alloc_mesh_slot(mesh);
            assigned_meshes.push((mesh_id, bounds));
            owned_meshes.push((mesh_id, bytes_est));
        }

        let mut assigned_mat_ids: Vec<u32> = Vec::with_capacity(asset.materials.len());
        let mut owned_materials: Vec<(u32, usize)> = Vec::with_capacity(asset.materials.len());
        for (mat, bytes_est) in asset.materials.into_iter().zip(mat_byte_list) {
            let mat_id = self.alloc_material_slot(mat);
            assigned_mat_ids.push(mat_id);
            owned_materials.push((mat_id, bytes_est));
        }

        // Register each skeleton into its own dynamic GPU skin slot (`1..N`) with its isolated clips.
        let mut assigned_skin_slots: Vec<u32> = Vec::with_capacity(asset.skeletons.len());
        let mut owned_skeletons: Vec<(u32, usize)> = Vec::with_capacity(asset.skeletons.len());
        for ((skel, clips), bytes_est) in asset
            .skeletons
            .into_iter()
            .zip(asset.skin_animations)
            .zip(skel_byte_list)
        {
            let mut player = AnimationPlayer::default();
            if !clips.is_empty() {
                player.play(0, true);
            }
            let skin_slot = self.alloc_skeleton_slot(skel, clips, player)?;
            assigned_skin_slots.push(skin_slot);
            owned_skeletons.push((skin_slot, bytes_est));
        }

        let mut node_handles: Vec<NodeHandle> = Vec::with_capacity(asset.nodes.len());
        self.last_gltf_spawned_roots.clear();
        for node_def in &asset.nodes {
            let parent = match node_def.parent {
                Some(p) => *node_handles.get(p).ok_or_else(|| {
                    JsValue::from_str("glTF parent node handle missing during instantiation")
                })?,
                None => base_parent,
            };
            let h = self
                .scene
                .create_scene_node(parent, node_def.name.clone())
                .map_err(|err| JsValue::from_str(&err.to_string()))?;
            if node_def.parent.is_none() {
                self.last_gltf_spawned_roots.push(h);
            }
            let _ = self
                .scene
                .nodes_mut()
                .set_position(h, Vec3::from_array(node_def.translation));
            let _ = self
                .scene
                .nodes_mut()
                .set_rotation(h, Quat::from_array(node_def.rotation));
            let _ = self
                .scene
                .nodes_mut()
                .set_scale(h, Vec3::from_array(node_def.scale));

            for (m_idx, mat_idx) in node_def
                .mesh_indices
                .iter()
                .zip(node_def.material_indices.iter())
            {
                let Some(&(mesh_id, bounds)) = assigned_meshes.get(*m_idx) else {
                    continue;
                };
                let Some(&mat_id) = assigned_mat_ids.get(*mat_idx) else {
                    continue;
                };
                let e = self.scene.create_entity_with_bounds(
                    format!("{}_Ent_{m_idx}", node_def.name),
                    MeshId(mesh_id),
                    MaterialId(mat_id),
                    bounds,
                );
                if let Some(s_idx) = node_def.skin_index {
                    if let Some(&skin_slot) = assigned_skin_slots.get(s_idx) {
                        let _ = self.scene.set_entity_skin(e, Some(skin_slot));
                    }
                }
                let _ = self.scene.attach_entity_to_node(e, h);
            }
            node_handles.push(h);
        }

        self.next_gltf_import_id = next_import_id;
        self.last_gltf_import_id = import_id;
        self.gltf_imports.insert(
            import_id,
            GltfImportRecord {
                nodes: node_handles,
                meshes: owned_meshes,
                materials: owned_materials,
                textures: assigned_tex_ids,
                skeletons: owned_skeletons,
                overhead_bytes,
            },
        );

        Ok(mesh_count)
    }

    pub fn pending_embedded_image_count(&self) -> u32 {
        self.pending_embedded_images.len() as u32
    }

    pub fn pending_embedded_image_meta(&self, index: u32) -> String {
        if let Some((tex_id, mime, srgb, _)) = self.pending_embedded_images.get(index as usize) {
            format!("{tex_id}|{mime}|{}", if *srgb { 1 } else { 0 })
        } else {
            String::new()
        }
    }

    pub fn pending_embedded_image_bytes(&self, index: u32) -> Vec<u8> {
        self.pending_embedded_images
            .get(index as usize)
            .map(|(_, _, _, b)| b.clone())
            .unwrap_or_default()
    }

    pub fn clear_pending_embedded_images(&mut self) {
        self.pending_embedded_images.clear();
    }

    /// Synchronously drains the top-level node handles spawned by the most recent `instantiate_gltf_bytes`
    /// call so callers can inspect or manage spawned root handles.
    pub fn take_last_gltf_spawned_root_nodes(&mut self) -> Vec<u64> {
        self.last_gltf_spawned_roots
            .drain(..)
            .map(NodeHandle::to_u64)
            .collect()
    }

    /// Synchronously drains the stable import ID produced by the most recent `instantiate_gltf_bytes`
    /// call (including 0-root glTF assets) for exact ownership-tracked rollback via `rollback_gltf_import`.
    pub fn take_last_gltf_import_id(&mut self) -> u64 {
        let id = self.last_gltf_import_id;
        self.last_gltf_import_id = 0;
        id
    }

    fn reclaim_gltf_import_record(&mut self, record: GltfImportRecord) -> u32 {
        let mut reclaimed_objects = 0u32;
        for node_handle in &record.nodes {
            if self.scene.nodes().is_valid(*node_handle) {
                reclaimed_objects = reclaimed_objects.saturating_add(
                    self.scene.destroy_node_subtree(*node_handle).unwrap_or(0) as u32,
                );
            }
        }

        // Gather all resources still referenced by live scene entities, particles, or other active imports.
        let (mut live_meshes, mut live_materials, mut live_skins) =
            self.scene.live_resource_references();
        if !self.particles.is_empty() {
            live_meshes.insert(0);
            for (_, mat_id) in &self.particles {
                live_materials.insert(*mat_id);
            }
        }
        let mut live_import_textures: HashSet<u32> = HashSet::new();
        for other in self.gltf_imports.values() {
            for &(m_id, _) in &other.meshes {
                live_meshes.insert(m_id);
            }
            for &(mat_id, _) in &other.materials {
                live_materials.insert(mat_id);
            }
            for &tex_id in &other.textures {
                live_import_textures.insert(tex_id);
            }
            for &(skin_slot, _) in &other.skeletons {
                live_skins.insert(skin_slot);
            }
        }

        let mut reclaimed_bytes = record.overhead_bytes;

        for (mesh_id, bytes_est) in record.meshes {
            let idx = mesh_id as usize;
            if idx >= BUILTIN_MESH_COUNT
                && self.mesh_alive.get(idx) == Some(&true)
                && !live_meshes.contains(&mesh_id)
            {
                self.meshes[idx] = MeshData {
                    name: String::new(),
                    vertices: Vec::new(),
                    indices: Vec::new(),
                    morph_targets: Vec::new(),
                    tangents: Vec::new(),
                };
                self.mesh_alive[idx] = false;
                if let Some(renderer) = &mut self.renderer {
                    renderer.unload_mesh(mesh_id);
                }
                reclaimed_bytes = reclaimed_bytes.saturating_add(bytes_est);
                reclaimed_objects = reclaimed_objects.saturating_add(1);
            }
        }

        for (mat_id, bytes_est) in record.materials {
            let idx = mat_id as usize;
            if idx >= BUILTIN_MATERIAL_COUNT
                && self.material_alive.get(idx) == Some(&true)
                && !live_materials.contains(&mat_id)
            {
                self.materials[idx] = PbrMaterial {
                    name: String::new(),
                    ..PbrMaterial::default()
                };
                self.material_alive[idx] = false;
                reclaimed_bytes = reclaimed_bytes.saturating_add(bytes_est);
                reclaimed_objects = reclaimed_objects.saturating_add(1);
            }
        }

        // Compute textures still referenced by any remaining live material (or other active import).
        let mut live_textures = live_import_textures;
        for (i, mat) in self.materials.iter().enumerate() {
            if !self.material_alive[i] {
                continue;
            }
            for t in [
                mat.base_color_texture,
                mat.normal_texture,
                mat.metallic_roughness_texture,
                mat.occlusion_texture,
                mat.emissive_texture,
            ]
            .into_iter()
            .flatten()
            {
                live_textures.insert(t);
            }
        }

        let mut freed_tex_ids: HashSet<u32> = HashSet::new();
        for tex_id in record.textures {
            let idx = tex_id as usize;
            if idx >= BUILTIN_TEXTURE_COUNT
                && self.texture_alive.get(idx) == Some(&true)
                && !live_textures.contains(&tex_id)
            {
                self.textures[idx] = TextureData {
                    name: String::new(),
                    width: 0,
                    height: 0,
                    format: TextureFormat::Rgba8Unorm,
                    bytes: Vec::new(),
                };
                self.texture_alive[idx] = false;
                if let Some(renderer) = &mut self.renderer {
                    renderer.unload_texture(tex_id);
                }
                let accounted = self.texture_accounted_bytes[idx];
                let decoded_rgba = self.texture_decoded_rgba_bytes[idx];
                self.texture_accounted_bytes[idx] = 0;
                self.texture_decoded_rgba_bytes[idx] = 0;
                reclaimed_bytes = reclaimed_bytes.saturating_add(accounted);
                self.resident_decoded_texture_bytes = self
                    .resident_decoded_texture_bytes
                    .saturating_sub(decoded_rgba);
                freed_tex_ids.insert(tex_id);
                reclaimed_objects = reclaimed_objects.saturating_add(1);
            }
        }
        if !freed_tex_ids.is_empty() {
            self.pending_embedded_images
                .retain(|(tex_id, _, _, _)| !freed_tex_ids.contains(tex_id));
        }

        for (skin_slot, bytes_est) in record.skeletons {
            if let Some(slot_idx) = skin_slot.checked_sub(1).map(|v| v as usize) {
                if self.skeletons.get(slot_idx).is_some_and(Option::is_some)
                    && !live_skins.contains(&skin_slot)
                {
                    self.skeletons[slot_idx] = None;
                    reclaimed_bytes = reclaimed_bytes.saturating_add(bytes_est);
                    reclaimed_objects = reclaimed_objects.saturating_add(1);
                }
            }
        }

        self.resident_asset_bytes = self.resident_asset_bytes.saturating_sub(reclaimed_bytes);
        self.pop_trailing_tombstones();
        self.gc_unused_gpu_resources();
        reclaimed_objects
    }

    /// Fully rolls back an owned glTF import (destroying all imported nodes/entities even if
    /// reparented, nested, or 0-root, and reclaiming all unreferenced CPU/GPU meshes, materials,
    /// textures, skeletons, and exact resident byte accounting while preserving live sibling IDs).
    pub fn rollback_gltf_import(&mut self, import_id: u64) -> u32 {
        let Some(record) = self.gltf_imports.remove(&import_id) else {
            return 0;
        };
        if self.last_gltf_import_id == import_id {
            self.last_gltf_import_id = 0;
        }
        let mut reclaimed = self.reclaim_gltf_import_record(record);
        // If destroying this import's nodes also destroyed nested child imports, reclaim them too.
        reclaimed = reclaimed.saturating_add(self.reclaim_dead_node_imports());
        reclaimed
    }

    fn reclaim_dead_node_imports(&mut self) -> u32 {
        let dead_ids: Vec<u64> = self
            .gltf_imports
            .iter()
            .filter(|(_, rec)| {
                !rec.nodes.is_empty() && rec.nodes.iter().all(|&h| !self.scene.nodes().is_valid(h))
            })
            .map(|(&id, _)| id)
            .collect();
        let mut reclaimed = 0u32;
        for id in dead_ids {
            if let Some(rec) = self.gltf_imports.remove(&id) {
                reclaimed = reclaimed.saturating_add(self.reclaim_gltf_import_record(rec));
            }
        }
        reclaimed
    }

    /// Destroys a scene node and its entire descendant subtree (including attached entities).
    /// Also reclaims any owned glTF imports whose entire node set has become destroyed (including
    /// imports nested under an ancestor node or reparented before deletion), subtracting ONLY
    /// bytes of resources actually freed from CPU pools and skeletons.
    pub fn destroy_node_subtree(&mut self, node_raw: u64) -> u32 {
        let handle = NodeHandle::from_u64(node_raw);
        let removed = self.scene.destroy_node_subtree(handle).unwrap_or(0) as u32;
        if removed > 0 {
            self.reclaim_dead_node_imports();
            self.gc_unused_gpu_resources();
        }
        removed
    }

    /// Replaces a glTF embedded placeholder only while the importing transaction still owns it.
    /// Numeric texture slots can be reused after rollback, so delayed browser decoders must
    /// provide their original import identity. The validation and write happen in one Rust call.
    pub fn replace_gltf_import_texture_rgba(
        &mut self,
        import_id: u64,
        texture_id: u32,
        width: u32,
        height: u32,
        rgba_bytes: &[u8],
        srgb: bool,
    ) -> Result<(), JsValue> {
        let owns_texture = self
            .gltf_imports
            .get(&import_id)
            .is_some_and(|record| record.textures.contains(&texture_id));
        if !owns_texture {
            return Err(JsValue::from_str(
                "glTF texture loading aborted: import no longer owns texture_id",
            ));
        }
        self.replace_texture_rgba(texture_id, width, height, rgba_bytes, srgb)
    }

    /// Replaces an existing texture slot with decoded RGBA8 pixels.
    /// For asynchronous glTF decoding use the import-scoped replacement instead.
    pub fn replace_texture_rgba(
        &mut self,
        texture_id: u32,
        width: u32,
        height: u32,
        rgba_bytes: &[u8],
        srgb: bool,
    ) -> Result<(), JsValue> {
        let expected = (width as usize)
            .checked_mul(height as usize)
            .and_then(|n| n.checked_mul(4))
            .ok_or_else(|| JsValue::from_str("RGBA texture dimensions overflow"))?;
        if width == 0 || height == 0 || rgba_bytes.len() < expected {
            return Err(JsValue::from_str(
                "invalid RGBA texture dimensions or byte length",
            ));
        }
        let idx = texture_id as usize;
        if self.texture_alive.get(idx) != Some(&true) {
            return Err(JsValue::from_str("invalid or freed texture_id"));
        }
        let prev_accounted = self.texture_accounted_bytes[idx];
        let prev_decoded = self.texture_decoded_rgba_bytes[idx];
        let added = expected.saturating_sub(prev_accounted);
        self.check_and_add_resident_bytes(added, "decoded RGBA texture")?;
        if prev_accounted > expected {
            self.resident_asset_bytes = self
                .resident_asset_bytes
                .saturating_sub(prev_accounted - expected);
        }
        self.texture_accounted_bytes[idx] = expected;
        self.texture_decoded_rgba_bytes[idx] = expected;
        if expected >= prev_decoded {
            self.resident_decoded_texture_bytes = self
                .resident_decoded_texture_bytes
                .saturating_add(expected - prev_decoded);
        } else {
            self.resident_decoded_texture_bytes = self
                .resident_decoded_texture_bytes
                .saturating_sub(prev_decoded - expected);
        }

        let slot = &mut self.textures[idx];
        slot.width = width;
        slot.height = height;
        slot.format = if srgb {
            TextureFormat::Rgba8UnormSrgb
        } else {
            TextureFormat::Rgba8Unorm
        };
        slot.bytes = rgba_bytes[..expected].to_vec();
        if let Some(renderer) = &mut self.renderer {
            renderer.upload_texture(texture_id, slot);
        }
        Ok(())
    }

    /// Controls whether an entity casts shadows in the CSM shadow pass.
    pub fn set_entity_cast_shadows(&mut self, entity_raw: u64, cast_shadows: bool) -> bool {
        let handle = EntityHandle::from_u64(entity_raw);
        self.scene
            .set_entity_cast_shadows(handle, cast_shadows)
            .is_ok()
    }

    /// Spawns a procedural 3-joint GPU-skinned articulated beam under `parent_raw` with its own
    /// independent GPU skin palette slot (`1..N`).
    pub fn spawn_skinned_beam(
        &mut self,
        parent_raw: u64,
        x: f32,
        y: f32,
        z: f32,
        material_id: u32,
    ) -> Result<u64, JsValue> {
        self.enforce_live_node_cap(1)?;
        let parent = NodeHandle::from_u64(parent_raw);
        let (skel, clips) = Skeleton::procedural_wave_rig();
        let clips = SkinAnimationTable::from_dense(clips);
        let mut player = AnimationPlayer::default();
        player.play(0, true);
        let skin_slot = self.alloc_skeleton_slot(skel, clips, player)?;
        let mesh_id = self.alloc_mesh_slot(MeshData::skinned_beam("ProceduralSkinnedBeam", 10));

        let node = self
            .scene
            .create_scene_node(parent, "SkinnedBeamNode")
            .map_err(|err| JsValue::from_str(&err.to_string()))?;
        let _ = self
            .scene
            .nodes_mut()
            .set_position(node, Vec3::new(x, y, z));
        let bounds = Aabb::new(Vec3::new(-0.9, 0.0, -0.5), Vec3::new(0.9, 2.5, 0.5));
        let entity = self.scene.create_entity_with_bounds(
            "SkinnedBeam",
            MeshId(mesh_id),
            MaterialId(material_id),
            bounds,
        );
        let _ = self.scene.set_entity_skin(entity, Some(skin_slot));
        self.scene
            .attach_entity_to_node(entity, node)
            .map_err(|err| JsValue::from_str(&err.to_string()))?;
        Ok(node.to_u64())
    }

    /// Switches or cross-fades to skeletal animation clip `clip_index` across active skeletons.
    pub fn play_animation(&mut self, clip_index: u32, blend_duration_sec: f32) -> bool {
        let idx = clip_index as usize;
        let mut switched = false;
        for (_, clips, player) in self.skeletons.iter_mut().flatten() {
            if idx < clips.slot_count() {
                if blend_duration_sec > 0.0 {
                    player.blend_to(idx, blend_duration_sec);
                } else {
                    player.play(idx, true);
                }
                switched = true;
            }
        }
        switched
    }

    /// Returns the number of active (non-tombstoned) GPU skeletons registered in this engine.
    pub fn skeleton_count(&self) -> u32 {
        self.skeletons.iter().filter(|s| s.is_some()).count() as u32
    }

    /// Switches or cross-fades a single skeleton (`skin_slot` is 1-based) to `clip_index`.
    pub fn play_skeleton_animation(
        &mut self,
        skin_slot: u32,
        clip_index: u32,
        blend_duration_sec: f32,
    ) -> bool {
        let Some(slot_idx) = skin_slot.checked_sub(1).map(|v| v as usize) else {
            return false;
        };
        let Some((_, clips, player)) = self.skeletons.get_mut(slot_idx).and_then(Option::as_mut)
        else {
            return false;
        };
        let idx = clip_index as usize;
        if idx >= clips.slot_count() {
            return false;
        }
        if blend_duration_sec > 0.0 {
            player.blend_to(idx, blend_duration_sec);
        } else {
            player.play(idx, true);
        }
        true
    }

    /// Advances all active skeletal animations by `dt_sec` and uploads each live skeleton's joint
    /// palette into its dedicated dynamic GPU skin slot (`1..N`). Tombstoned slots are skipped.
    pub fn step_animation(&mut self, dt_sec: f32) -> u32 {
        self.sample_animation(None, dt_sec, false)
    }

    /// Seek the active clips and upload the resulting skin palettes. An omitted slot selects
    /// all live skeletons. Return the number of joints sampled, or zero for an invalid slot/time.
    pub fn seek_animation(&mut self, time_sec: f32, skin_slot: Option<u32>) -> u32 {
        self.sample_animation(skin_slot, time_sec, true)
    }

    /// Copy the current joint transforms for diagnostics, in column-major order.
    pub fn skin_matrices(&self, skin_slot: u32) -> Vec<f32> {
        let Some((skel, clips, player)) = skin_slot
            .checked_sub(1)
            .and_then(|i| self.skeletons.get(i as usize))
            .and_then(Option::as_ref)
        else {
            return vec![];
        };
        player
            .evaluate_skin_matrices_sparse(skel, clips)
            .iter()
            .flat_map(|mat| mat.to_cols_array())
            .collect()
    }

    fn sample_animation(&mut self, skin_slot: Option<u32>, time: f32, absolute: bool) -> u32 {
        let mut total_joints = 0u32;
        for (i, slot) in self.skeletons.iter_mut().enumerate() {
            if skin_slot.is_some_and(|id| id != i as u32 + 1) {
                continue;
            }
            let Some((skel, clips, player)) = slot else {
                continue;
            };
            if absolute {
                if !player.seek(time) {
                    continue;
                }
            } else {
                player.advance_sparse(time, clips);
            }
            let mats = player.evaluate_skin_matrices_sparse(skel, clips);
            total_joints += mats.len() as u32;
            if let Some(renderer) = &mut self.renderer {
                renderer.update_skin_palette((i as u32) + 1, &mats);
            }
        }
        total_joints
    }

    /// Uploads a custom Radiance `.hdr` Equirectangular image into the Split-Sum IBL pipeline.
    pub fn load_hdr_environment(&mut self, bytes: &[u8]) -> Result<(), JsValue> {
        if let Some(renderer) = &mut self.renderer {
            renderer
                .load_hdr_environment(bytes)
                .map_err(|err| JsValue::from_str(&err.to_string()))
        } else {
            ogre_render::parse_radiance_hdr(bytes)
                .map(|_| ())
                .map_err(|err| JsValue::from_str(&err.to_string()))
        }
    }

    /// Decodes a KTX2 container buffer into the engine texture pool and returns its texture ID.
    pub fn load_ktx2_texture(&mut self, name: String, bytes: &[u8]) -> Result<u32, JsValue> {
        let tex = TextureData::from_ktx2_bytes(name, bytes)
            .map_err(|err| JsValue::from_str(&err.to_string()))?;
        let tex_bytes = tex.bytes.len();
        self.check_and_add_resident_bytes(tex_bytes, "KTX2 texture")?;
        let id = self.alloc_texture_slot(tex, tex_bytes, 0);
        Ok(id)
    }

    /// Casts a world-space picking ray from normalized screen coordinates (`[0, 1]`).
    /// Returns a structured JSON object `{"name":"...","entity":"<u64>","distance":<f32>}` on hit,
    /// or an empty string on miss, safely preserving arbitrary entity names (including `|`, quotes, Unicode).
    pub fn pick_entity_at_screen(&mut self, norm_x: f32, norm_y: f32) -> String {
        if let Some(hit) = self.scene.pick_entity_at_screen(norm_x, norm_y) {
            let dist = if hit.distance.is_finite() {
                hit.distance
            } else {
                0.0
            };
            format!(
                r#"{{"name":"{}","entity":"{}","distance":{:.6}}}"#,
                escape_json_str(&hit.name),
                hit.entity.to_u64(),
                dist
            )
        } else {
            String::new()
        }
    }

    /// Evaluates a single morph target weight on `mesh_id` and re-uploads deformed vertex buffers.
    pub fn set_mesh_morph_weight(&mut self, mesh_id: u32, weight: f32) -> bool {
        let idx = mesh_id as usize;
        if self.mesh_alive.get(idx) != Some(&true) {
            return false;
        }
        let Some(base) = self.meshes.get(idx) else {
            return false;
        };
        if let Some(renderer) = &mut self.renderer {
            renderer.update_morphed_mesh(mesh_id, base, &[weight]);
        }
        true
    }

    /// Runs GPU resource garbage collection, freeing GPU meshes/textures not currently referenced.
    pub fn gc_unused_gpu_resources(&mut self) -> u32 {
        let Some(renderer) = &mut self.renderer else {
            return 0;
        };
        let renderables = self.scene.collect_renderables();
        let mut active_meshes: std::collections::HashSet<u32> =
            renderables.iter().map(|r| r.mesh_id.0).collect();
        let mut active_materials: std::collections::HashSet<u32> =
            renderables.iter().map(|r| r.material_id.0).collect();
        if !self.particles.is_empty() {
            active_meshes.insert(0);
            for (_, mat_id) in &self.particles {
                active_materials.insert(*mat_id);
            }
        }
        let mut active_textures = std::collections::HashSet::new();
        for mat_id in active_materials {
            if let Some(mat) = self.materials.get(mat_id as usize) {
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

    /// Parses and applies a classic OGRE `.compositor` script directly to the active Compositor.
    pub fn load_ogre_compositor_script(&mut self, script: String) -> Result<String, JsValue> {
        let defs = parse_ogre_compositor_script(&script)
            .map_err(|err| JsValue::from_str(&err.to_string()))?;
        let first = defs
            .first()
            .ok_or_else(|| JsValue::from_str("no compositor block parsed"))?;
        let cfg = CompositorConfig::from_ogre_def(first);
        self.compositor = cfg;
        if let Some(renderer) = &mut self.renderer {
            renderer.set_compositor(cfg);
        }
        Ok(first.name.clone())
    }

    /// Parses a classic OGRE `.skeleton.xml` document and appends it into the skeleton pool.
    pub fn load_ogre_skeleton_xml(&mut self, xml: String) -> Result<u32, JsValue> {
        let (skel, anims) =
            parse_ogre_skeleton_xml(&xml).map_err(|err| JsValue::from_str(&err.to_string()))?;
        let count = skel.joints.len() as u32;
        let clips = SkinAnimationTable::from_dense(anims);
        let footprint = skeleton_accounted_bytes(&skel, &clips);
        self.check_and_add_resident_bytes(footprint, "OGRE skeleton XML")?;
        let mut player = AnimationPlayer::default();
        if !clips.is_empty() {
            player.play(0, true);
        }
        self.alloc_skeleton_slot(skel, clips, player)?;
        Ok(count)
    }

    /// Parses a classic OGRE `.particle` script and spawns an instanced GPU particle emitter.
    pub fn load_ogre_particle_script(
        &mut self,
        script: String,
        x: f32,
        y: f32,
        z: f32,
        material_id: u32,
    ) -> Result<u32, JsValue> {
        let defs = parse_ogre_particle_script(&script)
            .map_err(|err| JsValue::from_str(&err.to_string()))?;
        let count = defs.len() as u32;
        for def in defs {
            self.particles
                .push((ParticleSystem::new(def, Vec3::new(x, y, z)), material_id));
        }
        Ok(count)
    }

    /// Advances all active DOD particle systems by `dt_sec` and returns active particle count.
    pub fn step_particles(&mut self, dt_sec: f32) -> u32 {
        let mut total = 0u32;
        for (ps, _) in &mut self.particles {
            ps.step(dt_sec);
            total += ps.active_count() as u32;
        }
        total
    }

    /// Registers a dynamic rigid body on `node_raw` in the decoupled physics world.
    pub fn add_physics_body(&mut self, node_raw: u64, y: f32, half_height: f32) -> u32 {
        let handle = NodeHandle::from_u64(node_raw);
        let id = self.physics.add_body(RigidBodyDesc {
            node: handle,
            position: Vec3::new(0.0, y, 0.0),
            velocity: Vec3::ZERO,
            half_height,
            mass: 1.0,
            restitution: 0.65,
            is_static: false,
        });
        id as u32
    }

    /// Steps the physics world and synchronizes simulated transforms back into `SceneManager`.
    pub fn step_physics(&mut self, dt_sec: f32) {
        self.physics.step(dt_sec);
        self.physics.sync_to_scene(&mut self.scene);
    }

    /// Toggles world-space visual debug overlays (entity AABB wireframes and light gizmos).
    pub fn set_debug_draw_flags(&mut self, wireframe_aabb: bool, light_gizmos: bool) {
        if let Some(renderer) = &mut self.renderer {
            renderer.set_debug_flags(DebugDrawFlags {
                wireframe_aabb,
                light_gizmos,
            });
        }
    }

    /// Spawns a 3D grid of instanced cubes under `parent_raw` to demonstrate GPU Instancing batching.
    pub fn spawn_instanced_grid(
        &mut self,
        parent_raw: u64,
        side: u32,
        spacing: f32,
        material_id: u32,
    ) -> Result<u32, JsValue> {
        let parent = NodeHandle::from_u64(parent_raw);
        let side = side.clamp(1, 25);
        self.enforce_live_node_cap((side * side) as usize)?;
        let half = (side as f32 - 1.0) * 0.5;
        let mut spawned = 0u32;

        for z in 0..side {
            for x in 0..side {
                let n = self
                    .scene
                    .create_scene_node(parent, format!("InstCube_{x}_{z}"))
                    .map_err(|err| JsValue::from_str(&err.to_string()))?;
                let px = (x as f32 - half) * spacing;
                let pz = (z as f32 - half) * spacing;
                let py = -1.35 + ((x + z) % 3) as f32 * 0.08;
                let _ = self
                    .scene
                    .nodes_mut()
                    .set_position(n, Vec3::new(px, py, pz));
                let _ = self.scene.nodes_mut().set_scale(n, Vec3::splat(0.32));
                let e = self.scene.create_entity(
                    format!("InstEntity_{x}_{z}"),
                    MeshId(0),
                    MaterialId(material_id),
                );
                let _ = self.scene.attach_entity_to_node(e, n);
                spawned += 1;
            }
        }
        Ok(spawned)
    }

    pub fn material_count(&self) -> u32 {
        self.active_material_count()
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        self.width = width.max(1);
        self.height = height.max(1);
        let aspect = (self.width as f32) / (self.height as f32);
        self.scene.update_active_camera_aspect(aspect);
        if let Some(ogre_core::ProjectionType::Orthographic {
            left,
            right,
            top,
            bottom,
            ..
        }) = self
            .scene
            .active_camera_mut()
            .map(|cam| &mut cam.projection)
        {
            *right = (*top - *bottom) * 0.5 * aspect;
            *left = -*right;
        }
        if let Some(renderer) = &mut self.renderer {
            renderer.resize(self.width, self.height);
        }
    }

    /// Runs DOD scene graph propagation, frustum culling, instance batching, and GPU submission.
    /// Returns the number of instanced GPU draw calls submitted for this frame.
    pub fn step_frame(&mut self) -> Result<u32, JsValue> {
        // The last presented snapshot is immutable while acquiring and
        // submitting. Only stage edits into the queue until presentation.
        let mut rebuilt = if let Some(frame) = self
            .pick_frame
            .as_ref()
            .filter(|_| self.particles.is_empty())
        {
            self.scene
                .refresh_or_collect_visible_frame(&frame.rows, &mut self.changed_rows)
        } else {
            self.scene.update_scene_graph();
            Some(self.scene.collect_visible_renderables())
        };
        if let Some(visible) = &mut rebuilt {
            self.render_queue.build_batches(visible);
        } else {
            for &(row, world) in &self.changed_rows {
                self.render_queue.update_instance_world(row, world);
            }
        }

        // Append active DOD OGRE particle systems as single instanced GPU batches.
        for (ps, mat_id) in &self.particles {
            let mats = ps.collect_instance_matrices();
            self.render_queue
                .push_extra_instances(MeshId(0), MaterialId(*mat_id), &mats);
        }

        if let Some(renderer) = &mut self.renderer {
            let stats = renderer
                .render_instanced(
                    &self.scene,
                    self.render_queue.instances(),
                    self.render_queue.batches(),
                    &self.meshes,
                    &self.materials,
                    &self.textures,
                )
                .map_err(|err| {
                    self.scene.invalidate_visible_frame();
                    JsValue::from_str(&err.to_string())
                })?;
            self.last_stats = stats;
        } else {
            self.last_stats = FrameRenderStats {
                draw_calls: self.render_queue.batches().len() as u32,
                instance_count: self.render_queue.instances().len() as u32,
                culled_entities: self.scene.last_culling_stats().culled_entities as u32,
                debug_line_count: 0,
            };
        }
        if !self.last_frame_presented() {
            self.scene.invalidate_visible_frame();
        } else if let Some(visible) = rebuilt {
            self.pick_frame = self
                .scene
                .active_camera()
                .map(|camera| screen::Frame::new(camera, self.width, self.height, visible));
            if self.particles.is_empty() {
                self.scene.retain_visible_frame();
            } else {
                self.scene.invalidate_visible_frame();
            }
        } else if let Some(frame) = &mut self.pick_frame {
            frame.commit_transforms(self.width, self.height, &self.changed_rows);
        }
        Ok(self.last_stats.draw_calls)
    }

    pub fn active_node_count(&self) -> u32 {
        self.scene.nodes().active_node_count() as u32
    }

    pub fn scene_tree_text(&self, max_lines: u32) -> String {
        self.scene
            .nodes()
            .format_tree_summary(max_lines.clamp(1, 200) as usize)
    }

    /// False when the surface was reconfigured and no image was submitted.
    /// A headless step is complete once the CPU scene has been evaluated.
    pub fn last_frame_presented(&self) -> bool {
        self.renderer
            .as_ref()
            .is_none_or(PbrRenderer::last_frame_presented)
    }

    pub fn last_draw_calls(&self) -> u32 {
        self.last_stats.draw_calls
    }

    pub fn last_instance_count(&self) -> u32 {
        self.last_stats.instance_count
    }

    pub fn last_culled_count(&self) -> u32 {
        self.last_stats.culled_entities
    }
}

fn mesh_accounted_bytes(mesh: &MeshData) -> usize {
    let morph_bytes: usize = mesh
        .morph_targets
        .iter()
        .map(|mt| {
            mt.position_deltas
                .len()
                .saturating_mul(std::mem::size_of::<[f32; 3]>())
                .saturating_add(
                    mt.normal_deltas
                        .len()
                        .saturating_mul(std::mem::size_of::<[f32; 3]>()),
                )
        })
        .sum();
    std::mem::size_of::<MeshData>()
        .saturating_add(mesh.name.len())
        .saturating_add(
            mesh.vertices
                .len()
                .saturating_mul(std::mem::size_of::<Vertex>()),
        )
        .saturating_add(
            mesh.indices
                .len()
                .saturating_mul(std::mem::size_of::<u32>()),
        )
        .saturating_add(morph_bytes)
}

fn material_accounted_bytes(mat: &PbrMaterial) -> usize {
    std::mem::size_of::<PbrMaterial>().saturating_add(mat.name.len())
}

fn image_accounted_bytes(img: &EmbeddedImage) -> usize {
    std::mem::size_of::<EmbeddedImage>()
        .saturating_add(img.name.len())
        .saturating_add(img.mime_type.len())
        .saturating_add(img.bytes.len())
}

fn skeleton_accounted_bytes(skel: &Skeleton, clips: &SkinAnimationTable) -> usize {
    let joint_names: usize = skel.joints.iter().map(|j| j.name.len()).sum();
    std::mem::size_of::<Skeleton>()
        .saturating_add(skel.name.len())
        .saturating_add(
            skel.joints
                .len()
                .saturating_mul(std::mem::size_of::<Joint>()),
        )
        .saturating_add(joint_names)
        .saturating_add(clips.estimated_bytes())
}

fn escape_json_str(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0C}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                use std::fmt::Write;
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod properties;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detailed_gpu_profile_keeps_skipped_passes_distinct_from_zero_ticks() {
        let mut engine = WasmOgreEngine::new("profile".into(), 8, 8);
        assert!(engine.gpu_profile().is_empty());
        let mut sample = ogre_render::GpuProfile {
            times: ogre_render::GpuTimings {
                frame: 7,
                pre_skin_ms: 0.,
                shadow_ms: 1.,
                scene_ms: 4.,
                post_ms: 2.,
            },
            main_ms: 3.,
            visibility_ms: None,
            bloom_ms: Some(0.),
            pre_skin_recorded: true,
            skipped_frames: 8,
        };
        assert_eq!(
            profile_values(sample),
            [7., 0., 1., 4., 2., 3., -1., 0., 1., 8.]
        );
        sample.visibility_ms = Some(1.);
        sample.bloom_ms = None;
        sample.pre_skin_recorded = false;
        assert_eq!(
            profile_values(sample),
            [7., 0., 1., 4., 2., 3., 1., -1., 0., 8.]
        );
    }

    #[test]
    fn retained_rows_survive_id_gaps_skipped_submissions_and_particle_batches() {
        let mut engine = WasmOgreEngine::new("park".into(), 640, 480);
        let root = engine.scene.root_scene_node();
        let mut nodes = vec![];
        for i in 0..5 {
            let node = engine.scene.create_scene_node(root, "part").unwrap();
            let e = engine
                .scene
                .create_entity("cube", MeshId(0), MaterialId(5 - i));
            engine.scene.attach_entity_to_node(e, node).unwrap();
            nodes.push(node);
        }
        engine.scene.destroy_node_subtree(nodes[1]).unwrap();
        engine.step_frame().unwrap();
        let batches = engine.render_queue.batches().to_vec();
        engine
            .scene
            .nodes_mut()
            .set_position(nodes[3], Vec3::X)
            .unwrap();
        engine.step_frame().unwrap();
        assert_eq!(engine.changed_rows.len(), 1);
        assert_eq!(engine.changed_rows[0].0, 1);
        assert_eq!(engine.render_queue.batches(), batches);
        for (i, item) in engine.render_queue.instances().iter().enumerate() {
            assert_eq!(item.model_col3[0], if i == 1 { 1. } else { 0. });
        }
        engine
            .scene
            .nodes_mut()
            .set_position(nodes[3], -Vec3::X)
            .unwrap();
        let old = engine.pick_frame.as_ref().unwrap();
        assert!(engine
            .scene
            .refresh_visible_frame(&old.rows, &mut engine.changed_rows));
        for &(row, world) in &engine.changed_rows {
            engine.render_queue.update_instance_world(row, world);
        }
        engine.scene.invalidate_visible_frame(); // acquisition skipped
        assert_eq!(old.rows[1].world_matrix.w_axis.x, 1.);
        engine.step_frame().unwrap();
        assert_eq!(
            engine.pick_frame.as_ref().unwrap().rows[1]
                .world_matrix
                .w_axis
                .x,
            -1.
        );
        engine.load_ogre_particle_script("particle_system Spark { quota 32 emitter Point { emission_rate 40 time_to_live 1.0 } }".into(),0.,0.,0.,0).unwrap();
        let count = engine.step_particles(0.1);
        assert!(count > 0);
        for _ in 0..3 {
            engine.step_frame().unwrap();
            assert_eq!(engine.render_queue.instances().len(), 4 + count as usize);
            assert_eq!(engine.pick_frame.as_ref().unwrap().rows.len(), 4);
        }
    }

    #[test]
    fn gltf_culling_and_picking_follow_vertices_away_from_the_origin() {
        // Triangle at (9,-1,0), (11,-1,0), (10,1,0), with no node translation.
        let gltf = br#"{
            "asset":{"version":"2.0"}, "scenes":[{"nodes":[0]}], "nodes":[{"mesh":0}],
            "meshes":[{"primitives":[{"attributes":{"POSITION":0}}]}],
            "accessors":[{"bufferView":0,"componentType":5126,"count":3,
                          "type":"VEC3","min":[9,-1,0],"max":[11,1,0]}],
            "bufferViews":[{"buffer":0,"byteLength":36}],
            "buffers":[{"byteLength":36,"uri":"data:application/octet-stream;base64,AAAQQQAAgL8AAAAAAAAwQQAAgL8AAAAAAAAgQQAAgD8AAAAA"}]
        }"#;
        let mut engine = WasmOgreEngine::new("bounds".into(), 1280, 720);
        assert_eq!(engine.load_gltf_bytes(gltf).unwrap(), 1);
        for (x, visible) in [(10.0, true), (0.0, false)] {
            engine.set_camera_position(x, 0.0, 5.0);
            engine.set_camera_target(x, 0.0, 0.0);
            assert_eq!(engine.step_frame().unwrap(), u32::from(visible));
            assert_eq!(!engine.pick_entity_at_screen(0.5, 0.5).is_empty(), visible);
        }
    }

    #[test]
    fn seek_replays_six_independent_skin_slots_without_advancing_the_others() {
        let mut engine = WasmOgreEngine::new("replay".into(), 640, 360);
        for i in 0..6 {
            engine
                .spawn_skinned_beam(engine.root_scene_node(), i as f32, 0.0, 0.0, 0)
                .unwrap();
        }
        assert_eq!(engine.seek_animation(0.0, None), 18);
        let snapshot = |engine: &WasmOgreEngine| {
            (1..=6)
                .map(|id| engine.skin_matrices(id))
                .collect::<Vec<_>>()
        };
        let seek = |engine: &mut WasmOgreEngine| {
            for id in 1..=6 {
                assert_eq!(engine.seek_animation(id as f32 * 0.08, Some(id)), 3);
            }
        };
        seek(&mut engine);
        let pose_a = snapshot(&engine);
        assert!(pose_a.windows(2).all(|pair| pair[0] != pair[1]));
        assert_eq!(engine.seek_animation(0.75, Some(3)), 3);
        let pose_b = snapshot(&engine);
        for i in 0..6 {
            assert_eq!(pose_a[i] == pose_b[i], i != 2);
        }
        engine.step_animation(0.1);
        seek(&mut engine);
        assert_eq!(engine.seek_animation(f32::NAN, None), 0);
        assert_eq!(engine.seek_animation(0.5, Some(0)), 0);
        assert_eq!(engine.seek_animation(0.5, Some(7)), 0);
        assert_eq!(snapshot(&engine), pose_a);
    }

    #[test]
    fn escapes_json_strings_with_pipes_quotes_and_unicode() {
        let raw = "Arm|Left\"01\"\\測試\n\u{07}";
        let escaped = escape_json_str(raw);
        assert_eq!(escaped, "Arm|Left\\\"01\\\"\\\\測試\\n\\u0007");
    }
}
