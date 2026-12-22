use ogre_core::{EulerRot, MaterialId, MeshId, Quat, SceneManager, Vec3};
use ogre_render::RenderQueue;
use std::time::Instant;

fn run_case(node_count: usize, material_variants: u32, frames: usize) {
    let mut sm = SceneManager::new("DodBenchmark");
    sm.create_camera("BenchCam", 16.0 / 9.0);
    let root = sm.root_scene_node();

    let side = (node_count as f32).sqrt().ceil() as usize;
    let mut nodes = Vec::with_capacity(node_count);

    for i in 0..node_count {
        let x = (i % side) as f32 * 1.2 - (side as f32 * 0.6);
        let z = (i / side) as f32 * 1.2 - (side as f32 * 0.6);
        let node = sm.create_scene_node(root, format!("N_{i}")).unwrap();
        sm.nodes_mut()
            .set_position(node, Vec3::new(x, 0.0, z))
            .unwrap();
        let ent = sm.create_entity(
            format!("E_{i}"),
            MeshId(0),
            MaterialId((i as u32) % material_variants),
        );
        sm.attach_entity_to_node(ent, node).unwrap();
        nodes.push(node);
    }

    let mut queue = RenderQueue::new();
    // Warmup
    sm.update_scene_graph();
    queue.extract_visible_from_scene(&mut sm);

    let mut total_transform_us = 0.0f64;
    let mut total_cull_batch_us = 0.0f64;

    for f in 0..frames {
        let angle = (f as f32) * 0.02;
        let rot = Quat::from_euler(EulerRot::YXZ, angle, 0.1, 0.0);
        for &n in &nodes {
            let _ = sm.nodes_mut().set_rotation(n, rot);
        }

        let t0 = Instant::now();
        sm.update_scene_graph();
        let t1 = Instant::now();
        queue.extract_visible_from_scene(&mut sm);
        let t2 = Instant::now();

        total_transform_us += t1.duration_since(t0).as_secs_f64() * 1_000_000.0;
        total_cull_batch_us += t2.duration_since(t1).as_secs_f64() * 1_000_000.0;
    }

    let avg_transform_ms = (total_transform_us / frames as f64) / 1000.0;
    let avg_cull_batch_ms = (total_cull_batch_us / frames as f64) / 1000.0;
    let total_ms = avg_transform_ms + avg_cull_batch_ms;
    let stats = sm.last_culling_stats();

    println!(
        "nodes={node_count:<6} | materials={material_variants:<2} | transform={avg_transform_ms:.3} ms | cull+batch={avg_cull_batch_ms:.3} ms | total={total_ms:.3} ms | visible={} | culled={} | batches={}",
        stats.visible_entities,
        stats.culled_entities,
        queue.batches().len()
    );
}

fn main() {
    println!(
        "OgreWM DOD SceneGraph + Frustum Culling + GPU Instancing Batcher Benchmark (Release)"
    );
    run_case(1_000, 4, 50);
    run_case(10_000, 4, 30);
    run_case(50_000, 8, 10);
}
