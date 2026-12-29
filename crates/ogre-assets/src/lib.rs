pub mod error;
pub mod gltf_loader;
pub mod material;
pub mod mesh;
pub mod ogre_binary_mesh;
pub mod ogre_compositor;
pub mod ogre_lexer;
pub mod ogre_material_parser;
pub mod ogre_particle;
pub mod ogre_skeleton;
pub mod ogre_xml_parser;
pub mod skeleton;
pub mod texture;

pub use error::AssetError;
pub use gltf_loader::{
    load_gltf_from_slice, load_gltf_from_slice_with_budget, EmbeddedImage, LoadedSceneAsset,
    SceneNodeDef,
};
pub use material::{AlphaMode, PbrMaterial, TextureTransform};
pub use mesh::{MeshData, MorphTarget, Vertex};
pub use ogre_binary_mesh::parse_ogre_binary_mesh;
pub use ogre_compositor::{parse_ogre_compositor_script, OgreCompositorDef};
pub use ogre_lexer::{tokenize_ogre_script, OgreToken, OgreTokenCursor, OgreTokenKind};
pub use ogre_material_parser::parse_ogre_material_script;
pub use ogre_particle::{parse_ogre_particle_script, ParticleSystem, ParticleSystemDef};
pub use ogre_skeleton::{parse_ogre_binary_skeleton, parse_ogre_skeleton_xml};
pub use ogre_xml_parser::{
    parse_ogre_dotscene, parse_ogre_mesh_xml, DotScene, DotSceneEntity, DotSceneNode,
};
pub use skeleton::{
    AnimationChannel, AnimationClip, AnimationPlayer, InterpolationMode, Joint, Keyframe, Skeleton,
    SkinAnimationTable, MAX_GPU_SKIN_JOINTS,
};
pub use texture::{
    parse_ktx2_header, parse_ktx2_levels, Ktx2Header, Ktx2Image, Ktx2Level, Ktx2TranscodeTarget,
    TextureData, TextureFormat,
};

#[cfg(all(test, not(target_arch = "wasm32")))]
mod properties;
