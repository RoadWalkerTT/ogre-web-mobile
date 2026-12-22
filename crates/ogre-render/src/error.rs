use thiserror::Error;

#[derive(Debug, Error)]
pub enum RenderError {
    #[error("no compatible GPU adapter found for requested backend preference")]
    AdapterNotFound,

    #[error("failed to create logical GPU device: {0}")]
    DeviceRequestFailed(String),

    #[error("failed to create or configure render surface: {0}")]
    SurfaceError(String),
}
