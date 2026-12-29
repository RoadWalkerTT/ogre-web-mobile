//! The host C ABI uses a dummy surface. A real native view must never receive a dummy handle.
use super::*;
use proptest::prelude::*;

fn engine() -> Box<MobileEngineHandle> {
    // SAFETY: create gives us the unique Box. Dropping it also cleans up on a shrunk failure.
    unsafe { Box::from_raw(ogre_mobile_create(640, 480)) }
}

fn invalid_float() -> impl Strategy<Value = f32> {
    prop_oneof![Just(f32::NAN), Just(f32::INFINITY), Just(f32::NEG_INFINITY)]
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 48, failure_persistence: None, ..ProptestConfig::default() })]

    #[test]
    fn only_an_attached_surface_advances_frames(
        actions in prop::collection::vec((0u8..5, 0u32..2049, 0u32..2049,
            prop_oneof![invalid_float(), -2f32..6.0]), 1..50),
        cap in -1f32..5.0,
    ) {
        let mut surface = 0usize;
        let mut h = engine();
        let mut attached = false;
        let mut paused = false;
        let mut frames = 0;
        // SAFETY: the host stub does not dereference the surface. Both allocations outlive all calls.
        unsafe {
            ogre_mobile_set_dpr_cap(&mut *h, cap);
            for (op,w,height,dpr) in actions {
                match op {
                    0 => {
                        let token = std::ptr::addr_of_mut!(surface).cast();
                        prop_assert_eq!(ogre_mobile_attach_surface(&mut *h, token, w, height), 0);
                        attached = true;
                        paused = false;
                        prop_assert_eq!((h.width, h.height), (w.max(1), height.max(1)));
                    }
                    1 => { ogre_mobile_pause(&mut *h); paused = attached; }
                    2 => { ogre_mobile_resume(&mut *h); paused = false; }
                    3 => { ogre_mobile_detach_surface(&mut *h); attached = false; paused = false; }
                    _ => {
                        ogre_mobile_resize(&mut *h, w, height, dpr);
                        let scale = if dpr.is_finite() { dpr.clamp(1., cap.clamp(1., 3.)) } else { 1. };
                        let pixels = |x: u32| (x.max(1) as f32 * scale).round() as u32;
                        prop_assert_eq!((h.width, h.height), (pixels(w), pixels(height)));
                    }
                }
                let state = if paused { 2 } else { u32::from(attached) };
                prop_assert_eq!(ogre_mobile_lifecycle_state(&*h), state);
                let draws = ogre_mobile_render_frame(&mut *h);
                frames += u64::from(attached && !paused);
                prop_assert_eq!(h.frame_counter, frames);
                if !attached || paused { prop_assert_eq!(draws, 0); }
            }
        }
    }

    #[test]
    fn nonfinite_input_cannot_poison_camera_or_compositor(
        bad in invalid_float(), axis in 0usize..3, delta in -2f32..2.0, samples in 0u32..9
    ) {
        let mut h = engine();
        let mut gesture = [delta; 3];
        gesture[axis] = bad;
        let before = (h.orbit_yaw, h.orbit_pitch, h.orbit_distance, h.dpr_cap);
        // SAFETY: every call borrows the same live engine exclusively.
        unsafe {
            ogre_mobile_set_dpr_cap(&mut *h, bad);
            ogre_mobile_orbit_camera(&mut *h, gesture[0], gesture[1], gesture[2]);
            ogre_mobile_set_compositor(&mut *h, true, true, bad, bad, false);
            ogre_mobile_set_compositor_v2(&mut *h, true, bad, samples);
            prop_assert_eq!(ogre_mobile_pick_screen_point(&mut *h, bad, 0.5), 0);
            prop_assert_eq!(ogre_mobile_pick_screen_point(&mut *h, 0.5, bad), 0);
            prop_assert_ne!(ogre_mobile_pick_screen_point(&mut *h, 0.5, 0.5), 0);
        }
        prop_assert_eq!(before, (h.orbit_yaw, h.orbit_pitch, h.orbit_distance, h.dpr_cap));
        let c = h.compositor;
        prop_assert_eq!((c.exposure, c.bloom_intensity, c.skybox_roughness), (1.15, 0.22, 0.15));
        prop_assert_eq!(c.msaa_samples, if samples >= 4 { 4 } else { 1 });
    }

    #[test]
    fn repeated_imports_charge_metadata_and_preserve_the_builtin_skin(
        x in 2i32..90, y in -90i32..90, budgeted in 1usize..6, suffix in "[a-z]{1,40}"
    ) {
        let doc = format!(r#"{{
            "asset":{{"version":"2.0"}}, "scenes":[{{"nodes":[1]}}],
            "nodes":[{{"mesh":0,"name":"{suffix}","translation":[0,{y},0]}},
                     {{"children":[0],"translation":[{x},0,0]}}],
            "skins":[{{"joints":[1]}}],
            "meshes":[{{"primitives":[{{"attributes":{{"POSITION":0}}}}]}}],
            "accessors":[{{"bufferView":0,"componentType":5126,"count":3,
                          "type":"VEC3","min":[9,-1,0],"max":[11,1,0]}}],
            "bufferViews":[{{"buffer":0,"byteLength":36}}],
            "buffers":[{{"byteLength":36,"uri":"data:application/octet-stream;base64,AAAQQQAAgL8AAAAAAAAwQQAAgL8AAAAAAAAgQQAAgD8AAAAA"}}]
        }}"#);
        let mut h = engine();
        let initial = h.resident_asset_bytes;
        let nodes = h.scene.nodes().active_node_count();
        let skins = h.skeletons.len();
        let meshes = h.meshes.len();
        let mats = h.materials.len();
        let charge = ogre_assets::load_gltf_from_slice(doc.as_bytes()).unwrap().estimated_decoded_bytes;
        h.max_resident_asset_bytes = initial + (budgeted + 1) * charge - 1;
        for i in 1..=budgeted + 1 {
            // SAFETY: doc owns the exact bytes read by the C ABI.
            let result = unsafe { ogre_mobile_load_gltf(&mut *h, doc.as_ptr(), doc.len()) };
            prop_assert_eq!(result, if i <= budgeted { 1 } else { -2 });
            let accepted = i.min(budgeted);
            prop_assert_eq!(h.resident_asset_bytes, initial + accepted * charge);
            prop_assert_eq!(h.scene.nodes().active_node_count(), nodes + accepted * 2);
            prop_assert_eq!(h.meshes.len(), meshes + accepted);
            prop_assert_eq!(h.materials.len(), mats + accepted);
            prop_assert_eq!(h.skeletons.len(), skins + accepted);
            prop_assert!(!h.skeletons[0].1.is_empty());
        }
        h.scene.update_scene_graph();
        let positions = h.scene.collect_renderables().iter().filter(|r| {
            r.world_matrix.w_axis.truncate() == Vec3::new(x as f32, y as f32, 0.)
        }).count();
        prop_assert_eq!(positions, budgeted);
    }

    #[test]
    fn pending_image_copy_and_replacement_are_atomic(
        repeats in 1usize..21,
        uploads in prop::collection::vec((1u32..10, 1u32..10, any::<u8>(), any::<bool>()), 1..7)
    ) {
        let data = "AQID".repeat(repeats);
        let doc = format!(r#"{{"asset":{{"version":"2.0"}},
            "images":[{{"uri":"external.png"}},{{"uri":"data:image/png;base64,{data}"}}],
            "textures":[{{"source":1}}],"materials":[{{"normalTexture":{{"index":0}}}}]}}"#);
        let mut h = engine();
        let target = h.textures.len() as u32 + 1;
        // SAFETY: all input and output lengths are bounded by their respective allocations.
        unsafe {
            prop_assert_eq!(ogre_mobile_load_gltf(&mut *h, doc.as_ptr(), doc.len()), 0);
            prop_assert_eq!(ogre_mobile_pending_image_count(&*h), 1);
            prop_assert_eq!(ogre_mobile_pending_image_tex_id(&*h, 0), target as i32);
            prop_assert!(!ogre_mobile_pending_image_is_srgb(&*h, 0));
            let len = ogre_mobile_pending_image_len(&*h, 0);
            prop_assert_eq!(len, repeats * 3);
            let mut out = vec![0xff; len+1];
            prop_assert_eq!(ogre_mobile_copy_pending_image_bytes(&*h, 0, out.as_mut_ptr(), len-1), 0);
            prop_assert!(out.iter().all(|&b| b == 0xff));
            prop_assert_eq!(ogre_mobile_copy_pending_image_bytes(&*h, 0, out.as_mut_ptr(), out.len()), len);
            prop_assert_eq!(&out[..len], &[1u8,2,3].repeat(repeats));
            prop_assert_eq!(out[len], 0xff);
            ogre_mobile_clear_pending_images(&mut *h);
            prop_assert_eq!(ogre_mobile_pending_image_count(&*h), 0);
            prop_assert_eq!(ogre_mobile_pending_image_tex_id(&*h, 0), -1);
            let base = h.resident_asset_bytes - 4; // one 1x1 RGBA placeholder
            for (w,height,value,srgb) in uploads {
                let bytes = vec![value; (w*height*4) as usize];
                let old = h.textures[target as usize].bytes.clone();
                let charged = h.resident_asset_bytes;
                let upload = |engine: &mut MobileEngineHandle, len| {
                    ogre_mobile_replace_texture_rgba(engine, target, w, height, bytes.as_ptr(), len, srgb)
                };
                prop_assert_eq!(upload(&mut h, bytes.len()-1), -2);
                if bytes.len() > old.len() {
                    h.max_resident_asset_bytes = base + bytes.len() - 1;
                    prop_assert_eq!(upload(&mut h, bytes.len()), -2);
                }
                prop_assert_eq!(h.resident_asset_bytes, charged);
                prop_assert_eq!(&h.textures[target as usize].bytes, &old);
                h.max_resident_asset_bytes = charged.max(base + bytes.len());
                prop_assert_eq!(upload(&mut h, bytes.len()), 0);
                prop_assert_eq!(h.resident_asset_bytes, base + bytes.len());
                let slot = &h.textures[target as usize];
                prop_assert_eq!(&slot.bytes, &bytes);
                prop_assert_eq!(slot.format == TextureFormat::Rgba8UnormSrgb, srgb);
                prop_assert_eq!((slot.width, slot.height), (w, height));
            }
        }
    }
}
