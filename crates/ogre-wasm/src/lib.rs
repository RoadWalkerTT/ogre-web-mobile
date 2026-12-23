use ogre_assets::{
    load_gltf_from_slice, parse_ogre_binary_mesh, parse_ogre_compositor_script,
    parse_ogre_dotscene, parse_ogre_material_script, parse_ogre_mesh_xml,
    parse_ogre_particle_script, parse_ogre_skeleton_xml, AnimationPlayer, MeshData, ParticleSystem,
    PbrMaterial, Skeleton, SkinAnimationTable, TextureData, TextureFormat,
};
use ogre_core::{
    Aabb, EntityHandle, EulerRot, Light, LightType, MaterialId, MeshId, NodeHandle, PhysicsWorld,
    Quat, RigidBodyDesc, SceneManager, SimplePhysicsWorld, Vec3,
};
use ogre_render::{
    BackendKind, BackendPreference, CompositorConfig, DebugDrawFlags, EnvironmentPreset,
    FrameRenderStats, PbrRenderer, RenderConfig, RenderQueue,
};
use wasm_bindgen::prelude::*;
use web_sys::{HtmlCanvasElement, OffscreenCanvas};

/// Default engine-wide cumulative resident asset byte budget (256 MiB across repeated/parallel imports).
const DEFAULT_RESIDENT_ASSET_BUDGET_BYTES: usize = 256 * 1024 * 1024;

/// WebAssembly engine facade exposed to `@ogre-wm/sdk`.
#[wasm_bindgen]
pub struct WasmOgreEngine {
    scene: SceneManager,
    meshes: Vec<MeshData>,
    materials: Vec<PbrMaterial>,
    textures: Vec<TextureData>,
    pending_embedded_images: Vec<(u32, String, bool, Vec<u8>)>,
    last_gltf_spawned_roots: Vec<NodeHandle>,
    gltf_import_footprints: Vec<(Vec<u64>, usize)>,
    resident_asset_bytes: usize,
    max_resident_asset_bytes: usize,
    skeletons: Vec<(Skeleton, SkinAnimationTable, AnimationPlayer)>,
    particles: Vec<(ParticleSystem, u32)>,
    physics: SimplePhysicsWorld,
    render_queue: RenderQueue,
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
            meshes,
            materials,
            textures,
            pending_embedded_images: Vec::new(),
            last_gltf_spawned_roots: Vec::new(),
            gltf_import_footprints: Vec::new(),
            resident_asset_bytes: 0,
            max_resident_asset_bytes: DEFAULT_RESIDENT_ASSET_BUDGET_BYTES,
            skeletons: Vec::new(),
            particles: Vec::new(),
            physics: SimplePhysicsWorld::default(),
            render_queue: RenderQueue::new(),
            renderer,
            compositor: CompositorConfig::default(),
            last_stats: FrameRenderStats::default(),
            width: w,
            height: h,
        }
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
        let parent = NodeHandle::from_u64(parent_raw);
        self.scene
            .create_scene_node(parent, name)
            .map(NodeHandle::to_u64)
            .map_err(|err| JsValue::from_str(&err.to_string()))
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
        };
        if let Some(renderer) = &mut self.renderer {
            renderer.set_compositor(self.compositor);
        }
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
        let id = self.textures.len() as u32;
        self.textures.push(TextureData {
            name,
            width,
            height,
            format: if srgb {
                TextureFormat::Rgba8UnormSrgb
            } else {
                TextureFormat::Rgba8Unorm
            },
            bytes: rgba_bytes[..expected].to_vec(),
        });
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
        let mat = self
            .materials
            .get_mut(material_id as usize)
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

    /// Parses classic OGRE binary `.mesh` bytes and appends submeshes, returning count added.
    pub fn load_ogre_binary_mesh(&mut self, bytes: &[u8]) -> Result<u32, JsValue> {
        let parsed =
            parse_ogre_binary_mesh(bytes).map_err(|err| JsValue::from_str(&err.to_string()))?;
        let footprint: usize = parsed
            .iter()
            .map(|m| {
                m.vertices
                    .len()
                    .saturating_mul(std::mem::size_of::<ogre_assets::Vertex>())
                    .saturating_add(m.indices.len().saturating_mul(std::mem::size_of::<u32>()))
            })
            .sum();
        self.check_and_add_resident_bytes(footprint, "OGRE binary mesh")?;
        let count = parsed.len() as u32;
        self.meshes.extend(parsed);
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
        for mat in &mut parsed {
            if mat.source_texture_uri.is_some() && mat.base_color_texture.is_none() {
                mat.base_color_texture = Some(0);
            }
            if mat.normal_texture.is_none() {
                mat.normal_texture = Some(1);
            }
        }
        let count = parsed.len() as u32;
        self.materials.extend(parsed);
        Ok(count)
    }

    /// Parses classic OGRE `.mesh.xml` and appends submeshes, returning count added.
    pub fn load_ogre_mesh_xml(&mut self, xml: &str) -> Result<u32, JsValue> {
        let parsed = parse_ogre_mesh_xml(xml).map_err(|err| JsValue::from_str(&err.to_string()))?;
        let footprint: usize = parsed
            .iter()
            .map(|m| {
                m.vertices
                    .len()
                    .saturating_mul(std::mem::size_of::<ogre_assets::Vertex>())
                    .saturating_add(m.indices.len().saturating_mul(std::mem::size_of::<u32>()))
            })
            .sum();
        self.check_and_add_resident_bytes(footprint, "OGRE mesh XML")?;
        let count = parsed.len() as u32;
        self.meshes.extend(parsed);
        Ok(count)
    }

    /// Parses classic OGRE DotScene (`.scene`) XML and instantiates its node hierarchy under `parent_raw`.
    pub fn load_ogre_dotscene_xml(&mut self, parent_raw: u64, xml: &str) -> Result<u32, JsValue> {
        let dot = parse_ogre_dotscene(xml).map_err(|err| JsValue::from_str(&err.to_string()))?;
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
                    .and_then(|m_name| self.materials.iter().position(|m| m.name == m_name))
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
        let base_parent = NodeHandle::from_u64(parent_raw);
        // Validate parent handle upfront so failed calls leave zero partial meshes/textures/nodes.
        self.scene
            .nodes()
            .world_matrix(base_parent)
            .map_err(|err| JsValue::from_str(&err.to_string()))?;

        let mut asset =
            load_gltf_from_slice(bytes).map_err(|err| JsValue::from_str(&err.to_string()))?;
        for (idx, node_def) in asset.nodes.iter().enumerate() {
            if let Some(p) = node_def.parent {
                if p >= idx {
                    return Err(JsValue::from_str(
                        "glTF node list is not topologically parent-first",
                    ));
                }
            }
        }
        // Enforce engine-wide cumulative residency budget BEFORE mutating pools or scene nodes.
        self.check_and_add_resident_bytes(asset.estimated_decoded_bytes, "glTF asset")?;

        let mesh_base = self.meshes.len() as u32;
        let mat_base = self.materials.len() as u32;
        let tex_base = self.textures.len() as u32;
        let mesh_count = asset.meshes.len() as u32;

        // Reserve 1x1 placeholder textures for embedded glTF images so JS can decode them
        // asynchronously via `createImageBitmap` and call `replace_texture_rgba` with exact sRGB/linear format.
        for (img_idx, img) in asset.images.into_iter().enumerate() {
            let tex_id = tex_base + img_idx as u32;
            self.textures.push(TextureData {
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
                self.pending_embedded_images
                    .push((tex_id, img.mime_type, img.srgb, img.bytes));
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

        self.meshes.extend(asset.meshes);
        self.materials.extend(asset.materials);

        // Register each skeleton into its own dynamic GPU skin slot (`1..N`) with its isolated clips.
        let skin_slot_base = (self.skeletons.len() as u32) + 1;
        let loaded_skin_count = asset.skeletons.len();
        for (skel, clips) in asset.skeletons.into_iter().zip(asset.skin_animations) {
            let mut player = AnimationPlayer::default();
            if !clips.is_empty() {
                player.play(0, true);
            }
            self.skeletons.push((skel, clips, player));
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
                let e = self.scene.create_entity(
                    format!("{}_Ent_{m_idx}", node_def.name),
                    MeshId(mesh_base + *m_idx as u32),
                    MaterialId(mat_base + *mat_idx as u32),
                );
                if let Some(s_idx) = node_def.skin_index {
                    if s_idx < loaded_skin_count {
                        let _ = self
                            .scene
                            .set_entity_skin(e, Some(skin_slot_base + s_idx as u32));
                    }
                }
                let _ = self.scene.attach_entity_to_node(e, h);
            }
            node_handles.push(h);
        }

        if !self.last_gltf_spawned_roots.is_empty() {
            let root_ids: Vec<u64> = self
                .last_gltf_spawned_roots
                .iter()
                .map(|h| h.to_u64())
                .collect();
            self.gltf_import_footprints
                .push((root_ids, asset.estimated_decoded_bytes));
        }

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
    /// call so callers can perform isolated subtree rollback on strict texture decode failures.
    pub fn take_last_gltf_spawned_root_nodes(&mut self) -> Vec<u64> {
        self.last_gltf_spawned_roots
            .drain(..)
            .map(NodeHandle::to_u64)
            .collect()
    }

    /// Destroys a scene node and its entire descendant subtree (including attached entities).
    pub fn destroy_node_subtree(&mut self, node_raw: u64) -> u32 {
        let handle = NodeHandle::from_u64(node_raw);
        let removed = self.scene.destroy_node_subtree(handle).unwrap_or(0) as u32;
        if removed > 0 {
            let mut reclaimed = 0usize;
            self.gltf_import_footprints.retain_mut(|(roots, bytes)| {
                if let Some(pos) = roots.iter().position(|&r| r == node_raw) {
                    roots.swap_remove(pos);
                    if roots.is_empty() {
                        reclaimed = reclaimed.saturating_add(*bytes);
                        return false;
                    }
                }
                true
            });
            self.resident_asset_bytes = self.resident_asset_bytes.saturating_sub(reclaimed);
            self.gc_unused_gpu_resources();
        }
        removed
    }

    /// Replaces an existing texture slot (e.g. a glTF embedded placeholder) with decoded RGBA8 pixels.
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
        let existing_len = self
            .textures
            .get(texture_id as usize)
            .ok_or_else(|| JsValue::from_str("invalid texture_id"))?
            .bytes
            .len();
        let added = expected.saturating_sub(existing_len);
        self.check_and_add_resident_bytes(added, "decoded RGBA texture")?;
        if existing_len > expected {
            self.resident_asset_bytes = self
                .resident_asset_bytes
                .saturating_sub(existing_len - expected);
        }
        let slot = &mut self.textures[texture_id as usize];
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
        let parent = NodeHandle::from_u64(parent_raw);
        let mesh_id = self.meshes.len() as u32;
        self.meshes
            .push(MeshData::skinned_beam("ProceduralSkinnedBeam", 10));
        let (skel, clips) = Skeleton::procedural_wave_rig();
        let clips = SkinAnimationTable::from_dense(clips);
        let mut player = AnimationPlayer::default();
        player.play(0, true);
        let skin_slot = (self.skeletons.len() as u32) + 1;
        self.skeletons.push((skel, clips, player));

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
        for (_, clips, player) in &mut self.skeletons {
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

    /// Returns the number of registered GPU skeletons (`skin_slot` spans `1..=skeleton_count()`).
    pub fn skeleton_count(&self) -> u32 {
        self.skeletons.len() as u32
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
        let Some((_, clips, player)) = self.skeletons.get_mut(slot_idx) else {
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

    /// Advances all independent skeletal animations by `dt_sec` and uploads each skeleton's joint
    /// palette into its dedicated dynamic GPU skin slot (`1..N`).
    pub fn step_animation(&mut self, dt_sec: f32) -> u32 {
        let mut total_joints = 0u32;
        for (i, (skel, clips, player)) in self.skeletons.iter_mut().enumerate() {
            player.advance_sparse(dt_sec, clips);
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
        self.check_and_add_resident_bytes(tex.bytes.len(), "KTX2 texture")?;
        let id = self.textures.len() as u32;
        self.textures.push(tex);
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
        let Some(base) = self.meshes.get(mesh_id as usize) else {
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
        let mut player = AnimationPlayer::default();
        if !clips.is_empty() {
            player.play(0, true);
        }
        self.skeletons.push((skel, clips, player));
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
        self.materials.len() as u32
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        self.width = width.max(1);
        self.height = height.max(1);
        let aspect = (self.width as f32) / (self.height as f32);
        self.scene.update_active_camera_aspect(aspect);
        if let Some(renderer) = &mut self.renderer {
            renderer.resize(self.width, self.height);
        }
    }

    /// Runs DOD scene graph propagation, frustum culling, instance batching, and GPU submission.
    /// Returns the number of instanced GPU draw calls submitted for this frame.
    pub fn step_frame(&mut self) -> Result<u32, JsValue> {
        self.scene.update_scene_graph();
        self.render_queue
            .extract_visible_from_scene(&mut self.scene);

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
                .map_err(|err| JsValue::from_str(&err.to_string()))?;
            self.last_stats = stats;
            Ok(stats.draw_calls)
        } else {
            self.last_stats = FrameRenderStats {
                draw_calls: self.render_queue.batches().len() as u32,
                instance_count: self.render_queue.instances().len() as u32,
                culled_entities: self.scene.last_culling_stats().culled_entities as u32,
                debug_line_count: 0,
            };
            Ok(self.last_stats.draw_calls)
        }
    }

    pub fn active_node_count(&self) -> u32 {
        self.scene.nodes().active_node_count() as u32
    }

    pub fn scene_tree_text(&self, max_lines: u32) -> String {
        self.scene
            .nodes()
            .format_tree_summary(max_lines.clamp(1, 200) as usize)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_json_strings_with_pipes_quotes_and_unicode() {
        let raw = "Arm|Left\"01\"\\測試\n\u{07}";
        let escaped = escape_json_str(raw);
        assert_eq!(escaped, "Arm|Left\\\"01\\\"\\\\測試\\n\\u0007");
    }
}
