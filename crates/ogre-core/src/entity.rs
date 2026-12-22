use crate::frustum::Aabb;
use crate::handle::Handle;
use crate::scene_node::NodeHandle;

#[derive(Debug)]
pub struct EntityTag;

pub type EntityHandle = Handle<EntityTag>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct MeshId(pub u32);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct MaterialId(pub u32);

/// Distance-threshold mesh substitution entry for automatic camera-distance LOD.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LodLevel {
    pub max_distance: f32,
    pub mesh_id: MeshId,
}

/// Classic OGRE Entity concept bound to a SceneNode via generational handle.
#[derive(Debug, Clone)]
pub struct Entity {
    pub name: String,
    pub mesh_id: MeshId,
    pub material_id: MaterialId,
    pub local_bounds: Aabb,
    pub lod_levels: Vec<LodLevel>,
    pub attached_node: Option<NodeHandle>,
    /// Optional 1-based skeleton palette index (`None` => slot `0`, identity / unskinned).
    pub skin_index: Option<u32>,
    pub visible: bool,
    pub cast_shadows: bool,
}
