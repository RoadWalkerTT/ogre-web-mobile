//! The passes are already in topological order. Compile backwards from the
//! output so disabled features do not retain producers or tile attachments.
//! No command buffers, texture handles or per-frame allocations are cached.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Key {
    pub shadows: bool,
    pub skin: bool,
    pub coverage: bool,
    pub msaa: bool,
    pub bloom: bool,
    pub capture: bool,
}

#[derive(Clone, Copy)]
pub(super) enum Pass {
    Skin,
    Shadow,
    Visibility,
    Scene,
    Bloom,
    Composite,
    Copy,
    Present,
}

#[derive(Clone, Copy)]
pub(super) enum Resource {
    Pose,
    Atlas,
    Indices,
    Color,
    Depth,
    Samples,
    Glow,
    Output,
    Snapshot,
    Display,
}
impl Resource {
    const fn bit(self) -> u16 {
        1 << self as u8
    }
}

#[derive(Clone, Copy)]
pub(super) struct Plan {
    key: Key,
    passes: u16,
    stored: u16,
}

impl Plan {
    pub fn get(cache: &mut Option<Self>, key: Key) -> Self {
        if let Some(plan) = *cache {
            if plan.key == key {
                return plan;
            }
        }
        let plan = Self::compile(key);
        *cache = Some(plan);
        plan
    }

    fn compile(key: Key) -> Self {
        use Resource::*;
        let optional = |enabled, r: Resource| if enabled { r.bit() } else { 0 };
        let poses = optional(key.skin && key.shadows, Pose);
        let atlas = optional(key.shadows, Atlas);
        let visible = optional(key.coverage && poses != 0 && !key.msaa, Indices);
        let glow = optional(key.bloom, Glow);
        // A subpass resolve exports Color. Depth and multisample scratch die
        // at the end of the scene, even when bloom needs the resolved image.
        let nodes = [
            (Pass::Skin, 0, Pose.bit()),
            (Pass::Shadow, poses, Atlas.bit()),
            (Pass::Visibility, poses, Indices.bit()),
            (
                Pass::Scene,
                atlas | poses | visible,
                Color.bit() | Depth.bit() | optional(key.msaa, Samples),
            ),
            (Pass::Bloom, Color.bit(), Glow.bit()),
            (Pass::Composite, Color.bit() | glow, Output.bit()),
            (Pass::Copy, Output.bit(), Snapshot.bit()),
            (Pass::Present, Output.bit(), Display.bit()),
        ];
        let mut live = if key.capture { Snapshot } else { Display }.bit();
        let mut plan = Self {
            key,
            passes: 0,
            stored: 0,
        };
        for (pass, reads, writes) in nodes.into_iter().rev() {
            if writes & live != 0 {
                plan.passes |= 1 << pass as u8;
                plan.stored |= live & writes;
                live = (live & !writes) | reads;
            }
        }
        debug_assert_eq!(live, 0, "unresolved render graph input");
        plan
    }

    pub fn runs(self, pass: Pass) -> bool {
        self.passes & (1 << pass as u8) != 0
    }

    pub fn store(self, resource: Resource) -> wgpu::StoreOp {
        if self.stored & resource.bit() == 0 {
            wgpu::StoreOp::Discard
        } else {
            wgpu::StoreOp::Store
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_topologies_have_one_sink_and_no_dead_producers() {
        let mut cache = None;
        for i in 0..64 {
            let key = Key {
                shadows: i & 1 != 0,
                skin: i & 2 != 0,
                coverage: i & 4 != 0,
                msaa: i & 8 != 0,
                bloom: i & 16 != 0,
                capture: i & 32 != 0,
            };
            let plan = Plan::get(&mut cache, key);
            assert_eq!(plan.passes, Plan::get(&mut cache, key).passes);
            assert_eq!(plan.runs(Pass::Skin), key.shadows && key.skin);
            assert_eq!(plan.runs(Pass::Shadow), key.shadows);
            assert_eq!(
                plan.runs(Pass::Visibility),
                key.skin && key.shadows && key.coverage && !key.msaa
            );
            assert_eq!(plan.runs(Pass::Bloom), key.bloom);
            assert!(plan.runs(Pass::Scene) && plan.runs(Pass::Composite));
            assert_eq!(plan.runs(Pass::Copy), key.capture);
            assert_eq!(plan.runs(Pass::Present), !key.capture);
            use wgpu::StoreOp::*;
            assert_eq!(
                plan.store(Resource::Atlas),
                if key.shadows { Store } else { Discard }
            );
            for r in [Resource::Depth, Resource::Samples] {
                assert_eq!(plan.store(r), Discard);
            }
            for r in [Resource::Color, Resource::Output] {
                assert_eq!(plan.store(r), Store);
            }
        }
    }
}
