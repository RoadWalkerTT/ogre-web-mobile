//! Internal index representation. Public GpuMesh uploads retain u32 buffers.
use super::*;

pub(crate) struct ResidentMesh {
    pub(crate) mesh: GpuMesh,
    pub(super) depth: Option<wgpu::Buffer>,
    pub(super) depth_welded: bool,
    pub(crate) format: wgpu::IndexFormat,
}

impl std::ops::Deref for ResidentMesh {
    type Target = GpuMesh;
    fn deref(&self) -> &Self::Target {
        &self.mesh
    }
}

fn can_pack(vertices: usize, indices: &[u32]) -> bool {
    // 0xffff is reserved for primitive restart on WebGL 2. Refuse malformed
    // indices rather than truncating them into valid references.
    vertices <= u16::MAX as usize
        && !indices.is_empty()
        && indices.iter().all(|&i| (i as usize) < vertices)
}

fn packed(indices: &[u32]) -> Vec<u16> {
    // Queue::write_buffer requires four-byte alignment even for an odd
    // triangle count. Padding is never included in the logical draw length.
    let mut result = Vec::with_capacity(indices.len().next_multiple_of(2));
    result.extend(indices.iter().map(|&i| i as u16));
    if result.len() % 2 != 0 {
        result.push(0);
    }
    result
}

impl ResidentMesh {
    pub(super) fn upload(
        device: &wgpu::Device,
        vertices: &[StreamVertex],
        indices: &[u32],
        cache: bool,
    ) -> Self {
        // Prepared poses and the optional triangle coverage kernel share a
        // u32 storage binding. Keep those streams on the original path.
        let narrow = cfg!(feature = "compact-indices")
            && !(cache && shadow_cache::eligible(vertices))
            && can_pack(vertices.len(), indices);
        let scratch;
        let (format, bytes) = if narrow {
            scratch = packed(indices);
            (wgpu::IndexFormat::Uint16, bytemuck::cast_slice(&scratch))
        } else {
            (wgpu::IndexFormat::Uint32, bytemuck::cast_slice(indices))
        };
        Self {
            depth: None,
            depth_welded: false,
            mesh: GpuMesh::from_stream(device, vertices, bytes, indices.len() as u32, cache),
            format,
        }
    }

    pub(super) fn prepare_small_caster(
        &mut self,
        device: &wgpu::Device,
        vertices: &[StreamVertex],
        indices: &[u32],
    ) {
        // Smaller index domains do not guarantee faster GPU execution.
        // Keep the native allocation opt-in, especially on Vulkan.
        if !cfg!(any(target_arch = "wasm32", feature = "native-caster-seams")) {
            return;
        }
        let Some(depth) = depth_order::small_caster(vertices, indices) else {
            return;
        };
        let scratch;
        let contents = match self.format {
            wgpu::IndexFormat::Uint16 => {
                scratch = packed(&depth);
                bytemuck::cast_slice(&scratch)
            }
            wgpu::IndexFormat::Uint32 => bytemuck::cast_slice(&depth),
        };
        self.depth = Some(
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("OgreWM rigid depth indices"),
                contents,
                usage: wgpu::BufferUsages::INDEX,
            }),
        );
        self.depth_welded = true;
    }

    pub(super) fn shadow_indices(&self) -> &wgpu::Buffer {
        self.depth.as_ref().unwrap_or(&self.index_buffer)
    }

    pub(super) fn write_indices(&self, queue: &wgpu::Queue, indices: &[u32]) {
        let scratch;
        let bytes = match self.format {
            wgpu::IndexFormat::Uint16 => {
                scratch = packed(indices);
                bytemuck::cast_slice(&scratch)
            }
            wgpu::IndexFormat::Uint32 => bytemuck::cast_slice(indices),
        };
        queue.write_buffer(&self.index_buffer, 0, bytes);
    }
}

impl PbrRenderer {
    /// Unique 16-bit buffers, unique 32-bit buffers, allocated index bytes
    /// (including padding) and equivalent u32 bytes. Aliases count only once.
    /// Intended for load-time diagnostics, outside the frame loop.
    pub fn index_buffer_stats(&self) -> [u64; 4] {
        let mut buffers: Vec<_> = self
            .gpu_meshes
            .values()
            .flat_map(|m| {
                std::iter::once((&m.index_buffer, m.format, m.index_count))
                    .chain(m.depth.as_ref().map(|b| (b, m.format, m.index_count)))
            })
            .collect();
        buffers.sort_unstable_by_key(|b| b.0);
        buffers.dedup_by_key(|b| b.0);
        let mut stats = [0; 4];
        for (buffer, format, count) in buffers {
            stats[usize::from(format == wgpu::IndexFormat::Uint32)] += 1;
            stats[2] += buffer.size();
            stats[3] += u64::from(count) * 4;
        }
        stats
    }

    /// Index upload size including the final alignment element, if present.
    pub fn index_buffer_bytes(&self, id: u32) -> Option<u64> {
        self.gpu_meshes.get(&id).map(|mesh| {
            mesh.index_buffer.size() + mesh.depth.as_ref().map_or(0, wgpu::Buffer::size)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn compact_indices_keep_order_padding_and_restart_sentinel() {
        assert!(can_pack(65535, &[65534, 0, 1]));
        assert!(!can_pack(65536, &[65535]));
        assert!(!can_pack(5, &[5]));
        assert!(!can_pack(5, &[u32::MAX]));
        assert!(!can_pack(0, &[]));
        assert_eq!(packed(&[65534, 0, 1]), [65534, 0, 1, 0]);
        assert_eq!(packed(&[3, 2, 1, 3, 1, 0]), [3, 2, 1, 3, 1, 0]);
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn odd_triangle_upload_and_reorder_have_matching_storage() {
        use bytemuck::Zeroable;
        let Ok(ctx) = pollster::block_on(crate::WgpuContext::initialize(
            &RenderConfig::default(),
            None,
        )) else {
            assert!(std::env::var_os("OGRE_REQUIRE_GPU_TESTS").is_none());
            return;
        };
        let vertices = [StreamVertex::zeroed(); 3];
        let mesh = ResidentMesh::upload(&ctx.device, &vertices, &[2, 0, 1], false);
        assert_eq!(mesh.index_count, 3);
        if cfg!(feature = "compact-indices") {
            assert_eq!(mesh.format, wgpu::IndexFormat::Uint16);
            assert_eq!(mesh.index_buffer.size(), 8);
        } else {
            assert_eq!(mesh.format, wgpu::IndexFormat::Uint32);
            assert_eq!(mesh.index_buffer.size(), 12);
        }
        mesh.write_indices(&ctx.queue, &[1, 2, 0]);
        ctx.queue.submit([]);
        let invalid = ResidentMesh::upload(&ctx.device, &vertices, &[2, 0, u32::MAX], false);
        assert_eq!(invalid.format, wgpu::IndexFormat::Uint32);
        let cube = MeshData::unit_cube("seams");
        let vertices = GpuMesh::vertices(&cube);
        let mut caster = ResidentMesh::upload(&ctx.device, &vertices, &cube.indices, false);
        assert_eq!(caster.shadow_indices(), &caster.index_buffer);
        caster.prepare_small_caster(&ctx.device, &vertices, &cube.indices);
        let enabled = cfg!(feature = "native-caster-seams");
        assert_eq!(caster.depth_welded, enabled);
        assert_eq!(caster.depth.is_some(), enabled);
        assert_eq!(caster.shadow_indices() != &caster.index_buffer, enabled);
        assert_eq!(caster.shadow_indices().size(), caster.index_buffer.size());
        let cacheable = vec![StreamVertex::zeroed(); 32768];
        assert!(shadow_cache::eligible(&cacheable));
        let mesh = ResidentMesh::upload(&ctx.device, &cacheable, &[0, 1, 2], true);
        assert_eq!(mesh.format, wgpu::IndexFormat::Uint32);
    }
}
