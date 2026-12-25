use crate::error::AssetError;

/// Official 12-byte KTX2 file identifier (`«KTX 20»\r\n\x1A\n`).
pub const KTX2_IDENTIFIER: [u8; 12] = [
    0xAB, 0x4B, 0x54, 0x58, 0x20, 0x32, 0x30, 0xBB, 0x0D, 0x0A, 0x1A, 0x0A,
];

/// KTX2 supercompression scheme identifiers.
pub const KTX2_SUPERCOMPRESSION_NONE: u32 = 0;
pub const KTX2_SUPERCOMPRESSION_BASIS_LZ: u32 = 1;
pub const KTX2_SUPERCOMPRESSION_ZSTD: u32 = 2;

/// Maximum uncompressed KTX2 base mip payload permitted during Zstd inflation (64 MiB).
pub const MAX_KTX2_UNCOMPRESSED_BYTES: usize = 64 * 1024 * 1024;

/// Preferred GPU target format requested when decoding/transcoding KTX2 containers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ktx2TranscodeTarget {
    Rgba8,
    Bc7,
    Etc2,
    Astc4x4,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextureFormat {
    Rgba8UnormSrgb,
    Rgba8Unorm,
    Ktx2Compressed {
        vk_format: u32,
        supercompression: u32,
    },
}

/// Parsed KTX2 80-byte container header for GPU-compressed mobile/web texture streaming.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ktx2Header {
    pub vk_format: u32,
    pub type_size: u32,
    pub pixel_width: u32,
    pub pixel_height: u32,
    pub pixel_depth: u32,
    pub layer_count: u32,
    pub face_count: u32,
    pub level_count: u32,
    pub supercompression_scheme: u32,
}

/// Validates and decodes the 80-byte KTX2 container header without allocating full payloads.
pub fn parse_ktx2_header(bytes: &[u8]) -> Result<Ktx2Header, AssetError> {
    if bytes.len() < 80 {
        return Err(AssetError::InvalidKtx2(
            "buffer shorter than 80-byte KTX2 header".to_string(),
        ));
    }
    if bytes[..12] != KTX2_IDENTIFIER {
        return Err(AssetError::InvalidKtx2(
            "missing KTX2 magic bytes".to_string(),
        ));
    }
    let read_u32 = |offset: usize| -> u32 {
        u32::from_le_bytes([
            bytes[offset],
            bytes[offset + 1],
            bytes[offset + 2],
            bytes[offset + 3],
        ])
    };
    let pixel_width = read_u32(20);
    let pixel_height = read_u32(24).max(1);
    if pixel_width == 0 {
        return Err(AssetError::InvalidKtx2(
            "pixelWidth must be non-zero".to_string(),
        ));
    }

    Ok(Ktx2Header {
        vk_format: read_u32(12),
        type_size: read_u32(16),
        pixel_width,
        pixel_height,
        pixel_depth: read_u32(28),
        layer_count: read_u32(32),
        face_count: read_u32(36).max(1),
        level_count: read_u32(40).max(1),
        supercompression_scheme: read_u32(44),
    })
}

/// Single mip-level byte range inside a KTX2 container.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ktx2Level {
    pub byte_offset: u64,
    pub byte_length: u64,
    pub uncompressed_byte_length: u64,
}

/// Decoded KTX2 container header, mip level table, and base level payload bytes.
#[derive(Debug, Clone)]
pub struct Ktx2Image {
    pub header: Ktx2Header,
    pub levels: Vec<Ktx2Level>,
    pub level0_bytes: Vec<u8>,
}

/// Parses a KTX2 header plus its mip-level index table and extracts level 0 payload bytes.
pub fn parse_ktx2_levels(bytes: &[u8]) -> Result<Ktx2Image, AssetError> {
    let header = parse_ktx2_header(bytes)?;
    let level_count = header.level_count.max(1) as usize;
    let index_end = level_count
        .checked_mul(24)
        .and_then(|n| 80usize.checked_add(n))
        .ok_or_else(|| AssetError::InvalidKtx2("KTX2 levelCount overflow".to_string()))?;
    if bytes.len() < index_end {
        return Err(AssetError::InvalidKtx2(
            "buffer shorter than KTX2 level index table".to_string(),
        ));
    }

    let read_u64 = |offset: usize| -> u64 {
        u64::from_le_bytes([
            bytes[offset],
            bytes[offset + 1],
            bytes[offset + 2],
            bytes[offset + 3],
            bytes[offset + 4],
            bytes[offset + 5],
            bytes[offset + 6],
            bytes[offset + 7],
        ])
    };

    let mut levels = Vec::with_capacity(level_count);
    for i in 0..level_count {
        let base = 80 + i * 24;
        levels.push(Ktx2Level {
            byte_offset: read_u64(base),
            byte_length: read_u64(base + 8),
            uncompressed_byte_length: read_u64(base + 16),
        });
    }

    let l0 = levels[0];
    let start = usize::try_from(l0.byte_offset)
        .map_err(|_| AssetError::InvalidKtx2("KTX2 level 0 offset overflow".to_string()))?;
    let length = usize::try_from(l0.byte_length)
        .map_err(|_| AssetError::InvalidKtx2("KTX2 level 0 length overflow".to_string()))?;
    let end = start
        .checked_add(length)
        .ok_or_else(|| AssetError::InvalidKtx2("KTX2 level 0 range overflow".to_string()))?;
    if start < index_end || end > bytes.len() {
        return Err(AssetError::InvalidKtx2(
            "KTX2 level 0 byte range out of bounds".to_string(),
        ));
    }

    Ok(Ktx2Image {
        header,
        levels,
        level0_bytes: bytes[start..end].to_vec(),
    })
}

#[derive(Debug, Clone)]
pub struct TextureData {
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub format: TextureFormat,
    pub bytes: Vec<u8>,
}

impl TextureData {
    /// Decodes a KTX2 buffer into a GPU-uploadable [`TextureData`] (supports uncompressed RGBA8
    /// and hardware-compressed BC7 / ETC2 / ASTC payloads without supercompression).
    pub fn from_ktx2_bytes(name: impl Into<String>, bytes: &[u8]) -> Result<Self, AssetError> {
        let img = parse_ktx2_levels(bytes)?;
        let format = match (img.header.vk_format, img.header.supercompression_scheme) {
            (37, 0) => TextureFormat::Rgba8Unorm,
            (43, 0) => TextureFormat::Rgba8UnormSrgb,
            (vk_format, supercompression) => TextureFormat::Ktx2Compressed {
                vk_format,
                supercompression,
            },
        };
        Ok(Self {
            name: name.into(),
            width: img.header.pixel_width,
            height: img.header.pixel_height,
            format,
            bytes: img.level0_bytes,
        })
    }

    /// Decodes a KTX2 buffer with optional Zstd supercompression inflation (`ktx2-transcode`
    /// feature). Enforces [`MAX_KTX2_UNCOMPRESSED_BYTES`] pre-allocation and during streaming
    /// inflation to prevent decompression bombs.
    #[cfg(feature = "ktx2-transcode")]
    pub fn from_ktx2_bytes_transcoded(
        name: impl Into<String>,
        bytes: &[u8],
        _target: Ktx2TranscodeTarget,
    ) -> Result<Self, AssetError> {
        use std::io::Read;

        let img = parse_ktx2_levels(bytes)?;
        match img.header.supercompression_scheme {
            KTX2_SUPERCOMPRESSION_NONE => Self::from_ktx2_bytes(name, bytes),
            KTX2_SUPERCOMPRESSION_ZSTD => {
                let declared = usize::try_from(img.levels[0].uncompressed_byte_length)
                    .map_err(|_| AssetError::InvalidKtx2("KTX2 uncompressed length overflow".into()))?;
                if declared == 0 || declared > MAX_KTX2_UNCOMPRESSED_BYTES {
                    return Err(AssetError::InvalidKtx2(format!(
                        "KTX2 Zstd uncompressed size ({declared} bytes) outside allowed limit ({MAX_KTX2_UNCOMPRESSED_BYTES} bytes)"
                    )));
                }
                let mut decoder = ruzstd::decoding::StreamingDecoder::new(img.level0_bytes.as_slice())
                    .map_err(|err| AssetError::InvalidKtx2(format!("KTX2 Zstd header error: {err}")))?;
                let mut inflated = Vec::new();
                inflated.try_reserve_exact(declared).map_err(|_| {
                    AssetError::InvalidKtx2("failed to allocate KTX2 Zstd output buffer".into())
                })?;
                let mut bounded = (&mut decoder).take((declared as u64).saturating_add(1));
                bounded
                    .read_to_end(&mut inflated)
                    .map_err(|err| AssetError::InvalidKtx2(format!("KTX2 Zstd decode error: {err}")))?;
                if inflated.len() != declared {
                    return Err(AssetError::InvalidKtx2(format!(
                        "KTX2 Zstd inflated size ({}) does not match declared uncompressedByteLength ({declared})",
                        inflated.len()
                    )));
                }
                let format = match img.header.vk_format {
                    37 => TextureFormat::Rgba8Unorm,
                    43 => TextureFormat::Rgba8UnormSrgb,
                    vk_format => TextureFormat::Ktx2Compressed {
                        vk_format,
                        supercompression: KTX2_SUPERCOMPRESSION_NONE,
                    },
                };
                Ok(Self {
                    name: name.into(),
                    width: img.header.pixel_width,
                    height: img.header.pixel_height,
                    format,
                    bytes: inflated,
                })
            }
            KTX2_SUPERCOMPRESSION_BASIS_LZ => Err(AssetError::InvalidKtx2(
                "KTX2 BasisLZ supercompression requires external BasisU transcoding; pre-transcode to Zstd-compressed BC7/ETC2/ASTC/RGBA8 KTX2".into(),
            )),
            other => Err(AssetError::InvalidKtx2(format!(
                "unsupported KTX2 supercompression scheme {other}"
            ))),
        }
    }

    pub fn solid_rgba(name: impl Into<String>, rgba: [u8; 4], srgb: bool) -> Self {
        Self {
            name: name.into(),
            width: 1,
            height: 1,
            format: if srgb {
                TextureFormat::Rgba8UnormSrgb
            } else {
                TextureFormat::Rgba8Unorm
            },
            bytes: rgba.to_vec(),
        }
    }

    /// Generates a procedural RGBA8 checkerboard albedo texture for PBR verification.
    pub fn procedural_checkerboard(
        name: impl Into<String>,
        size: u32,
        cells: u32,
        color_a: [u8; 4],
        color_b: [u8; 4],
    ) -> Self {
        let size = size.max(2);
        let cells = cells.max(1);
        let cell_size = (size / cells).max(1);
        let mut bytes = Vec::with_capacity((size * size * 4) as usize);
        for y in 0..size {
            for x in 0..size {
                let even = ((x / cell_size) + (y / cell_size)).is_multiple_of(2);
                bytes.extend_from_slice(if even { &color_a } else { &color_b });
            }
        }
        Self {
            name: name.into(),
            width: size,
            height: size,
            format: TextureFormat::Rgba8UnormSrgb,
            bytes,
        }
    }

    /// Generates a procedural tangent-space normal map with beveled panel lines.
    pub fn procedural_panel_normal(name: impl Into<String>, size: u32) -> Self {
        let size = size.max(4);
        let mut bytes = Vec::with_capacity((size * size * 4) as usize);
        let border = (size / 12).max(1);
        for y in 0..size {
            for x in 0..size {
                let (nx, ny): (f32, f32) = if x < border {
                    (-0.45, 0.0)
                } else if x >= size - border {
                    (0.45, 0.0)
                } else if y < border {
                    (0.0, -0.45)
                } else if y >= size - border {
                    (0.0, 0.45)
                } else {
                    (0.0, 0.0)
                };
                let nz = (1.0 - nx * nx - ny * ny).max(0.0).sqrt();
                let r = ((nx * 0.5 + 0.5) * 255.0) as u8;
                let g = ((ny * 0.5 + 0.5) * 255.0) as u8;
                let b = ((nz * 0.5 + 0.5) * 255.0) as u8;
                bytes.extend_from_slice(&[r, g, b, 255]);
            }
        }
        Self {
            name: name.into(),
            width: size,
            height: size,
            format: TextureFormat::Rgba8Unorm,
            bytes,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_valid_ktx2_header() {
        let mut buf = vec![0u8; 80];
        buf[..12].copy_from_slice(&KTX2_IDENTIFIER);
        buf[12..16].copy_from_slice(&37u32.to_le_bytes()); // VK_FORMAT_R8G8B8A8_UNORM
        buf[16..20].copy_from_slice(&1u32.to_le_bytes());
        buf[20..24].copy_from_slice(&512u32.to_le_bytes());
        buf[24..28].copy_from_slice(&512u32.to_le_bytes());
        buf[36..40].copy_from_slice(&1u32.to_le_bytes());
        buf[40..44].copy_from_slice(&10u32.to_le_bytes());
        buf[44..48].copy_from_slice(&1u32.to_le_bytes()); // BasisLZ supercompression

        let header = parse_ktx2_header(&buf).unwrap();
        assert_eq!(header.pixel_width, 512);
        assert_eq!(header.pixel_height, 512);
        assert_eq!(header.level_count, 10);
        assert_eq!(header.supercompression_scheme, 1);
    }

    #[test]
    fn rejects_invalid_ktx2_magic() {
        let buf = vec![0u8; 80];
        assert!(parse_ktx2_header(&buf).is_err());
    }

    #[test]
    fn parses_ktx2_level_index_and_extracts_payload() {
        let mut buf = vec![0u8; 80 + 24 + 16];
        buf[..12].copy_from_slice(&KTX2_IDENTIFIER);
        buf[12..16].copy_from_slice(&145u32.to_le_bytes()); // VK_FORMAT_BC7_UNORM_BLOCK
        buf[16..20].copy_from_slice(&1u32.to_le_bytes());
        buf[20..24].copy_from_slice(&4u32.to_le_bytes());
        buf[24..28].copy_from_slice(&4u32.to_le_bytes());
        buf[36..40].copy_from_slice(&1u32.to_le_bytes());
        buf[40..44].copy_from_slice(&1u32.to_le_bytes());
        buf[44..48].copy_from_slice(&0u32.to_le_bytes());
        // Level 0 index entry at offset 80
        buf[80..88].copy_from_slice(&104u64.to_le_bytes());
        buf[88..96].copy_from_slice(&16u64.to_le_bytes());
        buf[96..104].copy_from_slice(&16u64.to_le_bytes());
        buf[104..120].copy_from_slice(&[0xAA; 16]);

        let tex = TextureData::from_ktx2_bytes("TestBC7", &buf).unwrap();
        assert_eq!(tex.width, 4);
        assert_eq!(tex.height, 4);
        assert_eq!(
            tex.format,
            TextureFormat::Ktx2Compressed {
                vk_format: 145,
                supercompression: 0
            }
        );
        assert_eq!(tex.bytes.len(), 16);
        assert_eq!(tex.bytes[0], 0xAA);
    }

    #[test]
    fn rejects_malformed_ktx2_overflowing_levels_and_offsets() {
        let mut buf = vec![0u8; 80 + 24];
        buf[..12].copy_from_slice(&KTX2_IDENTIFIER);
        buf[12..16].copy_from_slice(&37u32.to_le_bytes());
        buf[20..24].copy_from_slice(&4u32.to_le_bytes());
        buf[24..28].copy_from_slice(&4u32.to_le_bytes());
        buf[40..44].copy_from_slice(&u32::MAX.to_le_bytes()); // huge level_count
        assert!(parse_ktx2_levels(&buf).is_err());

        // Single level with overflowing byte_offset + byte_length
        buf[40..44].copy_from_slice(&1u32.to_le_bytes());
        buf[80..88].copy_from_slice(&u64::MAX.to_le_bytes());
        buf[88..96].copy_from_slice(&16u64.to_le_bytes());
        assert!(TextureData::from_ktx2_bytes("Overflow", &buf).is_err());
    }

    #[cfg(feature = "ktx2-transcode")]
    #[test]
    fn inflates_zstd_supercompressed_ktx2_and_rejects_mismatched_bomb() {
        // Minimal valid RFC 8878 Zstd frame containing one raw uncompressed block of 16 bytes (2x2 RGBA8).
        let payload = [0x42u8; 16];
        let mut zstd_frame = Vec::new();
        zstd_frame.extend_from_slice(&0xFD2FB528u32.to_le_bytes()); // Zstd magic
        zstd_frame.push(0x20); // Frame_Header_Descriptor: Single_Segment_Flag = 1, FCS_Field_Size = 0 (1-byte FCS)
        zstd_frame.push(payload.len() as u8); // Frame_Content_Size = 16
                                              // Block_Header (24-bit LE): Last_Block = 1 (bit 0), Block_Type = 0 (Raw, bits 1..2), Block_Size = 16 (bits 3..23)
        let block_hdr: u32 = 1 | ((payload.len() as u32) << 3);
        zstd_frame.extend_from_slice(&block_hdr.to_le_bytes()[..3]);
        zstd_frame.extend_from_slice(&payload);

        let build_zstd_ktx2 = |declared_uncompressed: u64| {
            let mut buf = vec![0u8; 80 + 24 + zstd_frame.len()];
            buf[..12].copy_from_slice(&KTX2_IDENTIFIER);
            buf[12..16].copy_from_slice(&43u32.to_le_bytes()); // VK_FORMAT_R8G8B8A8_SRGB
            buf[16..20].copy_from_slice(&1u32.to_le_bytes());
            buf[20..24].copy_from_slice(&2u32.to_le_bytes());
            buf[24..28].copy_from_slice(&2u32.to_le_bytes());
            buf[36..40].copy_from_slice(&1u32.to_le_bytes());
            buf[40..44].copy_from_slice(&1u32.to_le_bytes());
            buf[44..48].copy_from_slice(&KTX2_SUPERCOMPRESSION_ZSTD.to_le_bytes());
            buf[80..88].copy_from_slice(&104u64.to_le_bytes());
            buf[88..96].copy_from_slice(&(zstd_frame.len() as u64).to_le_bytes());
            buf[96..104].copy_from_slice(&declared_uncompressed.to_le_bytes());
            buf[104..].copy_from_slice(&zstd_frame);
            buf
        };

        let tex = TextureData::from_ktx2_bytes_transcoded(
            "ZstdSrgb",
            &build_zstd_ktx2(16),
            Ktx2TranscodeTarget::Rgba8,
        )
        .expect("valid Zstd-supercompressed KTX2 must inflate cleanly");
        assert_eq!(tex.format, TextureFormat::Rgba8UnormSrgb);
        assert_eq!(tex.bytes, payload);

        // Declaring a smaller uncompressed size than actual inflated stream must fail closed.
        assert!(TextureData::from_ktx2_bytes_transcoded(
            "Bomb",
            &build_zstd_ktx2(8),
            Ktx2TranscodeTarget::Rgba8,
        )
        .is_err());

        // Declaring above MAX_KTX2_UNCOMPRESSED_BYTES must fail closed pre-allocation.
        assert!(TextureData::from_ktx2_bytes_transcoded(
            "Oversized",
            &build_zstd_ktx2((MAX_KTX2_UNCOMPRESSED_BYTES + 1) as u64),
            Ktx2TranscodeTarget::Rgba8,
        )
        .is_err());
    }
}
