#[cfg(target_arch = "wasm32")]
use ogre_render::{BackendPreference, RenderConfig};
// Low-level, typed-array renderer for applications that provide a visible draw list.
// Scene-based clients can continue using WasmOgreEngine.
use ogre_assets::{AlphaMode, PbrMaterial, TextureData, TextureFormat, Vertex};
use ogre_core::{EntityHandle, Mat4, MaterialId, MeshId, RenderableInstance, SceneManager, Vec3};
use ogre_render::{
    BackendKind, CompositorConfig, EnvironmentPreset, PbrRenderer, RenderQueue, SkinUniform,
    StreamVertex, MAX_LIGHTS, MAX_SKIN_JOINTS,
};
use std::{
    mem::{size_of, size_of_val},
    rc::Rc,
};
use wasm_bindgen::prelude::*;

#[derive(Default, Copy, Clone)]
struct Transfers {
    bytes: usize,
    vertex_buffers: u32,
    index_buffers: u32,
}

impl Transfers {
    // The original index allocation is rewritten. Only an extra depth buffer
    // adds resident bytes, covered by the outgoing u32 CPU index reservation.
    fn record_reorder(&mut self, vertices: usize, before: usize, after: usize) -> usize {
        self.bytes += vertices + after;
        let added = after - before;
        self.index_buffers += u32::from(added != 0);
        added
    }
}

#[wasm_bindgen]
pub struct MeshRenderer {
    scene: SceneManager,
    gpu: PbrRenderer,
    queue: RenderQueue,
    visible: Vec<RenderableInstance>,
    materials: Vec<PbrMaterial>,
    texture_count: u32,
    texture_bytes: Vec<usize>,
    // Static meshes need no CPU copy. Independent morph instances share one source.
    meshes: Vec<Option<Rc<Source>>>,
    #[cfg(all(feature = "native-shadow-batch", not(target_arch = "wasm32")))]
    immutable: ogre_render::pipeline::ImmutableUploads,
    scratch: Vec<StreamVertex>,
    pending: Transfers,
    last: Transfers,
    palettes: [u8; 257],
    required_joints: Vec<u8>,
    asset_bytes: usize,
}

// Asset pool includes persistent vertex streams, rest data, targets, indices
// and texture levels. Staging, uniforms and pipeline state are separate.
fn reserve_bytes(used: usize, amount: usize) -> Result<usize, &'static str> {
    used.checked_add(amount)
        .filter(|&n| n <= super::DEFAULT_RESIDENT_ASSET_BUDGET_BYTES)
        .ok_or("MeshRenderer asset budget exceeded")
}

fn texture_mip_bytes(width: u32, height: u32, len: usize) -> Result<usize, &'static str> {
    if width == 0
        || height == 0
        || width > 4096
        || height > 4096
        || len != (width * height * 4) as usize
    {
        return Err("Invalid RGBA image");
    }
    let (mut w, mut h) = (width, height);
    let mut texture_bytes = 0usize;
    loop {
        texture_bytes += (w * h * 4) as usize;
        if w == 1 && h == 1 {
            break;
        }
        w = (w / 2).max(1);
        h = (h / 2).max(1);
    }
    Ok(texture_bytes)
}

fn replace_texture_budget(
    used: usize,
    previous: usize,
    width: u32,
    height: u32,
    len: usize,
) -> Result<(usize, usize), &'static str> {
    let next = texture_mip_bytes(width, height, len)?;
    let total = reserve_bytes(used.saturating_sub(previous), next)?;
    Ok((next, total))
}

struct Source {
    // Until first morph/instance only. Topology is immutable once shared.
    indices: Vec<u32>,
    active: Option<usize>,
    gpu_shapes: [Option<usize>; 12],
    vertices: Vec<StreamVertex>,
    shapes: Vec<Vec<Delta>>,
}

struct Delta {
    index: usize,
    position: Vec3,
    normal: Vec3,
}

fn finite(data: &[f32]) -> bool {
    data.iter().all(|v| v.is_finite())
}

fn decode_material(p: &[f32], texture_count: u32) -> Result<PbrMaterial, &'static str> {
    let missing_or_valid =
        |x: f32| x == -1. || (x >= 0. && x.fract() == 0. && (x as u32) < texture_count);
    if !matches!(p.len(), 15 | 19 | 35 | 55)
        || !finite(p)
        || !p[9..12].iter().copied().all(missing_or_valid)
        || (p.len() >= 19
            && (!missing_or_valid(p[15]) || !p[16..19].iter().all(|v| (0.0..=1.0).contains(v))))
    {
        return Err("Invalid material");
    }
    let texture = |x: f32| (x >= 0.).then_some(x as u32);
    let mut material = PbrMaterial {
        base_color: [p[0], p[1], p[2], p[3]],
        roughness: p[4],
        metallic: p[5],
        emissive: [p[6], p[7], p[8]],
        base_color_texture: texture(p[9]),
        normal_texture: texture(p[10]),
        emissive_texture: texture(p[11]),
        normal_scale: p[12],
        double_sided: p[13] != 0.,
        alpha_mode: if p[14] == -2. {
            AlphaMode::Blend
        } else if p[14] < 0. {
            AlphaMode::Opaque
        } else {
            AlphaMode::Mask { cutoff: p[14] }
        },
        ..Default::default()
    };
    if p.len() >= 19 {
        material.metallic_roughness_texture = texture(p[15]);
        material.occlusion_texture = texture(p[15]);
        material.occlusion_strength = p[16];
        material.clearcoat = p[17];
        material.clearcoat_roughness = p[18];
    }
    if p.len() >= 35 {
        let mut regions = [[0.; 4]; 4];
        for (target, row) in regions.iter_mut().zip(p[19..].chunks_exact(4)) {
            if row[..3].iter().any(|v| !(0.0..=4.0).contains(v)) || !(0.0..=1.0).contains(&row[3]) {
                return Err("Invalid material region");
            }
            target.copy_from_slice(row);
        }
        material.regions = Some(regions);
    }
    if p.len() == 55 {
        let mut layers = [[0.; 4]; 5];
        for (i, row) in p[35..].chunks_exact(4).enumerate() {
            let max = if i == 4 { 1. } else { 4. };
            if row[..3].iter().any(|v| !(0.0..=max).contains(v)) || !(0.0..=1.0).contains(&row[3]) {
                return Err("Invalid material layer");
            }
            layers[i].copy_from_slice(row);
        }
        material.layers = Some(layers);
    }
    Ok(material)
}

impl Delta {
    fn packed(&self, slot: usize) -> Option<[u32; 4]> {
        let mut tag = ((slot + 1) as u32) << 24;
        for (i, component) in self.normal.to_array().into_iter().enumerate() {
            let scaled = component * 256.0;
            let byte = scaled as i8;
            if f32::from(byte) != scaled {
                return None;
            }
            tag |= u32::from(byte as u8) << (i * 8);
        }
        let [x, y, z] = self.position.to_array().map(f32::to_bits);
        Some([x, y, z, tag])
    }
}

impl Source {
    // Group all vertices touched by any shape into one contiguous prefix. The
    // union includes zero-weight targets so a later seek resets stale values.
    fn compact(&mut self) -> bool {
        if self.active.is_some() || self.shapes.is_empty() {
            return false;
        }
        // Allow independent regions of a mesh to use different weights. Keep the
        // largest targets resident first. Four-way overlaps and unrepresentable
        // normals remain in the compact CPU prefix, with no lossy quantization.
        let mut order: Vec<_> = (0..self.shapes.len()).collect();
        order.sort_by_key(|&i| std::cmp::Reverse(self.shapes[i].len()));
        let mut channel = 0;
        for i in order {
            if channel == self.gpu_shapes.len() {
                break;
            }
            let shape = &mut self.shapes[i];
            let before = shape.len();
            shape.retain(|delta| {
                let Some(packed) = delta.packed(channel) else {
                    return true;
                };
                let entries = &mut self.vertices[delta.index].displacements;
                let Some(slot) = entries.iter_mut().find(|v| v[3] == 0) else {
                    return true;
                };
                *slot = packed;
                false
            });
            if shape.len() < before {
                self.gpu_shapes[channel] = Some(i);
                channel += 1;
            }
        }
        let mut moved = vec![false; self.vertices.len()];
        for d in self.shapes.iter().flatten() {
            moved[d.index] = true;
        }
        let mut map: Vec<u32> = (0..self.vertices.len() as u32).collect();
        let mut active = 0;
        for (i, &yes) in moved.iter().enumerate() {
            if yes {
                self.vertices.swap(active, i);
                map.swap(active, i);
                active += 1;
            }
        }
        self.active = Some(active);
        if active == self.vertices.len() || active == 0 {
            return self.gpu_shapes[0].is_some();
        }
        let mut remap = vec![0u32; map.len()];
        for (new, old) in map.into_iter().enumerate() {
            remap[old as usize] = new as u32;
        }
        for i in &mut self.indices {
            *i = remap[*i as usize];
        }
        for d in self.shapes.iter_mut().flatten() {
            d.index = remap[d.index] as usize;
        }
        true
    }

    fn deform(&self, weights: &[f32], out: &mut Vec<StreamVertex>) -> bool {
        if self.shapes.len() != weights.len() || !finite(weights) {
            return false;
        }
        out.clear();
        out.extend_from_slice(&self.vertices[..self.active.unwrap_or(self.vertices.len())]);
        for (deltas, &weight) in self.shapes.iter().zip(weights) {
            if weight == 0. {
                continue;
            }
            for d in deltas {
                let v = &mut out[d.index].vertex;
                v.position = (Vec3::from_array(v.position) + d.position * weight).to_array();
                v.normal = (Vec3::from_array(v.normal) + d.normal * weight).to_array();
                if !finite(&v.position) || !finite(&v.normal) {
                    return false;
                }
            }
        }
        true
    }
}

fn decode(
    data: &[f32],
    indices: &[u32],
    skinned: bool,
    colored: bool,
) -> Result<Vec<StreamVertex>, &'static str> {
    let stride = 8 + usize::from(colored) * 3 + usize::from(skinned) * 8;
    let count = data.len() / stride;
    if count == 0
        || count > 128 * 1024 * 1024 / size_of::<StreamVertex>()
        || size_of_val(indices) > 128 * 1024 * 1024
        || data.len() != count * stride
        || !finite(data)
        || indices.is_empty()
        || indices.iter().any(|&i| i as usize >= count)
    {
        return Err("Invalid vertex data or index");
    }
    data.chunks_exact(stride)
        .map(|v| {
            let mut item = StreamVertex::from(Vertex::new(
                [v[0], v[1], v[2]],
                [v[3], v[4], v[5]],
                [v[6], v[7]],
            ));
            if colored {
                item.color.copy_from_slice(&v[8..11]);
            }
            if skinned {
                let skin = &v[stride - 8..];
                if skin[..4]
                    .iter()
                    .any(|&j| j < 0. || j >= MAX_SKIN_JOINTS as f32 || j.fract() != 0.)
                {
                    return Err("Invalid joint index");
                }
                if skin[4..].iter().any(|&w| w < 0.) || !skin[4..].iter().sum::<f32>().is_finite() {
                    return Err("Invalid skin weights");
                }
                // Every backend has a leading single-joint fast path. Many
                // authoring tools leave a rigid weight in lane 2 or 3.
                // Preserve the order and exact bits of all nonzero weights.
                item.vertex.joints = [0; 4];
                item.vertex.weights = [0.; 4];
                let mut lane = 0;
                for (&joint, &weight) in skin[..4].iter().zip(&skin[4..]) {
                    if weight != 0. {
                        item.vertex.joints[lane] = joint as u16;
                        item.vertex.weights[lane] = weight;
                        lane += 1;
                    }
                }
            }
            Ok(item)
        })
        .collect()
}

impl MeshRenderer {
    fn prepare_morphs(&mut self, id: u32) -> Result<(), JsValue> {
        let base = self
            .meshes
            .get_mut(id as usize)
            .and_then(Option::as_mut)
            .ok_or("Expected dynamic mesh")?;
        if let Some(source) = Rc::get_mut(base) {
            let cpu_bytes = size_of_val(source.indices.as_slice());
            let mut retained = 0;
            if source.compact() {
                let before = self.gpu.index_buffer_bytes(id).ok_or("Missing stream")? as usize;
                let reorder = if source.active == Some(0) {
                    PbrRenderer::reorder_immutable_stream
                } else {
                    PbrRenderer::reorder_stream
                };
                if !reorder(&mut self.gpu, id, &source.vertices, &source.indices) {
                    return Err("Mesh reorder failed".into());
                }
                let after = self.gpu.index_buffer_bytes(id).expect("reordered stream") as usize;
                retained = self.pending.record_reorder(
                    size_of_val(source.vertices.as_slice()),
                    before,
                    after,
                );
            }
            self.asset_bytes -= cpu_bytes - retained;
            source.indices = Vec::new();
        }
        Ok(())
    }
}

#[wasm_bindgen]
impl MeshRenderer {
    #[cfg(target_arch = "wasm32")]
    pub async fn create(
        canvas: web_sys::HtmlCanvasElement,
        webgl: bool,
    ) -> Result<MeshRenderer, JsValue> {
        let config = RenderConfig {
            width: canvas.width().max(1),
            height: canvas.height().max(1),
            preference: if webgl {
                BackendPreference::WebGl2Fallback
            } else {
                BackendPreference::WebGpuOnly
            },
            ..Default::default()
        };
        let gpu = PbrRenderer::from_canvas(canvas, &config)
            .await
            .map_err(|e| e.to_string())?;

        let mut scene = SceneManager::new("Stream");
        scene.create_camera("View", config.width as f32 / config.height as f32);
        Ok(Self {
            scene,
            gpu,
            queue: RenderQueue::default(),
            visible: Vec::new(),
            materials: vec![],
            texture_count: 0,
            texture_bytes: vec![],
            meshes: vec![],
            #[cfg(all(feature = "native-shadow-batch", not(target_arch = "wasm32")))]
            immutable: Default::default(),
            scratch: vec![],
            pending: Transfers::default(),
            last: Transfers::default(),
            palettes: [0; 257],
            required_joints: vec![],
            asset_bytes: 0,
        })
    }

    /// Maximum distance from each caster origin to its projected shadow in
    /// view depth, including animation, all receivers and the filter footprint.
    /// Nonpositive or nonfinite bounds restore all cascades.
    pub fn shadow_extent(&mut self, towards: f32, away: f32) {
        self.gpu.set_shadow_extent(towards, away);
    }

    /// Environment preset 0 studio, 1 sunset, 2 night. Ambient RGB is in linear space.
    pub fn environment(
        &mut self,
        preset: u32,
        exposure: f32,
        bloom: f32,
        ibl: f32,
        ambient: &[f32],
    ) -> Result<(), JsValue> {
        if preset > 2 || ambient.len() != 3 || !finite(ambient) || !finite(&[exposure, bloom, ibl])
        {
            return Err("Invalid environment".into());
        }
        self.gpu.set_compositor(CompositorConfig {
            environment: EnvironmentPreset::from_u32(preset),
            exposure,
            bloom_intensity: bloom,
            ibl_intensity: ibl,
            ..Default::default()
        });
        self.scene.set_ambient_light(Vec3::from_slice(ambient));
        Ok(())
    }

    pub fn backend(&self) -> String {
        match self.gpu.backend() {
            BackendKind::WebGpu => "webgpu",
            BackendKind::WebGl2 => "webgl2",
            _ => "unknown",
        }
        .into()
    }

    /// Snapshot of the current asset scope. Bytes are the resident asset
    /// budget charge, excluding frame targets, staging buffers and uniforms.
    pub fn resource_stats(&self) -> Vec<u32> {
        vec![
            self.meshes.len() as u32,
            self.materials.len() as u32,
            self.texture_count,
            self.asset_bytes as u32,
        ]
    }

    /// Release all user assets at a scene boundary while keeping the device,
    /// surface and pipelines. All previous mesh/material/texture IDs expire.
    pub fn reset_resources(&mut self) {
        self.gpu.set_shadow_extent(0., 0.);
        for id in 0..self.meshes.len() as u32 {
            self.gpu.unload_mesh(id);
        }
        for id in 0..self.texture_count {
            self.gpu.unload_texture(id);
        }
        #[cfg(all(feature = "native-shadow-batch", not(target_arch = "wasm32")))]
        {
            self.immutable = Default::default();
        }
        self.meshes.clear();
        self.materials.clear();
        self.texture_count = 0;
        self.texture_bytes.clear();
        self.required_joints.clear();
        self.palettes.fill(0);
        self.scratch = Vec::new();
        self.visible.clear();
        self.queue = RenderQueue::default();
        self.pending = Transfers::default();
        self.last = Transfers::default();
        self.asset_bytes = 0;
    }

    pub fn resize(&mut self, w: u32, h: u32) {
        if w == 0 || h == 0 {
            return;
        }
        self.gpu.resize(w, h);
        self.scene.update_active_camera_aspect(w as f32 / h as f32);
    }

    pub fn texture(
        &mut self,
        width: u32,
        height: u32,
        bytes: Vec<u8>,
        srgb: bool,
    ) -> Result<u32, JsValue> {
        let texture_bytes = texture_mip_bytes(width, height, bytes.len())?;
        self.asset_bytes = reserve_bytes(self.asset_bytes, texture_bytes)?;
        let id = self.texture_count;
        let format = if srgb {
            TextureFormat::Rgba8UnormSrgb
        } else {
            TextureFormat::Rgba8Unorm
        };
        self.gpu.upload_texture(
            id,
            &TextureData {
                name: format!("map-{id}"),
                width,
                height,
                bytes,
                format,
            },
        );
        self.texture_bytes.push(texture_bytes);
        self.texture_count += 1;
        Ok(id)
    }

    /// Replace an existing texture slot in place, adjusting resident asset bytes
    /// by the net mip-chain delta while preserving the texture handle.
    pub fn update_texture(
        &mut self,
        id: u32,
        width: u32,
        height: u32,
        bytes: Vec<u8>,
        srgb: bool,
    ) -> Result<(), JsValue> {
        let previous = self
            .texture_bytes
            .get(id as usize)
            .copied()
            .ok_or("Unknown texture")?;
        let (texture_bytes, next_total) =
            replace_texture_budget(self.asset_bytes, previous, width, height, bytes.len())?;
        let format = if srgb {
            TextureFormat::Rgba8UnormSrgb
        } else {
            TextureFormat::Rgba8Unorm
        };
        self.gpu.upload_texture(
            id,
            &TextureData {
                name: format!("map-{id}"),
                width,
                height,
                bytes,
                format,
            },
        );
        self.texture_bytes[id as usize] = texture_bytes;
        self.asset_bytes = next_total;
        Ok(())
    }

    /// Legacy 15-float records remain valid. Extended records append a linear
    /// packed ORM texture ID (-1 for none), AO strength, clearcoat and its roughness.
    /// A 35-float record also appends four linear RGB + cutoff tint regions.
    pub fn material(&mut self, p: &[f32]) -> Result<u32, JsValue> {
        let material = decode_material(p, self.texture_count)?;
        self.asset_bytes = reserve_bytes(self.asset_bytes, size_of::<PbrMaterial>())?;
        let id = self.materials.len() as u32;
        self.materials.push(material);
        Ok(id)
    }

    /// Replace a private material slot in place after validating the entire stream.
    /// The render pass picks up the dirty range, including texture substitutions.
    pub fn update_material(&mut self, id: u32, p: &[f32]) -> Result<(), JsValue> {
        let value = decode_material(p, self.texture_count)?;
        *self
            .materials
            .get_mut(id as usize)
            .ok_or("Unknown material")? = value;
        Ok(())
    }

    /// Current WebGPU scratch allocation for shadow positions and prepared poses.
    pub fn pose_buffer_bytes(&self) -> u32 {
        self.gpu.pose_buffer_bytes()
    }

    /// [instanced colour draws, animated instances including reflections].
    pub fn animated_stats(&self) -> Vec<u32> {
        self.gpu.animated_stats().to_vec()
    }

    /// Interleaved XYZ, normal, UV, optional linear RGB, optional 4 joint IDs + 4 weights.
    pub fn mesh(
        &mut self,
        data: &[f32],
        indices: &[u32],
        skinned: bool,
        dynamic: bool,
        colored: bool,
    ) -> Result<u32, JsValue> {
        let vertices = decode(data, indices, skinned, colored)?;
        #[cfg(all(feature = "native-shadow-batch", not(target_arch = "wasm32")))]
        if !dynamic && !skinned {
            if let Some(source) = self.immutable.find(&vertices, indices) {
                let id = self.meshes.len() as u32;
                if !self.gpu.share_stream(id, source) {
                    return Err("Missing immutable stream".into());
                }
                self.required_joints.push(0);
                self.meshes.push(None);
                return Ok(id);
            }
        }
        let n = size_of_val(vertices.as_slice());
        self.asset_bytes = reserve_bytes(
            self.asset_bytes,
            (n + size_of_val(indices)) * (1 + usize::from(dynamic)),
        )?;
        let joints = if skinned {
            vertices
                .iter()
                .flat_map(|v| v.vertex.joints.into_iter().zip(v.vertex.weights))
                .filter_map(|(j, w)| (w > 0.).then_some(j as u8 + 1))
                .max()
                .unwrap_or(0)
        } else {
            0
        };
        self.required_joints.push(joints);
        let id = self.meshes.len() as u32;
        self.gpu.upload_stream(id, &vertices, indices);
        self.pending.bytes += size_of_val(vertices.as_slice())
            + self.gpu.index_buffer_bytes(id).expect("uploaded stream") as usize;
        self.pending.vertex_buffers += 1;
        self.pending.index_buffers += 1;
        #[cfg(all(feature = "native-shadow-batch", not(target_arch = "wasm32")))]
        if !dynamic && !skinned {
            self.immutable.remember(id, vertices, indices);
            self.meshes.push(None);
            return Ok(id);
        }
        self.meshes.push(dynamic.then(|| {
            Rc::new(Source {
                active: None,
                gpu_shapes: [None; 12],
                indices: indices.to_vec(),
                vertices,
                shapes: vec![],
            })
        }));
        Ok(id)
    }

    /// Share immutable geometry. Only CPU-deformed instances need a private vertex stream.
    pub fn instance(&mut self, source: u32) -> Result<u32, JsValue> {
        self.prepare_morphs(source)?;
        let base = self
            .meshes
            .get(source as usize)
            .and_then(Option::as_ref)
            .ok_or("Expected dynamic mesh")?;
        let id = self.meshes.len() as u32;
        // Once compacted, GPU-only targets never write to the vertex buffer.
        // A new mesh ID is still required for independent blend weights.
        if base.active == Some(0) {
            if !self.gpu.share_stream(id, source) {
                return Err("Missing mesh".into());
            }
        } else {
            let bytes = size_of_val(base.vertices.as_slice());
            let total = reserve_bytes(self.asset_bytes, bytes)?;
            if !self.gpu.instance_stream(id, source, &base.vertices) {
                return Err("Missing mesh".into());
            }
            self.asset_bytes = total;
            self.pending.bytes += bytes;
            self.pending.vertex_buffers += 1;
        }
        self.required_joints
            .push(self.required_joints[source as usize]);
        self.meshes.push(Some(Rc::clone(base)));
        Ok(id)
    }

    /// Update a range of positions and normals on an unshared mesh before adding morphs.
    pub fn update(
        &mut self,
        id: u32,
        first: u32,
        positions: &[f32],
        normals: &[f32],
    ) -> Result<(), JsValue> {
        let base = self
            .meshes
            .get_mut(id as usize)
            .and_then(Option::as_mut)
            .and_then(Rc::get_mut)
            .ok_or("Expected unshared dynamic mesh")?;
        if !base.shapes.is_empty()
            || !positions.chunks_exact(3).remainder().is_empty()
            || positions.len() != normals.len()
            || !finite(positions)
            || !finite(normals)
        {
            return Err("Invalid update".into());
        }
        let range = base
            .vertices
            .get_mut(first as usize..)
            .and_then(|tail| tail.get_mut(..positions.len() / 3))
            .ok_or("Invalid vertex range")?;
        for ((v, p), n) in range
            .iter_mut()
            .zip(positions.chunks_exact(3))
            .zip(normals.chunks_exact(3))
        {
            v.vertex.position.copy_from_slice(p);
            v.vertex.normal.copy_from_slice(n);
        }
        if !self.gpu.update_vertex_range(id, first, range) {
            return Err("Vertex update failed".into());
        }
        self.pending.bytes += size_of_val(range);
        Ok(())
    }

    /// Register deltas once on the base mesh, before creating instances.
    pub fn shape(&mut self, id: u32, pos: &[f32], normals: &[f32]) -> Result<(), JsValue> {
        let source = self
            .meshes
            .get_mut(id as usize)
            .and_then(Option::as_mut)
            .and_then(Rc::get_mut)
            .ok_or("Expected unshared dynamic mesh")?;
        if source.active.is_some()
            || source.indices.is_empty()
            || pos.len() != source.vertices.len() * 3
            || (!normals.is_empty() && normals.len() != pos.len())
            || !finite(pos)
            || !finite(normals)
        {
            return Err("Invalid morph target".into());
        }
        let deltas: Vec<_> = pos
            .chunks_exact(3)
            .enumerate()
            .filter_map(|(index, p)| {
                let position = Vec3::from_slice(p);
                let normal = normals
                    .get(index * 3..index * 3 + 3)
                    .map_or(Vec3::ZERO, Vec3::from_slice);
                (position != Vec3::ZERO || normal != Vec3::ZERO).then_some(Delta {
                    index,
                    position,
                    normal,
                })
            })
            .collect();
        self.asset_bytes = reserve_bytes(
            self.asset_bytes,
            size_of::<Vec<Delta>>() + size_of_val(deltas.as_slice()),
        )?;
        source.shapes.push(deltas);
        Ok(())
    }

    /// Evaluate absolute weights from the original bind pose, independent of previous frames.
    pub fn morph(&mut self, id: u32, weights: &[f32]) -> Result<(), JsValue> {
        let source = self
            .meshes
            .get(id as usize)
            .and_then(Option::as_ref)
            .ok_or("Expected dynamic mesh")?;
        if !finite(weights) || weights.len() != source.shapes.len() {
            return Err("Invalid weights".into());
        }
        self.prepare_morphs(id)?;
        let base = self
            .meshes
            .get(id as usize)
            .and_then(Option::as_ref)
            .ok_or("Expected dynamic mesh")?;
        if !base.deform(weights, &mut self.scratch) {
            return Err("Invalid weights".into());
        }
        if base.gpu_shapes[0].is_some() {
            self.gpu
                .set_stream_blend(id, base.gpu_shapes.map(|k| k.map_or(0., |i| weights[i])));
        }
        if !self.gpu.update_vertex_range(id, 0, &self.scratch) {
            return Err("Morph update failed".into());
        }
        self.pending.bytes += size_of_val(self.scratch.as_slice());
        Ok(())
    }

    /// Upload one column-major matrix per joint, up to 64. Slot zero means unskinned.
    pub fn skin(&mut self, slot: u32, matrices: &[f32]) -> Result<(), JsValue> {
        if slot == 0
            || slot as usize >= self.palettes.len()
            || matrices.is_empty()
            || matrices.len() > MAX_SKIN_JOINTS * 16
            || !matrices.chunks_exact(16).remainder().is_empty()
            || !finite(matrices)
        {
            return Err("Invalid palette".into());
        }
        let mut palette = [Mat4::IDENTITY; MAX_SKIN_JOINTS];
        for (matrix, data) in palette.iter_mut().zip(matrices.chunks_exact(16)) {
            *matrix = Mat4::from_cols_slice(data);
        }
        self.gpu
            .update_skin_palette(slot, &palette[..matrices.len() / 16]);
        self.palettes[slot as usize] = (matrices.len() / 16) as u8;
        self.pending.bytes += size_of::<SkinUniform>();
        Ok(())
    }

    /// Send independent skeletons in slot order in a single JS/WASM call.
    /// Counts cover slots 1..=N. No matrix padding is needed from JavaScript.
    pub fn skin_batch(&mut self, counts: &[u8], matrices: &[f32]) -> Result<(), JsValue> {
        let bytes = self
            .gpu
            .update_skin_batch(counts, matrices)
            .ok_or("Invalid skin batch")?;
        self.palettes[1..=counts.len()].copy_from_slice(counts);
        self.pending.bytes += bytes;
        Ok(())
    }

    /// Enable asynchronous GPU pass timestamps. False when disabled or unsupported.
    pub fn profile(&mut self, enabled: bool) -> bool {
        self.gpu.profile(enabled)
    }

    /// Latest [frame, pre-skin ms, shadow ms, scene ms, post ms]. Empty until
    /// a sample resolves. Skipped passes and sub-resolution timings are zero.
    pub fn gpu_times(&mut self) -> Vec<f64> {
        match self.gpu.gpu_times() {
            None => Vec::new(),
            Some(t) => vec![
                t.frame as f64,
                t.pre_skin_ms,
                t.shadow_ms,
                t.scene_ms,
                t.post_ms,
            ],
        }
    }

    #[cfg(target_arch = "wasm32")]
    /// Same record as WasmOgreEngine::gpu_profile, read in one poll.
    pub fn gpu_profile(&mut self) -> Vec<f64> {
        self.gpu
            .gpu_profile()
            .map_or_else(Vec::new, super::profile_values)
    }

    /// Unique u16 and u32 buffers, allocated index bytes and equivalent u32 bytes.
    pub fn index_buffer_stats(&self) -> Vec<f64> {
        self.gpu
            .index_buffer_stats()
            .map(|value| value as f64)
            .to_vec()
    }

    /// Mesh and skin transfers between the previous two successful submissions.
    pub fn last_upload_bytes(&self) -> usize {
        self.last.bytes
    }
    pub fn last_vertex_allocations(&self) -> u32 {
        self.last.vertex_buffers
    }
    pub fn last_index_allocations(&self) -> u32 {
        self.last.index_buffers
    }

    /// Camera [eye.xyz, forward.xyz, up.xyz, fovY radians, near, far, shiftX, shiftY].
    /// Lights [direction/position.xyz, rgb, intensity, range]. Zero range is directional.
    /// Visible objects [mesh, material, palette, castsShadow, column-major world matrix].
    pub fn draw(&mut self, view: &[f32], lights: &[f32], objects: &[f32]) -> Result<u32, JsValue> {
        if view.len() != 14
            || !finite(view)
            || lights.len() > 8 * MAX_LIGHTS
            || objects.len() > super::MAX_ENGINE_LIVE_NODES * 20
            || !objects.chunks_exact(20).remainder().is_empty()
            || !finite(objects)
        {
            return Err("Invalid frame layout".into());
        }
        #[cfg(all(feature = "native-shadow-batch", not(target_arch = "wasm32")))]
        {
            self.immutable = Default::default();
        }
        let camera = self.scene.active_camera_mut().ok_or("Missing camera")?;
        if !camera.set_perspective(view[9], view[10], view[11], [view[12], view[13]]) {
            return Err("Invalid camera lens".into());
        }
        camera.position = Vec3::from_slice(view);
        camera.target = camera.position + Vec3::from_slice(&view[3..]) * 4.5;
        camera.up = Vec3::from_slice(&view[6..]);
        if !self.scene.set_lights_packed(lights) {
            return Err("Invalid lights".into());
        }
        self.visible.clear();
        self.visible.reserve(objects.len() / 20);
        for (i, o) in objects.chunks_exact(20).enumerate() {
            if o[..4].iter().any(|&v| v < 0. || v.fract() != 0.)
                || o[0] as usize >= self.meshes.len()
                || o[1] as usize >= self.materials.len()
                || o[2] as usize >= self.palettes.len()
                || self.palettes[o[2] as usize]
                    < self.required_joints[o[0] as usize].max(u8::from(o[2] != 0.))
                || o[3] > 1.
            {
                return Err("Invalid draw reference".into());
            }
            self.visible.push(RenderableInstance {
                entity: EntityHandle::new(i as u32, 0),
                mesh_id: MeshId(o[0] as u32),
                material_id: MaterialId(o[1] as u32),
                skin_index: o[2] as u32,
                cast_shadows: o[3] != 0.,
                world_matrix: Mat4::from_cols_slice(&o[4..]),
            });
        }
        self.queue.build_batches(&mut self.visible);
        let stats = self
            .gpu
            .render_instanced(
                &self.scene,
                self.queue.instances(),
                self.queue.batches(),
                &[],
                &self.materials,
                &[],
            )
            .map_err(|e| e.to_string())?;
        self.last = std::mem::take(&mut self.pending);
        Ok(stats.draw_calls)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn decode_packs_influences_without_reordering_or_renormalizing() {
        let mut v = [0.; 16];
        v[8..12].copy_from_slice(&[9., 0., 3., 63.]);
        for mask in 0..16 {
            let mut expected = [(0u16, 0f32); 4];
            let mut next = 0;
            for i in 0..4 {
                v[i + 12] = if mask & (1 << i) == 0 {
                    -0.
                } else {
                    0.3 * (i + 1) as f32
                };
                if v[i + 12] != 0. {
                    expected[next] = (v[i + 8] as u16, v[i + 12]);
                    next += 1;
                }
            }
            let item = decode(&v, &[0], true, false).unwrap()[0].vertex;
            for (i, (joint, weight)) in expected.into_iter().enumerate() {
                assert_eq!(item.joints[i], joint);
                assert_eq!(item.weights[i].to_bits(), weight.to_bits());
            }
        }
        // Even unused lanes remain subject to the original validation.
        v[12..].fill(0.);
        v[9] = 64.;
        assert!(decode(&v, &[0], true, false).is_err());
    }

    #[test]
    fn layered_paint_validation() {
        let mut p = [0.; 55];
        p[9..12].fill(-1.);
        p[15] = -1.;
        p[35..39].copy_from_slice(&[3., 1., 0., 0.55]);
        p[51] = 0.7;
        let layers = decode_material(&p, 0).unwrap().layers.unwrap();
        assert_eq!(layers[0], [3., 1., 0., 0.55]);
        assert_eq!(layers[4][0], 0.7);
        for i in 36..55 {
            assert!(decode_material(&p[..i], 0).is_err());
        }
        for (i, v) in [(35, 4.1), (38, -0.01), (51, 1.1), (54, f32::NAN)] {
            let mut bad = p;
            bad[i] = v;
            assert!(decode_material(&bad, 0).is_err());
        }
    }
    #[test]
    fn region_stream_is_opt_in_and_validates_every_row() {
        let mut record = [0.; 35];
        record[9..12].fill(-1.);
        record[15] = -1.;
        for len in [15, 19] {
            assert_eq!(decode_material(&record[..len], 0).unwrap().regions, None);
        }
        assert_eq!(
            decode_material(&record, 0).unwrap().regions,
            Some([[0.; 4]; 4])
        );
        let last = [4., 0., 1.25, 1.];
        record[31..].copy_from_slice(&last);
        assert_eq!(
            decode_material(&record, 0).unwrap().regions.unwrap()[3],
            last
        );
        for len in 20..35 {
            assert!(decode_material(&record[..len], 0).is_err());
        }
        for (i, value) in [
            (15, 0.),
            (18, 2.),
            (19, -0.1),
            (21, 4.1),
            (22, 1.01),
            (34, f32::NAN),
        ] {
            let mut bad = record;
            bad[i] = value;
            assert!(decode_material(&bad, 0).is_err());
        }
    }

    #[test]
    fn extended_pbr_stream_keeps_legacy_defaults_and_validates_inputs() {
        let mut record = [0.; 19];
        record[9..12].fill(-1.);
        record[14] = -2.;
        record[15..].copy_from_slice(&[-1., 1., 0., 0.15]);
        let legacy = decode_material(&record[..15], 0).unwrap();
        assert_eq!(decode_material(&record, 0).unwrap(), legacy);
        assert_eq!(legacy.alpha_mode, AlphaMode::Blend);
        record[15..].copy_from_slice(&[1., 0.7, 0.1, 0.4]);
        let mat = decode_material(&record, 2).unwrap();
        assert_eq!(mat.metallic_roughness_texture, Some(1));
        assert_eq!(mat.occlusion_texture, Some(1));
        assert_eq!(mat.occlusion_strength, 0.7);
        assert_eq!(mat.clearcoat, 0.1);
        assert_eq!(mat.clearcoat_roughness, 0.4);
        assert!(decode_material(&record, 1).is_err());
        for n in [0, 14, 16, 17, 18] {
            assert!(decode_material(&record[..n], 2).is_err());
        }
        for (i, x) in [(15, 0.5), (16, 1.1), (17, -0.1), (18, f32::NAN)] {
            let mut bad = record;
            bad[i] = x;
            assert!(decode_material(&bad, 2).is_err());
        }
    }

    #[test]
    fn depth_allocation_uses_the_released_cpu_index_budget_once() {
        let mut pending = Transfers::default();
        let cpu = 120000;
        assert_eq!(pending.record_reorder(400000, cpu, cpu * 2), cpu);
        assert_eq!(pending.index_buffers, 1);
        assert_eq!(pending.bytes, 640000);
        assert_eq!(pending.record_reorder(400000, cpu, cpu), 0);
        assert_eq!(pending.index_buffers, 1);
        assert_eq!(pending.bytes, 1160000);
    }

    #[test]
    fn stream_checks_layout_and_preserves_the_asset_abi() {
        assert!(reserve_bytes(usize::MAX, 1).is_err());
        assert!(reserve_bytes(super::super::DEFAULT_RESIDENT_ASSET_BUDGET_BYTES, 1).is_err());
        let mut invalid = [0.; 16];
        invalid[12] = -1.;
        assert!(decode(&invalid, &[0], true, false).is_err());
        assert_eq!(size_of::<Vertex>(), 56);
        assert_eq!(
            decode(&[0.; 8], &[0], false, false).unwrap()[0].color,
            [1.; 3]
        );
        let mut data = [0.; 11];
        data[9] = 0.75;
        assert_eq!(
            decode(&data, &[0], false, true).unwrap()[0].color,
            [0., 0.75, 0.]
        );
        assert!(decode(&data, &[1], false, true).is_err());
        assert!(decode(&data, &[0], true, true).is_err());
        assert!(decode(&[f32::NAN; 8], &[0], false, false).is_err());
    }

    #[test]
    fn six_independent_instances_can_seek_in_any_order() {
        let source = Rc::new(Source {
            active: None,
            gpu_shapes: [None; 12],
            indices: vec![0],
            vertices: decode(&[0.; 8], &[0], false, false).unwrap(),
            shapes: vec![
                vec![Delta {
                    index: 0,
                    position: Vec3::X,
                    normal: Vec3::Y,
                }],
                vec![Delta {
                    index: 0,
                    position: Vec3::Z,
                    normal: Vec3::ZERO,
                }],
            ],
        });
        let instances: Vec<_> = (0..6).map(|_| Rc::clone(&source)).collect();
        let mut output = vec![];
        for (i, base) in instances.iter().enumerate() {
            let phase = i as f32 * 0.1;
            assert!(base.deform(&[phase, 1. - phase], &mut output));
            let a = output[0].vertex;
            assert_eq!(a.position, [phase, 0., 1. - phase]);
            assert!(base.deform(&[0.25, 0.5], &mut output));
            assert!(base.deform(&[phase, 1. - phase], &mut output));
            assert_eq!(a.position, output[0].vertex.position);
            assert_eq!(a.normal, output[0].vertex.normal);
        }
        assert!(!source.deform(&[1.], &mut output));
        assert!(!source.deform(&[0., f32::NAN], &mut output));
    }
}

#[test]
fn sparse_morph_remaps_topology_once_and_resets_zero_weights() {
    let mut vertices = decode(&[0.; 8 * 6], &[0, 5, 1, 3, 2, 4], false, false).unwrap();
    for (i, v) in vertices.iter_mut().enumerate() {
        v.vertex.position[0] = i as f32;
    }
    let delta = |index| Delta {
        index,
        position: Vec3::Y,
        normal: Vec3::Z,
    };
    let mut source = Source {
        vertices,
        indices: vec![0, 5, 1, 3, 2, 4],
        active: None,
        gpu_shapes: [None; 12],
        shapes: vec![vec![delta(5), delta(3)], vec![delta(2), delta(3)]],
    };
    assert!(source.compact());
    assert!(!source.compact());
    let old: Vec<_> = source
        .indices
        .iter()
        .map(|&i| source.vertices[i as usize].vertex.position[0] as u32)
        .collect();
    assert_eq!(old, [0, 5, 1, 3, 2, 4]);
    let mut out = vec![];
    assert!(source.deform(&[1., 2.], &mut out));
    assert_eq!(out.len(), 3);
    assert_eq!(out[1].vertex.position, [3., 3., 0.]);
    assert!(source.deform(&[0., 0.], &mut out));
    assert!(out.iter().all(|v| v.vertex.position[1] == 0.));
}

#[test]
fn dense_position_waves_combine_with_sparse_normal_targets() {
    let vertices = decode(&[0.; 8 * 4], &[1, 3, 0], false, false).unwrap();
    let wave = |i| Delta {
        index: i,
        position: Vec3::X,
        normal: Vec3::ZERO,
    };
    let mut source = Source {
        vertices,
        indices: vec![1, 3, 0],
        active: None,
        gpu_shapes: [None; 12],
        shapes: vec![
            vec![wave(1), wave(3)],
            vec![Delta {
                index: 3,
                position: Vec3::Y,
                normal: Vec3::Z,
            }],
        ],
    };
    assert!(source.compact());
    assert_eq!(source.gpu_shapes[..2], [Some(0), None]);
    let mut out = vec![];
    assert!(source.deform(&[1., 2.], &mut out));
    assert_eq!(out.len(), 1);
    let v = out[0];
    assert_eq!(v.vertex.position, [0., 2., 0.]);
    assert_eq!(v.displacements[0], [1f32.to_bits(), 0, 0, 1 << 24]);
    assert_eq!(source.indices[1], 0);
}

#[test]
fn sparse_gpu_slots_preserve_signed_normals_and_fall_back_on_overlap() {
    let make = |index, normal| Delta {
        index,
        position: Vec3::Y,
        normal,
    };
    let exact = Vec3::new(-0.5, 0.25, -1. / 256.);
    assert_eq!(make(0, exact).packed(11).unwrap()[3], 0x0cff4080);
    assert!(make(0, Vec3::splat(0.1)).packed(0).is_none());
    let mut source = Source {
        vertices: decode(&[0.; 8 * 4], &[1, 2, 3], false, false).unwrap(),
        indices: vec![1, 2, 3],
        active: None,
        gpu_shapes: [None; 12],
        shapes: (0..4).map(|_| vec![make(3, exact)]).collect(),
    };
    assert!(source.compact());
    assert_eq!(source.gpu_shapes[..4], [Some(0), Some(1), Some(2), None]);
    assert_eq!(source.active, Some(1));
    let mut out = vec![];
    assert!(source.deform(&[1., 2., 3., 4.], &mut out));
    assert_eq!(out[0].vertex.normal, (4. * exact).to_array());
    assert_eq!(out[0].displacements[2][3], 0x03ff4080);
}

#[test]
fn in_place_texture_budget_adjusts_by_mip_delta_and_enforces_cap() {
    let base = texture_mip_bytes(4, 4, 4 * 4 * 4).unwrap();
    assert_eq!(base, (16 + 4 + 1) * 4);

    // Same-size replacement leaves total resident bytes unchanged.
    let (next, total) = replace_texture_budget(base, base, 4, 4, 4 * 4 * 4).unwrap();
    assert_eq!(next, base);
    assert_eq!(total, base);

    // Growing and shrinking adjust resident bytes cleanly.
    let big = texture_mip_bytes(8, 8, 8 * 8 * 4).unwrap();
    let (grown, total_grown) = replace_texture_budget(base, base, 8, 8, 8 * 8 * 4).unwrap();
    assert_eq!(grown, big);
    assert_eq!(total_grown, big);
    let (shrunk, total_shrunk) =
        replace_texture_budget(total_grown, grown, 2, 2, 2 * 2 * 4).unwrap();
    assert_eq!(shrunk, (4 + 1) * 4);
    assert_eq!(total_shrunk, shrunk);

    // Overflowing the budget fails closed without corrupting inputs.
    let near_cap = super::DEFAULT_RESIDENT_ASSET_BUDGET_BYTES - 16;
    assert!(replace_texture_budget(near_cap, 0, 8, 8, 8 * 8 * 4).is_err());
    assert!(replace_texture_budget(base, base, 0, 4, 0).is_err());
    assert!(replace_texture_budget(base, base, 4, 4, 4).is_err());
}
