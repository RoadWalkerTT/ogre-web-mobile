use crate::error::AssetError;
use crate::mesh::{MeshData, Vertex};

const CHUNK_HEADER: u16 = 0x1000;
const CHUNK_MESH: u16 = 0x3000;
const CHUNK_SUBMESH: u16 = 0x4000;
const CHUNK_GEOMETRY: u16 = 0x5000;
const CHUNK_GEOMETRY_VERTEX_DECL: u16 = 0x5100;
const CHUNK_GEOMETRY_VERTEX_ELEMENT: u16 = 0x5110;
const CHUNK_GEOMETRY_VERTEX_BUFFER: u16 = 0x5200;
const CHUNK_GEOMETRY_VERTEX_BUFFER_DATA: u16 = 0x5210;

const VES_POSITION: u16 = 1;
const VES_NORMAL: u16 = 4;
const VES_TEXTURE_COORDINATES: u16 = 7;
const MAX_OGRE_VERTICES: usize = 2_000_000;
const MAX_OGRE_INDICES: usize = 6_000_000;
const MAX_OGRE_SUBMESHES: usize = 256;
const MAX_OGRE_DECODED_BYTES: usize = 128 * 1024 * 1024;

#[derive(Default)]
struct ImportBudgetTracker {
    total_vertices: usize,
    total_indices: usize,
    total_bytes: usize,
}

impl ImportBudgetTracker {
    fn account(&mut self, vertices: usize, indices: usize) -> Result<(), AssetError> {
        let next_vertices = self.total_vertices.checked_add(vertices).ok_or_else(|| {
            AssetError::OgreBinaryMesh("cumulative vertex count overflow".to_string())
        })?;
        let next_indices = self.total_indices.checked_add(indices).ok_or_else(|| {
            AssetError::OgreBinaryMesh("cumulative index count overflow".to_string())
        })?;
        let added_bytes = vertices
            .checked_mul(std::mem::size_of::<Vertex>())
            .and_then(|vb| {
                indices
                    .checked_mul(std::mem::size_of::<u32>())
                    .and_then(|ib| vb.checked_add(ib))
            })
            .ok_or_else(|| {
                AssetError::OgreBinaryMesh("decoded mesh byte budget overflow".to_string())
            })?;
        let next_bytes = self.total_bytes.checked_add(added_bytes).ok_or_else(|| {
            AssetError::OgreBinaryMesh("cumulative decoded byte budget overflow".to_string())
        })?;
        if next_vertices > MAX_OGRE_VERTICES
            || next_indices > MAX_OGRE_INDICES
            || next_bytes > MAX_OGRE_DECODED_BYTES
        {
            return Err(AssetError::OgreBinaryMesh(format!(
                "binary .mesh exceeds cumulative import budget (vertices={next_vertices}/{MAX_OGRE_VERTICES}, indices={next_indices}/{MAX_OGRE_INDICES}, bytes={next_bytes}/{MAX_OGRE_DECODED_BYTES})"
            )));
        }
        self.total_vertices = next_vertices;
        self.total_indices = next_indices;
        self.total_bytes = next_bytes;
        Ok(())
    }
}

#[derive(Debug, Clone, Copy)]
struct VertexElem {
    source: u16,
    semantic: u16,
    offset: u16,
}

struct Cursor<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Cursor<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, pos: 0 }
    }

    fn remaining(&self) -> usize {
        self.bytes.len().saturating_sub(self.pos)
    }

    fn read_u8(&mut self) -> Result<u8, AssetError> {
        if self.remaining() < 1 {
            return Err(AssetError::OgreBinaryMesh(
                "unexpected EOF reading u8".into(),
            ));
        }
        let v = self.bytes[self.pos];
        self.pos += 1;
        Ok(v)
    }

    fn read_u16(&mut self) -> Result<u16, AssetError> {
        if self.remaining() < 2 {
            return Err(AssetError::OgreBinaryMesh(
                "unexpected EOF reading u16".into(),
            ));
        }
        let v = u16::from_le_bytes([self.bytes[self.pos], self.bytes[self.pos + 1]]);
        self.pos += 2;
        Ok(v)
    }

    fn read_u32(&mut self) -> Result<u32, AssetError> {
        if self.remaining() < 4 {
            return Err(AssetError::OgreBinaryMesh(
                "unexpected EOF reading u32".into(),
            ));
        }
        let v = u32::from_le_bytes([
            self.bytes[self.pos],
            self.bytes[self.pos + 1],
            self.bytes[self.pos + 2],
            self.bytes[self.pos + 3],
        ]);
        self.pos += 4;
        Ok(v)
    }

    fn read_string_line(&mut self) -> Result<String, AssetError> {
        let start = self.pos;
        while self.pos < self.bytes.len() && self.bytes[self.pos] != b'\n' {
            self.pos += 1;
        }
        let s = String::from_utf8_lossy(&self.bytes[start..self.pos])
            .trim_end_matches('\r')
            .to_string();
        if self.pos < self.bytes.len() && self.bytes[self.pos] == b'\n' {
            self.pos += 1;
        }
        Ok(s)
    }

    fn read_slice(&mut self, len: usize) -> Result<&'a [u8], AssetError> {
        if self.remaining() < len {
            return Err(AssetError::OgreBinaryMesh(
                "unexpected EOF reading slice".into(),
            ));
        }
        let slice = &self.bytes[self.pos..self.pos + len];
        self.pos += len;
        Ok(slice)
    }
}

/// Parses classic OGRE binary `.mesh` files (`MeshSerializer_v1.40` through `v1.100`)
/// supporting shared or per-submesh geometry, 16-bit and 32-bit index buffers.
pub fn parse_ogre_binary_mesh(bytes: &[u8]) -> Result<Vec<MeshData>, AssetError> {
    let mut cur = Cursor::new(bytes);
    let header_id = cur.read_u16()?;
    if header_id != CHUNK_HEADER {
        return Err(AssetError::OgreBinaryMesh(format!(
            "expected M_HEADER (0x1000), got 0x{header_id:04X}"
        )));
    }
    let version = cur.read_string_line()?;
    if !version.starts_with("[MeshSerializer_v1.") {
        return Err(AssetError::OgreBinaryMesh(format!(
            "unsupported OGRE mesh serializer header '{version}'"
        )));
    }

    let mut shared_vertices: Vec<Vertex> = Vec::new();
    let mut meshes: Vec<MeshData> = Vec::new();
    let mut budget = ImportBudgetTracker::default();

    while cur.remaining() >= 6 {
        let chunk_start = cur.pos;
        let chunk_id = cur.read_u16()?;
        let chunk_len = cur.read_u32()? as usize;
        let Some(chunk_end) = chunk_start.checked_add(chunk_len) else {
            return Err(AssetError::OgreBinaryMesh(format!(
                "overflow in chunk 0x{chunk_id:04X} length {chunk_len}"
            )));
        };
        if chunk_len < 6 || chunk_end > bytes.len() {
            return Err(AssetError::OgreBinaryMesh(format!(
                "invalid chunk 0x{chunk_id:04X} length {chunk_len}"
            )));
        }

        if chunk_id == CHUNK_MESH {
            let _skeletally_animated = cur.read_u8()?;
            while cur.pos + 6 <= chunk_end {
                let sub_start = cur.pos;
                let sub_id = cur.read_u16()?;
                let sub_len = cur.read_u32()? as usize;
                let Some(sub_end) = sub_start.checked_add(sub_len) else {
                    break;
                };
                if sub_len < 6 || sub_end > chunk_end {
                    break;
                }
                match sub_id {
                    CHUNK_GEOMETRY => {
                        shared_vertices = parse_geometry_chunk(&bytes[cur.pos..sub_end])?;
                    }
                    CHUNK_SUBMESH => {
                        if meshes.len() >= MAX_OGRE_SUBMESHES {
                            return Err(AssetError::OgreBinaryMesh(format!(
                                "binary .mesh exceeds maximum submesh count ({MAX_OGRE_SUBMESHES})"
                            )));
                        }
                        let submesh = parse_submesh_chunk(
                            &bytes[cur.pos..sub_end],
                            &shared_vertices,
                            &mut budget,
                        )?;
                        meshes.push(submesh);
                    }
                    _ => {}
                }
                cur.pos = sub_end;
            }
        }
        cur.pos = chunk_end;
    }

    if meshes.is_empty() {
        return Err(AssetError::OgreBinaryMesh(
            "binary .mesh contained no submeshes".to_string(),
        ));
    }
    Ok(meshes)
}

fn parse_submesh_chunk(
    chunk_body: &[u8],
    shared_vertices: &[Vertex],
    budget: &mut ImportBudgetTracker,
) -> Result<MeshData, AssetError> {
    let mut cur = Cursor::new(chunk_body);
    let material_name = cur.read_string_line()?;
    let use_shared_vertices = cur.read_u8()? != 0;
    let index_count = cur.read_u32()? as usize;
    let indexes_32bit = cur.read_u8()? != 0;
    let elem_bytes = if indexes_32bit { 4usize } else { 2usize };
    let required_bytes = index_count.checked_mul(elem_bytes).ok_or_else(|| {
        AssetError::OgreBinaryMesh("index buffer byte length overflow".to_string())
    })?;
    if index_count > MAX_OGRE_INDICES || required_bytes > cur.remaining() {
        return Err(AssetError::OgreBinaryMesh(format!(
            "invalid submesh index_count {index_count} for remaining {} bytes",
            cur.remaining()
        )));
    }

    let mut indices = Vec::new();
    indices.try_reserve_exact(index_count).map_err(|_| {
        AssetError::OgreBinaryMesh("failed to allocate submesh index buffer".to_string())
    })?;
    if indexes_32bit {
        for _ in 0..index_count {
            indices.push(cur.read_u32()?);
        }
    } else {
        for _ in 0..index_count {
            indices.push(u32::from(cur.read_u16()?));
        }
    }

    let mut local_vertices = Vec::new();
    while cur.remaining() >= 6 {
        let sub_start = cur.pos;
        let sub_id = cur.read_u16()?;
        let sub_len = cur.read_u32()? as usize;
        let Some(sub_end) = sub_start.checked_add(sub_len) else {
            break;
        };
        if sub_len < 6 || sub_end > chunk_body.len() {
            break;
        }
        if sub_id == CHUNK_GEOMETRY {
            local_vertices = parse_geometry_chunk(&chunk_body[cur.pos..sub_end])?;
        }
        cur.pos = sub_end;
    }

    let (vertices, final_indices) = if use_shared_vertices {
        // Validate every index against shared_vertices and compact only referenced vertices
        // so multiple submeshes cannot amplify shared geometry into unbounded allocations.
        let mut remap = std::collections::HashMap::<u32, u32>::new();
        let mut compacted_vertices = Vec::<Vertex>::new();
        let mut remapped_indices = Vec::<u32>::new();
        remapped_indices
            .try_reserve_exact(indices.len())
            .map_err(|_| {
                AssetError::OgreBinaryMesh("failed to allocate remapped index buffer".to_string())
            })?;
        let max_new_verts = MAX_OGRE_VERTICES.saturating_sub(budget.total_vertices);
        for idx in indices {
            let Some(&v) = shared_vertices.get(idx as usize) else {
                return Err(AssetError::OgreBinaryMesh(format!(
                    "submesh index {idx} out of bounds for shared vertex count {}",
                    shared_vertices.len()
                )));
            };
            let next_idx = if let Some(&existing) = remap.get(&idx) {
                existing
            } else {
                if compacted_vertices.len() >= max_new_verts {
                    return Err(AssetError::OgreBinaryMesh(
                        "binary .mesh exceeds cumulative vertex budget".to_string(),
                    ));
                }
                let assigned = compacted_vertices.len() as u32;
                compacted_vertices.push(v);
                remap.insert(idx, assigned);
                assigned
            };
            remapped_indices.push(next_idx);
        }
        budget.account(compacted_vertices.len(), remapped_indices.len())?;
        (compacted_vertices, remapped_indices)
    } else {
        for &idx in &indices {
            if idx as usize >= local_vertices.len() {
                return Err(AssetError::OgreBinaryMesh(format!(
                    "submesh index {idx} out of bounds for local vertex count {}",
                    local_vertices.len()
                )));
            }
        }
        budget.account(local_vertices.len(), indices.len())?;
        (local_vertices, indices)
    };

    Ok(MeshData {
        name: if material_name.is_empty() {
            "OgreBinarySubmesh".to_string()
        } else {
            material_name
        },
        vertices,
        indices: final_indices,
        morph_targets: Vec::new(),
        tangents: Vec::new(),
    })
}

fn parse_geometry_chunk(chunk_body: &[u8]) -> Result<Vec<Vertex>, AssetError> {
    let mut cur = Cursor::new(chunk_body);
    let vertex_count = cur.read_u32()? as usize;
    // Guard against OOM allocation from malformed binary headers (minimum 12 bytes per vertex position).
    if vertex_count > MAX_OGRE_VERTICES || vertex_count.saturating_mul(12) > chunk_body.len() {
        return Err(AssetError::OgreBinaryMesh(format!(
            "invalid geometry vertex_count {vertex_count} for chunk size {}",
            chunk_body.len()
        )));
    }
    let mut elements: Vec<VertexElem> = Vec::new();
    let mut vertices: Vec<Vertex> = Vec::new();
    vertices.try_reserve_exact(vertex_count).map_err(|_| {
        AssetError::OgreBinaryMesh("failed to allocate geometry vertex buffer".to_string())
    })?;
    vertices.resize(
        vertex_count,
        Vertex::new([0.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0]),
    );

    while cur.remaining() >= 6 {
        let sub_start = cur.pos;
        let sub_id = cur.read_u16()?;
        let sub_len = cur.read_u32()? as usize;
        let Some(sub_end) = sub_start.checked_add(sub_len) else {
            break;
        };
        if sub_len < 6 || sub_end > chunk_body.len() {
            break;
        }

        match sub_id {
            CHUNK_GEOMETRY_VERTEX_DECL => {
                let mut decl_cur = Cursor::new(&chunk_body[cur.pos..sub_end]);
                while decl_cur.remaining() >= 6 {
                    let elem_start = decl_cur.pos;
                    let elem_id = decl_cur.read_u16()?;
                    let elem_len = decl_cur.read_u32()? as usize;
                    let Some(elem_end) = elem_start.checked_add(elem_len) else {
                        break;
                    };
                    if elem_len < 6 || elem_end > (sub_end - cur.pos) {
                        break;
                    }
                    if elem_id == CHUNK_GEOMETRY_VERTEX_ELEMENT {
                        let source = decl_cur.read_u16()?;
                        let _elem_type = decl_cur.read_u16()?;
                        let semantic = decl_cur.read_u16()?;
                        let offset = decl_cur.read_u16()?;
                        let _index = decl_cur.read_u16()?;
                        elements.push(VertexElem {
                            source,
                            semantic,
                            offset,
                        });
                    }
                    decl_cur.pos = elem_end;
                }
            }
            CHUNK_GEOMETRY_VERTEX_BUFFER => {
                let mut vb_cur = Cursor::new(&chunk_body[cur.pos..sub_end]);
                let bind_index = vb_cur.read_u16()?;
                let vertex_size = vb_cur.read_u16()? as usize;
                if vb_cur.remaining() >= 6 {
                    let data_id = vb_cur.read_u16()?;
                    let data_len = vb_cur.read_u32()? as usize;
                    if data_id == CHUNK_GEOMETRY_VERTEX_BUFFER_DATA && data_len >= 6 {
                        let raw_len = vertex_count.checked_mul(vertex_size).ok_or_else(|| {
                            AssetError::OgreBinaryMesh(
                                "vertex buffer byte length overflow".to_string(),
                            )
                        })?;
                        let raw = vb_cur.read_slice(raw_len)?;
                        for (v_idx, vertex) in vertices.iter_mut().enumerate() {
                            let base = v_idx * vertex_size;
                            for elem in elements.iter().filter(|e| e.source == bind_index) {
                                let Some(off) = base.checked_add(elem.offset as usize) else {
                                    continue;
                                };
                                match elem.semantic {
                                    VES_POSITION if off + 12 <= raw.len() => {
                                        vertex.position = [
                                            read_f32_le(raw, off),
                                            read_f32_le(raw, off + 4),
                                            read_f32_le(raw, off + 8),
                                        ];
                                    }
                                    VES_NORMAL if off + 12 <= raw.len() => {
                                        vertex.normal = [
                                            read_f32_le(raw, off),
                                            read_f32_le(raw, off + 4),
                                            read_f32_le(raw, off + 8),
                                        ];
                                    }
                                    VES_TEXTURE_COORDINATES if off + 8 <= raw.len() => {
                                        vertex.uv =
                                            [read_f32_le(raw, off), read_f32_le(raw, off + 4)];
                                    }
                                    _ => {}
                                }
                            }
                        }
                    }
                }
            }
            _ => {}
        }
        cur.pos = sub_end;
    }

    Ok(vertices)
}

fn read_f32_le(buf: &[u8], offset: usize) -> f32 {
    f32::from_le_bytes([
        buf[offset],
        buf[offset + 1],
        buf[offset + 2],
        buf[offset + 3],
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wrap_chunk(id: u16, payload: &[u8]) -> Vec<u8> {
        let len = (6 + payload.len()) as u32;
        let mut out = Vec::with_capacity(len as usize);
        out.extend_from_slice(&id.to_le_bytes());
        out.extend_from_slice(&len.to_le_bytes());
        out.extend_from_slice(payload);
        out
    }

    #[test]
    fn parses_classic_ogre_binary_mesh_v1_100() {
        // Build vertex declaration chunk (Position @ 0, Normal @ 12, UV @ 24)
        let mut decl_body = Vec::new();
        for &(semantic, offset) in &[
            (VES_POSITION, 0u16),
            (VES_NORMAL, 12u16),
            (VES_TEXTURE_COORDINATES, 24u16),
        ] {
            let mut elem = Vec::new();
            elem.extend_from_slice(&0u16.to_le_bytes()); // source
            elem.extend_from_slice(&2u16.to_le_bytes()); // VET_FLOAT3/2
            elem.extend_from_slice(&semantic.to_le_bytes());
            elem.extend_from_slice(&offset.to_le_bytes());
            elem.extend_from_slice(&0u16.to_le_bytes()); // index
            decl_body.extend_from_slice(&wrap_chunk(CHUNK_GEOMETRY_VERTEX_ELEMENT, &elem));
        }
        let decl_chunk = wrap_chunk(CHUNK_GEOMETRY_VERTEX_DECL, &decl_body);

        // Build vertex buffer data (3 vertices * 32 bytes: pos[3] + norm[3] + uv[2])
        let verts: [[f32; 8]; 3] = [
            [0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.5, 0.0],
            [-1.0, -1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 1.0],
            [1.0, -1.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        ];
        let vb_data_chunk = wrap_chunk(
            CHUNK_GEOMETRY_VERTEX_BUFFER_DATA,
            bytemuck::cast_slice(&verts),
        );
        let mut vb_body = Vec::new();
        vb_body.extend_from_slice(&0u16.to_le_bytes()); // bind index
        vb_body.extend_from_slice(&32u16.to_le_bytes()); // vertex size
        vb_body.extend_from_slice(&vb_data_chunk);
        let vb_chunk = wrap_chunk(CHUNK_GEOMETRY_VERTEX_BUFFER, &vb_body);

        let mut geom_body = Vec::new();
        geom_body.extend_from_slice(&3u32.to_le_bytes());
        geom_body.extend_from_slice(&decl_chunk);
        geom_body.extend_from_slice(&vb_chunk);
        let geom_chunk = wrap_chunk(CHUNK_GEOMETRY, &geom_body);

        // Build submesh chunk
        let mut sub_body = Vec::new();
        sub_body.extend_from_slice(b"Examples/BinarySteel\n");
        sub_body.push(0); // own geometry
        sub_body.extend_from_slice(&3u32.to_le_bytes()); // 3 indices
        sub_body.push(0); // 16-bit indices
        for idx in [0u16, 1u16, 2u16] {
            sub_body.extend_from_slice(&idx.to_le_bytes());
        }
        sub_body.extend_from_slice(&geom_chunk);
        let sub_chunk = wrap_chunk(CHUNK_SUBMESH, &sub_body);

        let mut mesh_body = Vec::new();
        mesh_body.push(0); // not skeletally animated
        mesh_body.extend_from_slice(&sub_chunk);
        let mesh_chunk = wrap_chunk(CHUNK_MESH, &mesh_body);

        let mut file = Vec::new();
        file.extend_from_slice(&CHUNK_HEADER.to_le_bytes());
        file.extend_from_slice(b"[MeshSerializer_v1.100]\n");
        file.extend_from_slice(&mesh_chunk);

        let parsed = parse_ogre_binary_mesh(&file).unwrap();
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].name, "Examples/BinarySteel");
        assert_eq!(parsed[0].vertices.len(), 3);
        assert_eq!(parsed[0].vertices[0].position, [0.0, 1.0, 0.0]);
        assert_eq!(parsed[0].indices, vec![0, 1, 2]);
    }

    #[test]
    fn rejects_malformed_binary_mesh_oom_and_overflow() {
        // Malformed submesh claiming u32::MAX indices inside a tiny payload must return Err, never OOM.
        let mut sub_body = Vec::new();
        sub_body.extend_from_slice(b"Malicious\n");
        sub_body.push(0); // own geometry
        sub_body.extend_from_slice(&u32::MAX.to_le_bytes()); // huge index_count
        sub_body.push(1); // 32-bit indices
        let sub_chunk = wrap_chunk(CHUNK_SUBMESH, &sub_body);

        let mut mesh_body = Vec::new();
        mesh_body.push(0);
        mesh_body.extend_from_slice(&sub_chunk);
        let mesh_chunk = wrap_chunk(CHUNK_MESH, &mesh_body);

        let mut file = Vec::new();
        file.extend_from_slice(&CHUNK_HEADER.to_le_bytes());
        file.extend_from_slice(b"[MeshSerializer_v1.100]\n");
        file.extend_from_slice(&mesh_chunk);

        assert!(parse_ogre_binary_mesh(&file).is_err());

        // Malformed geometry claiming huge vertex_count inside a 10-byte chunk.
        let geom_body = u32::MAX.to_le_bytes();
        assert!(parse_geometry_chunk(&geom_body).is_err());
    }

    #[test]
    fn compacts_shared_vertices_per_submesh_and_rejects_oob_indices() {
        let mut decl_body = Vec::new();
        let mut elem = Vec::new();
        elem.extend_from_slice(&0u16.to_le_bytes());
        elem.extend_from_slice(&2u16.to_le_bytes());
        elem.extend_from_slice(&VES_POSITION.to_le_bytes());
        elem.extend_from_slice(&0u16.to_le_bytes());
        elem.extend_from_slice(&0u16.to_le_bytes());
        decl_body.extend_from_slice(&wrap_chunk(CHUNK_GEOMETRY_VERTEX_ELEMENT, &elem));
        let decl_chunk = wrap_chunk(CHUNK_GEOMETRY_VERTEX_DECL, &decl_body);

        // 100 shared vertices, each 12 bytes (position only).
        let mut raw_verts = Vec::<[f32; 3]>::with_capacity(100);
        for i in 0..100 {
            raw_verts.push([i as f32, 0.0, 0.0]);
        }
        let vb_data = wrap_chunk(
            CHUNK_GEOMETRY_VERTEX_BUFFER_DATA,
            bytemuck::cast_slice(&raw_verts),
        );
        let mut vb_body = Vec::new();
        vb_body.extend_from_slice(&0u16.to_le_bytes());
        vb_body.extend_from_slice(&12u16.to_le_bytes());
        vb_body.extend_from_slice(&vb_data);
        let vb_chunk = wrap_chunk(CHUNK_GEOMETRY_VERTEX_BUFFER, &vb_body);

        let mut geom_body = Vec::new();
        geom_body.extend_from_slice(&100u32.to_le_bytes());
        geom_body.extend_from_slice(&decl_chunk);
        geom_body.extend_from_slice(&vb_chunk);
        let shared_geom_chunk = wrap_chunk(CHUNK_GEOMETRY, &geom_body);

        // 4 submeshes each referencing only 3 distinct vertices from the 100-vertex shared pool.
        let mut mesh_body = vec![0u8];
        mesh_body.extend_from_slice(&shared_geom_chunk);
        for s in 0..4u16 {
            let mut sub_body = Vec::new();
            sub_body.extend_from_slice(format!("Mat_{s}\n").as_bytes());
            sub_body.push(1); // use_shared_vertices = true
            sub_body.extend_from_slice(&3u32.to_le_bytes());
            sub_body.push(0); // 16-bit indices
            for idx in [s * 3, s * 3 + 1, s * 3 + 2] {
                sub_body.extend_from_slice(&idx.to_le_bytes());
            }
            mesh_body.extend_from_slice(&wrap_chunk(CHUNK_SUBMESH, &sub_body));
        }

        let mut file = Vec::new();
        file.extend_from_slice(&CHUNK_HEADER.to_le_bytes());
        file.extend_from_slice(b"[MeshSerializer_v1.100]\n");
        file.extend_from_slice(&wrap_chunk(CHUNK_MESH, &mesh_body));

        let parsed = parse_ogre_binary_mesh(&file).expect("valid shared geometry mesh");
        assert_eq!(parsed.len(), 4);
        for (s, sub) in parsed.iter().enumerate() {
            assert_eq!(sub.vertices.len(), 3, "shared vertices must be compacted");
            assert_eq!(sub.indices, vec![0, 1, 2]);
            assert_eq!(sub.vertices[0].position[0], (s * 3) as f32);
        }

        // Now craft an out-of-bounds index (999 >= 100) and confirm rejection.
        let mut oob_mesh_body = vec![0u8];
        oob_mesh_body.extend_from_slice(&shared_geom_chunk);
        let mut bad_sub = Vec::new();
        bad_sub.extend_from_slice(b"BadOob\n");
        bad_sub.push(1);
        bad_sub.extend_from_slice(&3u32.to_le_bytes());
        bad_sub.push(0);
        for idx in [0u16, 1u16, 999u16] {
            bad_sub.extend_from_slice(&idx.to_le_bytes());
        }
        oob_mesh_body.extend_from_slice(&wrap_chunk(CHUNK_SUBMESH, &bad_sub));

        let mut bad_file = Vec::new();
        bad_file.extend_from_slice(&CHUNK_HEADER.to_le_bytes());
        bad_file.extend_from_slice(b"[MeshSerializer_v1.100]\n");
        bad_file.extend_from_slice(&wrap_chunk(CHUNK_MESH, &oob_mesh_body));
        assert!(parse_ogre_binary_mesh(&bad_file).is_err());
    }
}
