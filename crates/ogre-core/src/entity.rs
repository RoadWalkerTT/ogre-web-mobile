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

/// Classic OGRE Entity concept bound to a SceneNode via generational handle.
#[derive(Debug, Clone)]
pub struct Entity {
    pub name: String,
    pub mesh_id: MeshId,
    pub material_id: MaterialId,
    pub local_bounds: Aabb,
    pub attached_node: Option<NodeHandle>,
    pub visible: bool,
    pub cast_shadows: bool,
}
