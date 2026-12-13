//! The original rank flare and the five stars linked to the S result.
use super::{
    legacy_clips::ClipRoute,
    sprite_scene::{SourceSprite, SpriteCache},
    *,
};
use respect2mania::{
    gear::Affine,
    legacy_animation::{AuthoredEvents, Scene},
    scene_render::{Blend, Bounds},
    unity_curves::{self, Keyframe},
};

pub struct ResultAccent {
    pub art: Vec<Arc<RgbaImage>>,
    scene: Scene,
    parts: Vec<AccentPart>,
    duration: f64,
}

struct AccentPart {
    node: usize,
    texture: usize,
    order: i32,
    bounds: Bounds,
    colour: [u8; 4],
    additive: bool,
    cross: Option<Vec<Keyframe>>,
}

pub struct AccentPose {
    pub texture: usize,
    pub matrix: Affine,
    pub bounds: Bounds,
    pub colour: [u8; 4],
    pub additive: bool,
    pub cross: Option<f64>,
}

impl ResultAccent {
    pub fn duration(&self) -> f64 {
        self.duration
    }

    pub fn poses(&self, elapsed: f64) -> Vec<AccentPose> {
        if !(0.0..self.duration).contains(&elapsed) {
            return Vec::new();
        }
        let Ok(poses) =
            self.scene
                .sample_authored(elapsed, None, AuthoredEvents::default(), |_| false)
        else {
            return Vec::new();
        };
        self.parts
            .iter()
            .filter_map(|part| {
                let pose = poses.get(part.node).filter(|pose| pose.active)?;
                let colour = std::array::from_fn(|index| {
                    pose.style.colour[index].map_or(part.colour[index], |value| {
                        (value.clamp(0.0, 1.0) * 255.0).round_ties_even() as u8
                    })
                });
                let cross = part.cross.as_ref().map(|keys| {
                    unity_curves::sample(keys, elapsed, false)
                        .unwrap_or(0.0)
                        .clamp(0.0, 1.0)
                });
                (colour[3] > 0
                    && cross != Some(0.0)
                    && (!part.additive || colour[..3] != [0, 0, 0]))
                .then_some(AccentPose {
                    texture: part.texture,
                    matrix: pose.world,
                    bounds: part.bounds,
                    colour,
                    additive: part.additive,
                    cross,
                })
            })
            .collect()
    }
}

impl AssetStore {
    pub(super) fn read_result_accent(
        &mut self,
        cab: usize,
        root: &GameNode,
        clip_name: &str,
    ) -> Result<ResultAccent, String> {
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
        let mut curves = self.read_stage_curves(cab, clip_name)?;
        let duration = scene
            .clips
            .iter()
            .map(|clip| clip.duration)
            .fold(0.0, f64::max);
        let mut sprites = SpriteCache::new();
        let mut art = Vec::new();
        let mut parts = Vec::new();
        for (index, node) in nodes.iter().enumerate() {
            for &component in &node.components {
                if self.class_id(component)? != 212 {
                    continue;
                }
                let object = self.read(component)?;
                let Some(SourceSprite { base, .. }) =
                    self.source_sprite(component, &object, Affine::IDENTITY, None, &mut sprites)?
                else {
                    continue;
                };
                let texture = art
                    .iter()
                    .position(|image| Arc::ptr_eq(image, &base.image))
                    .unwrap_or_else(|| {
                        art.push(base.image);
                        art.len() - 1
                    });
                let cross = node.path.last().and_then(|name| {
                    curves.remove(&(name.to_owned(), "material._Amount".to_owned()))
                });
                parts.push(AccentPart {
                    node: index,
                    texture,
                    order: base.order,
                    bounds: base.rect,
                    colour: base.colour,
                    additive: base.blend == Blend::Add,
                    cross,
                });
            }
        }
        if parts.is_empty() || duration <= 0.0 {
            return Err(format!("Missing original result accent {clip_name}"));
        }
        parts.sort_by_key(|part| part.order);
        Ok(ResultAccent {
            art,
            scene,
            parts,
            duration,
        })
    }
}
