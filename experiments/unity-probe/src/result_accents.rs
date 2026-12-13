//! The original rank flare and the five stars linked to the S result.
use super::{legacy_clips::ClipRoute, *};

impl AssetStore {
    pub(super) fn read_result_accent(
        &mut self,
        cab: usize,
        root: &GameNode,
        clip_name: &str,
    ) -> Result<SpriteOverlay, String> {
        let nodes = self.walk_gameobjects(root.id)?;
        let mut routes = HashMap::new();
        for &component in &root.components {
            if self.class_id(component)? == 111 {
                routes.insert(component, ClipRoute::ResultAccent);
            }
        }
        let scene = self.decoration_motion(
            &nodes,
            &mut HashSet::new(),
            &routes,
            &HashMap::new(),
            &HashSet::from([root.id]),
            &HashMap::new(),
            true,
        )?;
        let cross_curves = self
            .read_stage_curves(cab, clip_name)?
            .into_iter()
            .filter_map(|((name, property), keys)| {
                (property == "material._Amount").then_some((name, keys))
            })
            .collect();
        self.read_sprite_overlay(
            &nodes,
            scene,
            &HashSet::new(),
            &HashMap::new(),
            &cross_curves,
            &mut HashMap::new(),
        )
    }
}
