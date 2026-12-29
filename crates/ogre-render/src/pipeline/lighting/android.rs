//! Vulkan uses ordinary WGSL constants. Avoid Naga 24's pipeline-override
//! revalidation of the unrelated depth sampler in the same module.
use super::*;

fn source(animated: bool) -> String {
    let mut text = PBR_WGSL_SOURCE.replacen(
        "const FIXED_SUNS: u32 = 0u;",
        "const FIXED_SUNS: u32 = 3u;",
        1,
    );
    if animated {
        text = text.replacen(
            "const FIXED_MAPS: u32 = 256u;",
            &format!("const FIXED_MAPS: u32 = {PAINTED_MAPS}u;"),
            1,
        );
        text.push('\n');
        text.push_str(include_str!("../../shaders/animated.wgsl"));
    }
    text
}

#[cfg(all(target_os = "android", feature = "android-specialized-lights"))]
mod cache {
    use super::*;

    type Build = dyn Fn(&wgpu::Device, &wgpu::ShaderModule) -> wgpu::RenderPipeline + Send + Sync;

    pub(crate) struct Variant {
        cache: std::sync::OnceLock<wgpu::RenderPipeline>,
        build: Box<Build>,
    }
    impl Variant {
        pub fn new(
            build: impl Fn(&wgpu::Device, &wgpu::ShaderModule) -> wgpu::RenderPipeline
                + Send
                + Sync
                + 'static,
        ) -> Self {
            Self {
                cache: Default::default(),
                build: Box::new(build),
            }
        }
        pub fn get(&self, device: &wgpu::Device, animated: bool) -> &wgpu::RenderPipeline {
            self.cache.get_or_init(|| {
                let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                    label: Some("Vulkan directional lighting"),
                    source: wgpu::ShaderSource::Wgsl(source(animated).into()),
                });
                (self.build)(device, &module)
            })
        }
    }
}
#[cfg(all(target_os = "android", feature = "android-specialized-lights"))]
pub(super) use cache::Variant;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn specialized_modules_use_only_the_matching_texture_mask() {
        for animated in [false, true] {
            let shader = source(animated);
            assert!(shader.contains("const FIXED_SUNS: u32 = 3u;"));
            assert!(shader.contains("const COATED: bool = true;"));
            assert_eq!(shader.contains("const FIXED_MAPS: u32 = 72u;"), animated);
            assert_eq!(shader.contains("fn fs_animated("), animated);
            assert_eq!(shader.contains("const FIXED_MAPS: u32 = 256u;"), !animated);
        }
    }
}
