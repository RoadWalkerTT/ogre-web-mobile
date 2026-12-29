use wgpu::{Backends, Limits};

/// Active underlying graphics API selected by `wgpu`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BackendKind {
    WebGpu,
    WebGl2,
    Metal,
    Vulkan,
    Dx12,
    Other,
}

impl From<wgpu::Backend> for BackendKind {
    fn from(value: wgpu::Backend) -> Self {
        match value {
            wgpu::Backend::BrowserWebGpu => Self::WebGpu,
            wgpu::Backend::Gl => Self::WebGl2,
            wgpu::Backend::Metal => Self::Metal,
            wgpu::Backend::Vulkan => Self::Vulkan,
            wgpu::Backend::Dx12 => Self::Dx12,
            _ => Self::Other,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BackendPreference {
    /// Automatic selection: WebGPU -> WebGL 2 on Web; Metal on iOS; Vulkan -> GLES on Android.
    Auto,
    WebGpuOnly,
    WebGl2Fallback,
    MetalOnly,
    VulkanOnly,
}

impl BackendPreference {
    pub fn to_wgpu_backends(self) -> Backends {
        match self {
            Self::Auto => {
                #[cfg(target_arch = "wasm32")]
                {
                    Backends::BROWSER_WEBGPU | Backends::GL
                }
                #[cfg(target_os = "ios")]
                {
                    Backends::METAL
                }
                #[cfg(target_os = "android")]
                {
                    Backends::VULKAN | Backends::GL
                }
                #[cfg(not(any(target_arch = "wasm32", target_os = "ios", target_os = "android")))]
                {
                    Backends::PRIMARY | Backends::GL
                }
            }
            Self::WebGpuOnly => Backends::BROWSER_WEBGPU,
            Self::WebGl2Fallback => Backends::GL,
            Self::MetalOnly => Backends::METAL,
            Self::VulkanOnly => Backends::VULKAN,
        }
    }

    pub fn required_limits(self, adapter_backend: BackendKind) -> Limits {
        match adapter_backend {
            // Each pass targets at most one color buffer. Some GLES adapters expose
            // fewer attachments than wgpu's default WebGL 2 limit of eight.
            BackendKind::WebGl2 => Limits {
                max_color_attachments: 1,
                ..Limits::downlevel_webgl2_defaults()
            },
            _ => Limits::downlevel_defaults(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct RenderConfig {
    pub width: u32,
    pub height: u32,
    pub clear_color: [f64; 4],
    pub preference: BackendPreference,
}

impl Default for RenderConfig {
    fn default() -> Self {
        Self {
            width: 1280,
            height: 720,
            clear_color: [0.012, 0.02, 0.042, 1.0],
            preference: BackendPreference::Auto,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn insufficient_webgl_limit_reports_the_required_and_available_values() {
        let required = BackendPreference::Auto.required_limits(BackendKind::WebGl2);
        let available = Limits {
            max_color_attachments: 0,
            ..Limits::downlevel_webgl2_defaults()
        };
        let mut failure = None;
        required.check_limits_with_fail_fn(&available, true, |name, need, have| {
            failure = Some((name.to_owned(), need, have));
        });
        assert_eq!(failure, Some(("max_color_attachments".into(), 1, 0)));
    }

    #[test]
    fn webgl_passes_fit_a_six_attachment_adapter() {
        let available = Limits {
            max_color_attachments: 6,
            ..Limits::downlevel_webgl2_defaults()
        };
        for preference in [BackendPreference::Auto, BackendPreference::WebGl2Fallback] {
            let required = preference.required_limits(BackendKind::WebGl2);
            assert!(required.check_limits(&available));
            assert_eq!(required.max_color_attachments, 1);
        }
    }
}
