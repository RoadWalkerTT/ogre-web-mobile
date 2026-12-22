use thiserror::Error;

#[derive(Debug, Error)]
pub enum AssetError {
    #[error("failed to decode glTF 2.0 payload: {0}")]
    GltfDecode(String),

    #[error("failed to parse OGRE .material script at line {line}: {message}")]
    OgreMaterialParse { line: usize, message: String },

    #[error("failed to parse OGRE XML asset: {0}")]
    OgreXmlParse(String),

    #[error("invalid KTX2 texture container: {0}")]
    InvalidKtx2(String),

    #[error("failed to parse OGRE binary .mesh: {0}")]
    OgreBinaryMesh(String),
}
