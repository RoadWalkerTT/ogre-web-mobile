use super::{Coverage, Grid};
use crate::{RenderConfig, WgpuContext};
use wgpu::{util::DeviceExt, BufferUsages as Usage};

#[test]
fn only_single_sample_even_targets_with_known_precision() {
    for (width, height, samples, bits) in [
        (0, 720, 1, 8),
        (1280, 0, 1, 8),
        (1279, 720, 1, 8),
        (1280, 721, 1, 8),
        (2050, 720, 1, 8),
        (1280, 2160, 1, 8),
        (1280, 720, 4, 8),
        (1280, 720, 1, 3),
    ] {
        assert!(Grid::for_surface(width, height, samples, bits).is_none());
    }
    let margin = |bits| Grid::for_surface(2048, 2048, 1, bits).unwrap().margin();
    assert!((margin(4) - 0.07).abs() < 1e-12);
    assert!((margin(8) - 0.01140625).abs() < 1e-12);
    assert_eq!(margin(12), margin(8));
}

fn gpu() -> Option<(wgpu::Device, wgpu::Queue)> {
    let Ok(ctx) = pollster::block_on(WgpuContext::initialize(&RenderConfig::default(), None))
    else {
        assert!(std::env::var_os("OGRE_REQUIRE_GPU_TESTS").is_none());
        return None;
    };
    Some((ctx.device, ctx.queue))
}

#[test]
fn preserve_winding_order_and_mirrors() {
    for fused in [false, true] {
        check_preserve_winding_order_and_mirrors(fused);
    }
}

fn check_preserve_winding_order_and_mirrors(fused: bool) {
    let Some((device, queue)) = gpu() else {
        return;
    };
    let init = |contents: &[u8], usage| {
        device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: None,
            contents,
            usage,
        })
    };
    let camera = init(
        bytemuck::cast_slice(&[
            1f32 / 640.,
            0.,
            0.,
            0.,
            0.,
            1. / 360.,
            0.,
            0.,
            0.,
            0.,
            1.,
            0.,
            0.,
            0.,
            0.,
            1.,
        ]),
        Usage::UNIFORM,
    );
    let vertices = [
        [0.1f32, 0.1, 0.5, 1.],
        [0.2, 0.1, 0.5, 1.],
        [0.1, 0.2, 0.5, 1.], // entirely between samples
        [0.1, 0.2, 0.5, 1.],
        [0.9, 0.2, 0.5, 1.],
        [0.5, 0.9, 0.5, 1.], // center
        [0.45, 0.45, 0.5, 1.],
        [0.47, 0.45, 0.5, 1.],
        [0.47, 0.47, 0.5, 1.], // guard band
        [0.1, 0.1, -0.1, 1.],
        [0.2, 0.1, 0.5, 1.],
        [0.1, 0.2, 0.5, 1.], // near-plane clip
        [0.1, 0.1, 0.5, 1.],
        [0.8, 0.1, 0.5, 1.],
        [0.1, 0.35, 0.5, 1.], // empty
        [0.1, 0.1, 0.5, 1.],
        [0.7, 0.1, 0.5, 1.],
        [0.1, 0.7, 0.5, 1.], // bbox hit only
        [0.1, 0.1, 0.5, 1.],
        [0.2, 0.1, 1.1, 1.],
        [0.1, 0.2, 0.5, 1.], // far-plane clip
        [0.1, 0.1, 0.5, 1.],
        [0.2, 0.1, 0.5, 1.],
        [0.0, 0.0, 0.0, 0.], // invalid perspective divide
    ];
    let mut actor_rows = [0u32; 32 * 76];
    for i in 0..4 {
        actor_rows[i * 76 + 1] = vertices.len() as u32;
        actor_rows[i * 76 + 3] = ((i / 2 * 2) << 1 | (i & 1)) as u32;
    }
    let rows = init(bytemuck::cast_slice(&actor_rows), Usage::UNIFORM);
    let poses = init(bytemuck::cast_slice(&vertices), Usage::STORAGE);
    let grid = Grid {
        fused,
        ..Grid::for_surface(1280, 720, 1, 4).unwrap()
    };
    // Exercise partial workgroups, 32-bit mask boundaries, and a scan
    // spanning all 128 lanes. Also exercise all-visible and all-empty draws.
    for (triangles, pattern) in [
        (1usize, vec![1]),
        (129, vec![1]),
        (1025, vec![0, 1, 0, 0, 1, 1, 1]),
        (129, vec![0]),
        (111_809, vec![0, 1, 2, 3, 4, 5, 6, 7]),
        // All lanes emit their full eight blocks, including lane 127.
        (128 * 128 * 8, vec![1]),
    ] {
        let mut src = vec![];
        let mut expected = vec![];
        for i in 0..triangles {
            let kind = pattern[i % pattern.len()];
            let base = 3u32 * kind;
            let tri = if i % 7 == 0 {
                [base, base + 2, base + 1]
            } else {
                [base, base + 1, base + 2]
            };
            src.extend(tri);
            if matches!(kind, 1..=3 | 6..=7) {
                expected.extend(tri);
            }
        }
        let indices = init(bytemuck::cast_slice(&src), Usage::STORAGE);
        let filter = Coverage::new(
            &device,
            &camera,
            &rows,
            &poses,
            &indices,
            src.len() as u32,
            4,
            grid,
        )
        .unwrap();
        assert_eq!(filter.project.is_none(), fused);
        assert!(filter.matches(&indices, &poses, src.len() as u32, 4, grid));
        for other in [
            Grid {
                fused: !fused,
                ..grid
            },
            Grid { bits: 8, ..grid },
            Grid {
                width: 1024,
                ..grid
            },
        ] {
            assert!(!filter.matches(&indices, &poses, src.len() as u32, 4, other));
        }
        let mut encoder = device.create_command_encoder(&Default::default());
        filter.encode(&mut encoder, None);
        // Reuse scratch in the next frame. No counter may carry over.
        filter.encode(&mut encoder, None);
        let read = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: indices.size() * 4,
            usage: Usage::COPY_DST | Usage::MAP_READ,
            mapped_at_creation: false,
        });
        encoder.copy_buffer_to_buffer(filter.test_indices(), 0, &read, 0, read.size());
        queue.submit([encoder.finish()]);
        let stats = filter.stats(&device, &queue, [0, 2].into_iter()).unwrap();
        assert_eq!(stats[0], triangles as u32 * 4);
        assert_eq!(stats[1], expected.len() as u32 / 3 * 4);
        let blocks = triangles.div_ceil(128);
        assert_eq!(
            stats[2] as usize,
            src.len() * 4 * 4 + 32 * (20 + 4) + blocks * 4 * 20
        );
        read.slice(..)
            .map_async(wgpu::MapMode::Read, |v| v.unwrap());
        device.poll(wgpu::Maintain::Wait);
        let data = read.slice(..).get_mapped_range();
        let actual: &[u32] = bytemuck::cast_slice(&data);
        for actor in 0..4 {
            let start = (actor & !1) * src.len() + (actor & 1) * expected.len();
            for (offset, &vertex) in expected.iter().enumerate() {
                assert_eq!(actual[start + offset], vertex | ((actor as u32) << 20));
            }
        }
    }
}

#[test]
fn compact_unequal_actor_ranges_including_empty_leads() {
    for fused in [false, true] {
        check_compact_unequal_actor_ranges_including_empty_leads(fused);
    }
}

fn check_compact_unequal_actor_ranges_including_empty_leads(fused: bool) {
    let Some((device, queue)) = gpu() else {
        return;
    };
    let init = |contents: &[u8], usage| {
        device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: None,
            contents,
            usage,
        })
    };
    let camera = init(
        bytemuck::cast_slice(&glam::Mat4::IDENTITY.to_cols_array()),
        Usage::UNIFORM,
    );
    let hit = [
        [0.2f32, 0.2, 0.5, 1.0],
        [0.8, 0.2, 0.5, 1.0],
        [0.5, 0.9, 0.5, 1.0],
    ];
    let miss = [
        [0.1f32, 0.1, 0.5, 1.0],
        [0.2, 0.1, 0.5, 1.0],
        [0.1, 0.2, 0.5, 1.0],
    ];
    // Six index words cannot hold six projected vertices. This also checks
    // the direct projection path and the last actor in the uniform buffer.
    let src = [0u32, 1, 2, 3, 4, 5];
    let indices = init(bytemuck::cast_slice(&src), Usage::STORAGE);
    let mut actor_rows = [0u32; 32 * 76];
    let mut vertices = Vec::new();
    let mut expected = Vec::new();
    let mut groups = vec![];
    for actor in 0..32u32 {
        let lead = if actor < 5 { 0 } else { 5 };
        if actor == lead {
            groups.push(expected.len());
        }
        let row = actor as usize * 76;
        actor_rows[row] = actor * 6;
        actor_rows[row + 1] = actor * 6 + 6;
        actor_rows[row + 3] = (lead << 1) | (actor & 1);
        let visible = if actor == lead { 0 } else { actor % 3 };
        for triangle in 0..2 {
            if triangle < visible {
                vertices.extend(hit);
                let first = triangle * 3;
                expected.extend((first..first + 3).map(|id| id | (actor << 20)));
            } else {
                vertices.extend(miss);
            }
        }
    }
    let poses = init(bytemuck::cast_slice(&vertices), Usage::STORAGE);
    let rows = init(bytemuck::cast_slice(&actor_rows), Usage::UNIFORM);
    let filter = Coverage::new(
        &device,
        &camera,
        &rows,
        &poses,
        &indices,
        6,
        32,
        Grid {
            fused,
            ..Grid::for_surface(2, 2, 1, 8).unwrap()
        },
    )
    .unwrap();
    let mut encoder = device.create_command_encoder(&Default::default());
    let read = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: indices.size() * 32,
        usage: Usage::COPY_DST | Usage::MAP_READ,
        mapped_at_creation: false,
    });
    // Reuse all 32 rows, including both empty group leads.
    filter.encode(&mut encoder, None);
    filter.encode(&mut encoder, None);
    encoder.copy_buffer_to_buffer(filter.test_indices(), 0, &read, 0, read.size());
    queue.submit([encoder.finish()]);
    for (lead, range) in [(0, 0..groups[1]), (5, groups[1]..expected.len())] {
        let stats = filter.stats(&device, &queue, [lead].into_iter()).unwrap();
        assert_eq!(stats[1] as usize * 3, range.len());
    }
    read.slice(..)
        .map_async(wgpu::MapMode::Read, |v| v.unwrap());
    device.poll(wgpu::Maintain::Wait);
    let data = read.slice(..).get_mapped_range();
    let out: &[u32] = bytemuck::cast_slice(&data);
    assert_eq!(&out[..groups[1]], &expected[..groups[1]]);
    assert_eq!(
        &out[30..30 + expected.len() - groups[1]],
        &expected[groups[1]..]
    );
}

// Independent raster reference. A surviving center must never be filtered out,
// even if the device rounds edge positions to a relatively coarse subpixel grid.
fn hits_center(vertices: &[[f32; 4]], scale: f32) -> bool {
    let xy = |i: usize| [vertices[i][0], vertices[i][1]].map(|v| (v * scale).round() as i32);
    let (a, b, c) = (xy(0), xy(1), xy(2));
    let edge = |a: [i32; 2], b: [i32; 2], p: [i32; 2]| {
        (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0])
    };
    if edge(a, b, c) == 0 {
        return false;
    }
    let step = scale as i32;
    // All input vertices lie in [-2,2]². Include both windings and ties.
    for y in -2..2 {
        for x in -2..2 {
            let p = [x * step + step / 2, y * step + step / 2];
            let sides = [edge(a, b, p), edge(b, c, p), edge(c, a, p)];
            if sides.iter().all(|d| *d >= 0) || sides.iter().all(|d| *d <= 0) {
                return true;
            }
        }
    }
    false
}

#[test]
fn never_drop_a_covered_sample() {
    for fused in [false, true] {
        check_never_drop_a_covered_sample(fused);
    }
}

fn check_never_drop_a_covered_sample(fused: bool) {
    let Some((device, queue)) = gpu() else {
        return;
    };
    let init = |contents: &[u8], usage| {
        device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: None,
            contents,
            usage,
        })
    };
    let mut seed = 412u32;
    let mut coordinate = || {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        (seed >> 8) as f32 / 4194304.0 - 2.0
    };
    let triangles = 16385;
    let mut vertices = Vec::new();
    for _ in 0..triangles {
        let x = coordinate() * 0.5;
        let y = coordinate() * 0.5;
        for _ in 0..3 {
            vertices.push([x + coordinate() * 0.5, y + coordinate() * 0.5, 0.5, 1.0]);
        }
    }
    let poses = init(bytemuck::cast_slice(&vertices), Usage::STORAGE);
    let mut actor_rows = [0u32; 32 * 76];
    actor_rows[1] = vertices.len() as u32;
    let rows = init(bytemuck::cast_slice(&actor_rows), Usage::UNIFORM);
    // Two copies just fit the cache and require a second projection stride.
    let src: Vec<u32> = (0..vertices.len() as u32)
        .cycle()
        .take(2 * vertices.len())
        .collect();
    let indices = init(bytemuck::cast_slice(&src), Usage::STORAGE);
    let mut counts = Vec::new();
    for (width, height, bits) in [
        (1280, 720, 4),
        (1280, 720, 8),
        (720, 1280, 8),
        (1920, 1080, 6),
    ] {
        let grid = Grid {
            fused,
            ..Grid::for_surface(width, height, 1, bits).unwrap()
        };
        let mut proj = [0f32; 16];
        proj[0] = 2. / width as f32;
        proj[5] = 2. / height as f32;
        proj[10] = 1.;
        proj[15] = 1.;
        let camera = init(bytemuck::cast_slice(&proj), Usage::UNIFORM);
        let filter = Coverage::new(
            &device,
            &camera,
            &rows,
            &poses,
            &indices,
            src.len() as u32,
            1,
            grid,
        )
        .unwrap();
        let mut encoder = device.create_command_encoder(&Default::default());
        filter.encode(&mut encoder, None);
        let read = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: indices.size(),
            usage: Usage::COPY_DST | Usage::MAP_READ,
            mapped_at_creation: false,
        });
        encoder.copy_buffer_to_buffer(filter.test_indices(), 0, &read, 0, read.size());
        queue.submit([encoder.finish()]);
        let stats = filter.stats(&device, &queue, [0].into_iter()).unwrap();
        assert!(stats[1] > 0 && stats[1] < stats[0]);
        assert_eq!(stats[1] % 2, 0);
        read.slice(..)
            .map_async(wgpu::MapMode::Read, |r| r.unwrap());
        device.poll(wgpu::Maintain::Wait);
        let bytes = read.slice(..).get_mapped_range();
        let actual: &[u32] = bytemuck::cast_slice(&bytes);
        let mut drawn = vec![false; triangles];
        let half = stats[1] as usize / 2 * 3;
        assert_eq!(&actual[..half], &actual[half..2 * half]);
        for tri in actual[..half].chunks_exact(3) {
            drawn[tri[0] as usize / 3] = true;
        }
        for (i, tri) in vertices.chunks_exact(3).enumerate() {
            if !drawn[i] {
                for precision in bits..=8 {
                    let scale = (1u32 << precision) as f32;
                    assert!(
                        !hits_center(tri, scale),
                        "discarded visible triangle {i} at scale {scale}"
                    );
                }
            }
        }
        counts.push(stats[1]);
    }
    assert!(counts[1] < counts[3] && counts[3] < counts[0]);
    assert_eq!(counts[1], counts[2]);
}
