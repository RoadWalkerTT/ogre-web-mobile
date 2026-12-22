use thiserror::Error;

/// Core errors returned by scene graph and handle operations.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum CoreError {
    #[error("invalid or expired scene node handle (index={index}, generation={generation})")]
    InvalidNodeHandle { index: u32, generation: u32 },

    #[error("invalid or expired entity handle (index={index}, generation={generation})")]
    InvalidEntityHandle { index: u32, generation: u32 },

    #[error("invalid or expired camera handle (index={index}, generation={generation})")]
    InvalidCameraHandle { index: u32, generation: u32 },

    #[error("cannot destroy or reparent the root scene node")]
    RootNodeImmutable,

    #[error("cyclic hierarchy detected when attaching node {child} to parent {parent}")]
    CyclicHierarchy { child: u32, parent: u32 },
}
