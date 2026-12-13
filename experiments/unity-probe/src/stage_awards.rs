//! DJMAX's original MAX COMBO and PERFECT PLAY overlays over the Gear.
use super::{
    legacy_clips::read_keys,
    original_effects::{StageTransform, read_visual_tween},
    sprite_scene::{SpriteCache, flag, integer},
    *,
};
use respect2mania::{
    decoration::{self, MaskMode, StaticMask},
    gear::Affine,
    original_demo::ClearEvent,
    scene_render::{self, Bounds, Draw, Layer, Viewport},
    unity_curves::{self, VisualTween},
};

#[derive(Default)]
pub struct StageAwards {
    max_combo: Option<Award>,
    perfect: Option<Award>,
}

impl StageAwards {
    fn get(&self, event: ClearEvent) -> Option<&Award> {
        match event {
            ClearEvent::MaxCombo => self.max_combo.as_ref(),
            ClearEvent::Perfect => self.perfect.as_ref(),
        }
    }

    pub fn duration(&self, event: ClearEvent) -> Option<f64> {
        self.get(event).map(|award| award.duration)
    }

    pub fn part_count(&self, event: ClearEvent) -> usize {
        self.get(event).map_or(0, |award| award.parts.len())
    }

    pub fn render(
        &self,
        view: Viewport,
        event: ClearEvent,
        time: f64,
    ) -> Result<RgbaImage, String> {
        scene_render::render(view, &self.draws(view, event, time)?)
            .map_err(|error| error.to_string())
    }

    pub(super) fn draws(
        &self,
        view: Viewport,
        event: ClearEvent,
        time: f64,
    ) -> Result<Vec<Draw>, String> {
        let Some(award) = self
            .get(event)
            .filter(|award| (0.0..award.duration).contains(&time))
        else {
            return Ok(Vec::new());
        };
        let masks = award
            .masks
            .iter()
            .map(|(mask, pose)| {
                let mut mask = mask.clone();
                mask.layer.matrix = pose.matrix(time);
                mask
            })
            .collect::<Vec<_>>();
        let mut draws = Vec::new();
        for part in &award.parts {
            let mut layer = part.layer.clone();
            let alpha = part.pose.tween.opacity(time);
            if alpha <= 0.0 {
                continue;
            }
            let width = layer.rect.width();
            let height = layer.rect.height();
            let scale_x = part.pose.sample("m_sizeX", width, time) / width;
            let scale_y = part.pose.sample("m_sizeY", part.initial_height, time) / height;
            if width * scale_x <= 1e-3 || height * scale_y <= 1e-3 {
                continue;
            }
            layer.rect = Bounds {
                left: layer.rect.left * scale_x,
                right: layer.rect.right * scale_x,
                bottom: layer.rect.bottom * scale_y,
                top: layer.rect.top * scale_y,
            };
            layer.matrix = part.pose.matrix(time);
            let [r, g, b] = part.pose.tween.tint(time);
            layer.colour = [r, g, b, (alpha * 255.0).round_ties_even() as u8];
            let selected = part
                .masks
                .iter()
                .map(|&index| masks[index].clone())
                .collect::<Vec<_>>();
            draws.extend(
                decoration::authored_draws(view, [(layer, part.mode)], &selected)
                    .map_err(|error| error.to_string())?,
            );
        }
        Ok(draws)
    }
}

struct Award {
    duration: f64,
    parts: Vec<AwardPart>,
    masks: Vec<(StaticMask, AwardPose)>,
}

struct AwardPart {
    layer: Layer,
    pose: AwardPose,
    mode: MaskMode,
    initial_height: f64,
    masks: Vec<usize>,
}

struct AwardPose {
    parent: Affine,
    rotation_degrees: f64,
    tween: VisualTween,
}

impl AwardPose {
    fn sample(&self, property: &str, fallback: f64, time: f64) -> f64 {
        let elapsed = (time * self.tween.speed).min(self.tween.duration);
        self.tween
            .curves
            .get(property)
            .and_then(|keys| unity_curves::sample(keys, elapsed, false))
            .unwrap_or(fallback)
    }

    fn matrix(&self, time: f64) -> Affine {
        let [x, y, sx, sy, _] = self.tween.pose(time);
        let angle = self
            .sample("m_rotationZ", self.rotation_degrees, time)
            .to_radians();
        let (sine, cosine) = angle.sin_cos();
        self.parent.compose(Affine([
            cosine * sx,
            -sine * sy,
            sine * sx,
            cosine * sy,
            x,
            y,
        ]))
    }
}

impl AssetStore {
    pub fn load_stage_awards(&mut self, aa: &Path) -> Result<StageAwards, String> {
        let assets =
            respect2mania::catalog::read_skin_sources(aa).map_err(|error| error.to_string())?;
        let mut load = |address| {
            assets
                .iter()
                .find(|asset| asset.address == address)
                .map(|asset| {
                    let root = self.load_prefab(aa, asset)?;
                    self.read_stage_award(root)
                })
                .transpose()
        };
        Ok(StageAwards {
            max_combo: load("Gears/GearMaxComboEffect")?,
            perfect: load("Gears/GearPerfectEffect")?,
        })
    }

    fn read_stage_award(&mut self, root: ObjectId) -> Result<Award, String> {
        let nodes = self.walk_gameobjects(root)?;
        let transforms = self.stage_transforms(&nodes)?;
        let mut targets = HashMap::<ObjectId, Vec<usize>>::new();
        let mut sprites = SpriteCache::new();
        let mut renderers = Vec::new();
        let mut masks = Vec::new();
        let mut length = 0.0_f64;
        for node in &nodes {
            let mut graphics = None;
            let mut bindings = HashMap::new();
            for &component in &node.components {
                let class = self.class_id(component)?;
                if matches!(class, 212 | 331) && graphics.is_none() {
                    graphics = Some((component, class));
                } else if let Some(name) = self.script_name(component)? {
                    bindings.insert(name, component);
                }
            }
            let Some((renderer, class)) = graphics else {
                continue;
            };
            let data = self.read(renderer)?;
            if !flag(&data, "m_Enabled", true)? || !flag(&self.read(node.id)?, "m_IsActive", true)?
            {
                continue;
            }
            let is_mask = class == 331;
            let colour = if is_mask {
                [1.0; 4]
            } else {
                vector(property(&data, "m_Color")?, ["r", "g", "b", "a"])?
            };
            let transform = *transforms
                .get(&node.id)
                .ok_or("Missing on-Gear award transform")?;
            let controller = bindings
                .get("cvy")
                .or_else(|| bindings.get("cus"))
                .map(|&component| self.read(component))
                .transpose()?;
            let (pose, duration) =
                self.award_pose(renderer, transform, controller.as_ref(), colour)?;
            length = length.max(duration);
            if is_mask {
                let Some((&helper, mut mask)) = bindings
                    .get("SpriteMaskSortingLayerHelper")
                    .zip(self.read_static_mask(renderer)?)
                else {
                    continue;
                };
                let data = self.read(helper)?;
                mask.sorting_range = None; // Target renderer IDs determine the award mask.
                for pointer in array(property(&data, "m_targetSprites")?)? {
                    if let Some(target) = self.resolve_value(helper.cab, pointer)? {
                        targets.entry(target).or_default().push(masks.len());
                    }
                }
                masks.push((mask, pose));
            } else {
                let draw_mode = integer(&data, "m_DrawMode", 0)?;
                let zero_height =
                    draw_mode != 0 && vector(property(&data, "m_Size")?, ["x", "y"])?[1] == 0.0;
                // The MAX COMBO icon grows from zero height. Keep a positive
                // template for its pivot, then apply the actual height per frame.
                if let Some(mut sprite) = self.source_sprite(
                    renderer,
                    &data,
                    Affine::IDENTITY,
                    zero_height.then_some(1.0),
                    &mut sprites,
                )? {
                    if draw_mode != 1 {
                        sprite.base.slice = None;
                    }
                    let height = if zero_height {
                        0.0
                    } else {
                        sprite.base.rect.height()
                    };
                    renderers.push((renderer, sprite, pose, height));
                }
            }
        }
        let parts = renderers
            .into_iter()
            .filter_map(|(renderer, sprite, pose, initial_height)| {
                let selected = targets.remove(&renderer).unwrap_or_default();
                if sprite.mask == MaskMode::Inside && selected.is_empty() {
                    return None;
                }
                Some(AwardPart {
                    layer: sprite.base,
                    pose,
                    mode: sprite.mask,
                    initial_height,
                    masks: selected,
                })
            })
            .collect::<Vec<_>>();
        if parts.is_empty() || !(0.0 < length && length <= 30.0) {
            return Err("Invalid original on-Gear award".into());
        }
        Ok(Award {
            parts,
            masks,
            duration: length,
        })
    }

    fn award_pose(
        &mut self,
        renderer: ObjectId,
        pose: StageTransform,
        controller: Option<&UnityObject>,
        colour: [f64; 4],
    ) -> Result<(AwardPose, f64), String> {
        let transform = self.transform_of(renderer)?;
        let object = self.read(transform)?;
        let [x, y, z, w] = vector(property(&object, "m_LocalRotation")?, ["x", "y", "z", "w"])?;
        let angle = (2.0 * (w * z + x * y))
            .atan2(1.0 - 2.0 * (y * y + z * z))
            .to_degrees();
        let parent = self
            .resolve_value(transform.cab, property(&object, "m_Father")?)?
            .map(|id| self.world_matrix(id))
            .transpose()?
            .unwrap_or(Affine::IDENTITY);
        let (speed, duration) = controller
            .map(|data| {
                Ok::<_, String>((
                    number(property(data, "m_speed")?)?,
                    number(property(data, "m_duration")?)?,
                ))
            })
            .transpose()?
            .unwrap_or((1.0, 1.0));
        if speed <= 0.0 || duration <= 0.0 {
            return Err("Invalid DJMAX award tween duration or speed".into());
        }
        let mut tween = read_visual_tween(controller, pose, colour, speed / duration, 1.0)?;
        if let Some(controller) = controller {
            for field in ["m_rotationZ", "m_sizeX", "m_sizeY"] {
                if let Some(curve) = controller.get(field).filter(|value| {
                    value
                        .as_object()
                        .is_some_and(|data| data.contains_key("m_Curve"))
                }) {
                    tween
                        .curves
                        .insert(field.to_owned(), read_keys(curve, None)?);
                }
            }
        }
        let lifetime = controller.map_or(0.0, |_| duration / speed);
        Ok((
            AwardPose {
                parent,
                rotation_degrees: angle,
                tween,
            },
            lifetime,
        ))
    }
}
