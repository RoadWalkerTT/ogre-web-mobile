//! WebGPU, WebGL 2 and opt-in Android Vulkan may remove the point and spot branches for a three-light rig.
//! Use the same selection for recorded and directly encoded draws.
use super::*;

#[cfg(any(
    test,
    all(target_os = "android", feature = "android-specialized-lights")
))]
mod android;

const VULKAN: bool = cfg!(all(
    target_os = "android",
    feature = "android-specialized-lights"
));

pub(super) fn three_directional(backend: BackendKind, lights: &LightArrayUniform) -> bool {
    (matches!(backend, BackendKind::WebGpu | BackendKind::WebGl2)
        || VULKAN && backend == BackendKind::Vulkan)
        && lights.ambient_count[3] == 3.0
        && lights.lights[..3].iter().all(|l| l.pos_type[3] == 0.0)
}

// Naga 24 revalidates the entire module when replacing overrides, including
// the shadow sampler in unrelated native and WebGL pipelines. Only the
// browser WebGPU backend should see an override in this module.
pub(super) fn shader(backend: BackendKind) -> std::borrow::Cow<'static, str> {
    // Offline clients can run either backend from the same WASM module.
    if backend == BackendKind::WebGpu {
        PBR_WGSL_SOURCE
            .replacen("const FIXED_SUNS:", "override FIXED_SUNS:", 1)
            .replacen("const COATED:", "override COATED:", 1)
            .replacen("const FIXED_MAPS:", "override FIXED_MAPS:", 1)
            .into()
    } else {
        PBR_WGSL_SOURCE.into()
    }
}

#[cfg(target_arch = "wasm32")]
type Builder = dyn Fn(
    &wgpu::Device,
    wgpu::PipelineCompilationOptions<'_>,
    Option<&wgpu::ShaderModule>,
) -> wgpu::RenderPipeline;

// Bits 3 and 6 describe textured paint with no emissive map. All live
// channels (including the actual tints and mask thresholds) stay in uniforms.
const PAINTED_MAPS: u32 = (1 << 3) | (1 << 6);
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    General,
    Uncoated,
    Painted,
}

/// Emit constant uniform indices only after proving the light count and types.
/// Reuse the reference shader's BRDF and accumulation order. Keep the loop
/// if its structure changes, including new early exits.
pub(super) fn expand_fixed_lights(source: &str, count: u32) -> Option<String> {
    const LOOP: &str = "    for (var i: u32 = 0u; i < 4u; i = i + 1u) {
        if (i >= light_count) {
            break;
        }
";
    if !matches!(count, 2 | 3) {
        return None;
    }
    let (before, rest) = source.split_once(LOOP)?;
    let (body, after) = rest.split_once("\n    }\n    // End direct lighting.\n")?;
    let (setup, brdf) = body.split_once("if (ndotl <= 0.0) { continue; }")?;
    if !setup.contains("let light = u_lights.lights[i];")
        || body.contains("break")
        || body.matches("continue").count() != 1
    {
        return None;
    }
    let mut result = String::with_capacity(source.len() + (count as usize - 1) * body.len());
    result.push_str(before);
    for index in 0..count {
        result.push_str(&format!("    {{\n        let i = {index}u;\n"));
        result.push_str(setup);
        result.push_str("if (!(ndotl <= 0.0)) {");
        result.push_str(brdf);
        result.push_str("\n        }\n    }\n");
    }
    result.push_str(after);
    Some(result)
}

#[cfg(any(test, target_arch = "wasm32"))]
fn directional_surface(mode: Mode) -> String {
    let source = PBR_WGSL_SOURCE.replacen(
        "const FIXED_SUNS: u32 = 0u;",
        "const FIXED_SUNS: u32 = 3u;",
        1,
    );
    let source = expand_fixed_lights(&source, 3).unwrap_or(source);
    if mode == Mode::Uncoated {
        source.replacen(
            "const COATED: bool = true;",
            "const COATED: bool = false;",
            1,
        )
    } else {
        source
    }
}

fn animated_mode(mask: f32) -> Mode {
    if mask == PAINTED_MAPS as f32 {
        Mode::Painted
    } else {
        Mode::General
    }
}

/// Build variants only on demand. A mixed material list uses the
/// coated variant for all its draws, preserving the original state changes.
/// A sample count change discards all variants with the original pipeline.
pub(super) struct Variant {
    pub generic: wgpu::RenderPipeline,
    #[cfg(target_arch = "wasm32")]
    webgl: bool,
    #[cfg(target_arch = "wasm32")]
    specialized: [std::cell::OnceCell<wgpu::RenderPipeline>; 3],
    #[cfg(target_arch = "wasm32")]
    build: Box<Builder>,
    #[cfg(all(target_os = "android", feature = "android-specialized-lights"))]
    native: android::Variant,
}

impl Variant {
    pub fn new(
        device: &wgpu::Device,
        _backend: BackendKind,
        build: impl Fn(
                &wgpu::Device,
                wgpu::PipelineCompilationOptions<'_>,
                Option<&wgpu::ShaderModule>,
            ) -> wgpu::RenderPipeline
            + wgpu::WasmNotSendSync
            + 'static,
    ) -> Self {
        Self {
            generic: build(device, Default::default(), None),
            #[cfg(all(target_os = "android", feature = "android-specialized-lights"))]
            native: android::Variant::new(move |device, module| {
                build(device, Default::default(), Some(module))
            }),
            #[cfg(target_arch = "wasm32")]
            webgl: _backend == BackendKind::WebGl2,
            #[cfg(target_arch = "wasm32")]
            specialized: Default::default(),
            #[cfg(target_arch = "wasm32")]
            build: Box::new(build),
        }
    }

    pub fn animated(&self, device: &wgpu::Device, three: bool, mask: f32) -> &wgpu::RenderPipeline {
        let mode = animated_mode(mask);
        #[cfg(all(target_os = "android", feature = "android-specialized-lights"))]
        if mode != Mode::Painted {
            return &self.generic;
        }
        self.select(device, three, mode)
    }

    pub fn surface(
        &self,
        device: &wgpu::Device,
        three: bool,
        coated: bool,
    ) -> &wgpu::RenderPipeline {
        self.select(
            device,
            three,
            if coated {
                Mode::General
            } else {
                Mode::Uncoated
            },
        )
    }

    fn select(&self, _device: &wgpu::Device, _three: bool, _mode: Mode) -> &wgpu::RenderPipeline {
        #[cfg(all(target_os = "android", feature = "android-specialized-lights"))]
        if _three {
            return self.native.get(_device, _mode == Mode::Painted);
        }
        #[cfg(target_arch = "wasm32")]
        if _three {
            return self.specialized[_mode as usize].get_or_init(|| {
                if self.webgl {
                    // WebGL 2 uses ordinary constants, never WebGPU overrides.
                    let module = _device.create_shader_module(wgpu::ShaderModuleDescriptor {
                        label: Some("OgreWM WebGL directional lighting"),
                        source: wgpu::ShaderSource::Wgsl(directional_surface(_mode).into()),
                    });
                    return (self.build)(_device, Default::default(), Some(&module));
                }
                let mut constants =
                    std::collections::HashMap::from([("FIXED_SUNS".to_owned(), 3.0)]);
                match _mode {
                    Mode::Uncoated => {
                        constants.insert("COATED".to_owned(), 0.0);
                    }
                    Mode::Painted => {
                        constants.insert("FIXED_MAPS".to_owned(), PAINTED_MAPS as f64);
                    }
                    Mode::General => {}
                }
                (self.build)(
                    _device,
                    wgpu::PipelineCompilationOptions {
                        constants: &constants,
                        ..Default::default()
                    },
                    None,
                )
            });
        }
        &self.generic
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_shader_keeps_a_single_zero_default() {
        assert_eq!(
            PBR_WGSL_SOURCE
                .matches("const FIXED_SUNS: u32 = 0u;")
                .count(),
            1
        );
        for backend in [BackendKind::WebGl2, BackendKind::Vulkan, BackendKind::Metal] {
            assert_eq!(shader(backend), PBR_WGSL_SOURCE);
        }
        let web = shader(BackendKind::WebGpu);
        assert!(web.contains("override FIXED_SUNS: u32 = 0u;"));
        assert!(web.contains("override COATED: bool = true;"));
        assert!(web.contains("override FIXED_MAPS: u32 = 256u;"));
    }

    #[test]
    fn animated_map_selection_only_accepts_an_exact_texture_layout() {
        for flags in 0..=255 {
            assert_eq!(animated_mode(flags as f32) == Mode::Painted, flags == 72);
        }
        assert_eq!(animated_mode(f32::NAN), Mode::General);
        assert_eq!(animated_mode(72.5), Mode::General);
    }

    #[test]
    fn webgl_directional_keeps_full_texture_selection_and_respects_coat() {
        for mode in [Mode::Uncoated, Mode::General] {
            let src = directional_surface(mode);
            assert!(src.contains("const FIXED_SUNS: u32 = 3u;"));
            assert!(src.contains("const FIXED_MAPS: u32 = 256u;"));
            assert_eq!(
                src.contains("const COATED: bool = false;"),
                mode == Mode::Uncoated
            );
            assert_eq!(src.matches("let light = u_lights.lights[i];").count(), 3);
            assert!(!src.contains("if (i >= light_count)"));
            use wgpu::naga::{self, valid};
            let module = naga::front::wgsl::parse_str(&src).unwrap();
            valid::Validator::new(valid::ValidationFlags::all(), valid::Capabilities::empty())
                .validate(&module)
                .unwrap();
        }
    }
    #[test]
    fn expansion_requires_the_known_light_loop() {
        let source = PBR_WGSL_SOURCE;
        assert!(expand_fixed_lights(source, 4).is_none());
        for changed in [
            source.replace("i >= light_count", "i >= 1u"),
            source.replace("ndotl <= 0.0", "ndotl < 0.0"),
            source.replace("var vis = 1.0;", "break;"),
            source.replace("var vis = 1.0;", "continue;"),
            source.replace("// End direct lighting.", ""),
        ] {
            assert!(expand_fixed_lights(&changed, 2).is_none());
        }
        for backend in [
            BackendKind::Metal,
            BackendKind::Vulkan,
            BackendKind::WebGpu,
            BackendKind::WebGl2,
        ] {
            assert!(shader(backend).contains("if (i >= light_count)"));
        }
    }

    #[test]
    fn check_active_lights_each_frame_including_mixed_light_transitions() {
        let mut lights =
            LightArrayUniform::from_scene(&[], ogre_core::Vec3::ZERO, &Default::default());
        let eligible = |l: &LightArrayUniform| three_directional(BackendKind::WebGpu, l);
        for count in 0..=4 {
            lights.ambient_count[3] = count as f32;
            assert_eq!(eligible(&lights), count == 3);
        }
        lights.ambient_count[3] = 3.0;
        lights.lights[3].pos_type[3] = 2.0;
        for slot in 0..3 {
            for kind in [1.0, 2.0, f32::NAN] {
                lights.lights[slot].pos_type[3] = kind;
                assert!(!eligible(&lights));
            }
            lights.lights[slot].pos_type[3] = 0.0;
            assert!(eligible(&lights));
        }
        for backend in [BackendKind::WebGl2, BackendKind::Vulkan, BackendKind::Metal] {
            assert_eq!(
                three_directional(backend, &lights),
                backend == BackendKind::WebGl2 || VULKAN && backend == BackendKind::Vulkan
            );
        }
    }
}
