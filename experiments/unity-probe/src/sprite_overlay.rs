//! Sample animated SpriteRenderer overlays in source coordinates.
use super::{
    sprite_scene::{SourceSprite, SpriteCache},
    *,
};
use respect2mania::{
    gear::Affine,
    legacy_animation::{AuthoredEvents, Scene},
    scene_render::{Blend, Bounds, Layer},
    unity_curves::{self, Keyframe},
};

pub struct SpriteOverlay {
    pub art: Vec<Arc<RgbaImage>>,
    scene: Scene,
    parts: Vec<OverlayPart>,
    duration: f64,
}

struct OverlayPart {
    node: usize,
    texture: usize,
    order: i32,
    bounds: Bounds,
    colour: [u8; 4],
    additive: bool,
    cross: Option<Vec<Keyframe>>,
}

pub struct OverlayPose {
    pub texture: usize,
    pub order: i32,
    pub matrix: Affine,
    pub bounds: Bounds,
    pub colour: [u8; 4],
    pub additive: bool,
    pub cross: Option<f64>,
}

impl SpriteOverlay {
    pub fn duration(&self) -> f64 {
        self.duration
    }

    pub(super) fn layers(&self, elapsed: f64) -> impl Iterator<Item = Layer> + '_ {
        self.poses(elapsed).into_iter().map(|pose| Layer {
            image: self.art[pose.texture].clone(),
            matrix: pose.matrix,
            rect: pose.bounds,
            order: pose.order,
            colour: pose.colour,
            blend: if pose.additive {
                Blend::Add
            } else {
                Blend::Over
            },
            slice: None,
            clip_bottom: None,
        })
    }

    pub fn poses(&self, elapsed: f64) -> Vec<OverlayPose> {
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
                let mut colour = std::array::from_fn(|index| {
                    pose.style.colour[index].map_or(part.colour[index], |value| {
                        (value.clamp(0.0, 1.0) * 255.0).round_ties_even() as u8
                    })
                });
                if let Some(alpha) = pose.style.alpha {
                    colour[3] = (alpha.clamp(0.0, 1.0) * 255.0).round_ties_even() as u8;
                }
                let cross = part.cross.as_ref().map(|keys| {
                    unity_curves::sample(keys, elapsed, false)
                        .unwrap_or(0.0)
                        .clamp(0.0, 1.0)
                });
                (colour[3] > 0
                    && cross != Some(0.0)
                    && (!part.additive || colour[..3] != [0, 0, 0]))
                .then_some(OverlayPose {
                    texture: part.texture,
                    order: part.order,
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
    pub(super) fn read_sprite_overlay(
        &mut self,
        nodes: &[GameNode],
        scene: Scene,
        hidden: &HashSet<ObjectId>,
        overrides: &HashMap<ObjectId, ObjectId>,
        cross_curves: &HashMap<String, Vec<Keyframe>>,
        sprites: &mut SpriteCache,
    ) -> Result<SpriteOverlay, String> {
        let duration = scene
            .clips
            .iter()
            .map(|clip| clip.duration)
            .fold(0.0, f64::max);
        let mut art = Vec::new();
        let mut parts = Vec::new();
        for (index, node) in nodes.iter().enumerate() {
            if hidden.contains(&node.id) {
                continue;
            }
            for &component in &node.components {
                if self.class_id(component)? != 212 {
                    continue;
                }
                let object = self.read(component)?;
                let Some(SourceSprite { base, .. }) = self.source_sprite_with_override(
                    component,
                    &object,
                    Affine::IDENTITY,
                    None,
                    sprites,
                    overrides.get(&component).copied(),
                )?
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
                let cross = node
                    .path
                    .last()
                    .and_then(|name| cross_curves.get(name))
                    .cloned();
                parts.push(OverlayPart {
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
            return Err("Original sprite overlay has no animation".into());
        }
        parts.sort_by_key(|part| part.order);
        Ok(SpriteOverlay {
            art,
            scene,
            parts,
            duration,
        })
    }
}
