//! Authored DJMAX hit sprites and judgement tween trees.
use super::{
    legacy_clips::read_keys,
    preview_random::PreviewRandom,
    sprite_scene::{flag, integer, SpriteCache},
    *,
};
use respect2mania::{
    decoration::{self, FrameArt, MaskMode, StaticMask},
    original_demo::{button_tracks, DemoHit, SIDE_TRACKS},
    osk::Skin,
    scene_render::{self, Blend, Bounds, Draw, Layer, Viewport},
    skin_effects::{JUDGEMENT_FRAME_MS, JUDGEMENT_VISIBLE_MS},
    unity_curves::VisualTween,
};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HudDisplay {
    #[default]
    Front,
    Back,
    Off,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PreviewEffects {
    pub hit_explosions: bool,
    pub judgement: HudDisplay,
    pub judgement_position: i8,
    pub fever: HudDisplay,
    pub fever_position: i8,
    pub gear_transparency: u8,
    pub timing: TimingSettings,
    pub side_display: SideSettings,
    pub key_light: KeyLight,
}

impl Default for PreviewEffects {
    fn default() -> Self {
        Self {
            hit_explosions: true,
            judgement: HudDisplay::Front,
            judgement_position: 0,
            fever: HudDisplay::Front,
            fever_position: 0,
            gear_transparency: 0,
            timing: TimingSettings::default(),
            side_display: SideSettings::default(),
            key_light: KeyLight::Full,
        }
    }
}

pub(super) struct HitAnimation {
    frames: Vec<Option<(FrameArt, f64)>>,
    fps: f64,
    world: Affine,
    order: i32,
    alpha: u8,
    blend: Blend,
}

impl HitAnimation {
    pub(super) fn layer(&self, time: f64) -> Option<Layer> {
        (time >= 0.0).then_some(())?;
        self.frame((time * self.fps) as usize)
    }

    fn frame(&self, index: usize) -> Option<Layer> {
        let (frame, units) = self.frames.get(index)?.as_ref()?;
        Some(Layer {
            image: frame.image.clone(),
            matrix: self.world,
            rect: sprite_bounds(frame, *units),
            order: self.order,
            colour: [255, 255, 255, self.alpha],
            blend: self.blend,
            slice: None,
            clip_bottom: None,
        })
    }
}

pub(super) const MAX_FERMION_ANIMATIONS: usize = 32;

pub(super) struct FermionSparks {
    pool: Vec<(HitAnimation, StageTransform)>,
    seed: u32,
}

impl FermionSparks {
    pub fn duration(&self) -> f64 {
        self.pool
            .iter()
            .map(|(clip, _)| clip.frames.len() as f64 / clip.fps)
            .fold(0.0, f64::max)
    }

    pub fn draws<'a>(
        &'a self,
        time: f64,
        skipped: usize,
        presses: &'a [f64],
    ) -> impl Iterator<Item = Draw> + 'a {
        let first = presses.len().saturating_sub(self.pool.len());
        presses
            .iter()
            .enumerate()
            .skip(first)
            .filter_map(move |(index, &when)| {
                let index = index + skipped;
                let (effect, pose) = &self.pool[(index + 1) % self.pool.len()];
                let age = time - when;
                if age < 0.0 {
                    return None;
                }
                let frame = ((age * effect.fps) as usize).min(effect.frames.len().checked_sub(1)?);
                let mut layer = effect.frame(frame)?;
                let mut random = PreviewRandom::new(self.seed.wrapping_add(index as u32));
                let x = -320.0 + 640.0 * random.sample();
                let y = -430.0 + 150.0 * random.sample();
                let [sx, sy] = pose.scale;
                layer.matrix = pose.parent.compose(Affine([sx, 0.0, 0.0, sy, x, y]));
                Some(Draw { layer, mask: None })
            })
    }
}

#[derive(Default)]
pub struct SourceCoolbombs {
    tracks: HashMap<(u8, bool), Arc<HitAnimation>>,
}

impl SourceCoolbombs {
    pub(super) fn duration(&self) -> f64 {
        self.tracks
            .values()
            .map(|clip| clip.frames.len() as f64 / clip.fps)
            .fold(0.0, f64::max)
    }

    pub(super) fn draws<'a>(
        &'a self,
        time: f64,
        hits: &'a [Option<DemoHit>; 16],
    ) -> impl Iterator<Item = Draw> + 'a {
        hits.iter()
            .flatten()
            .filter(|hit| hit.contact)
            .filter_map(move |hit| {
                let layer = self
                    .tracks
                    .get(&(hit.track, hit.grade == 100))?
                    .layer(time - hit.when)?;
                Some(Draw { layer, mask: None })
            })
    }
}

struct TweenSprite {
    layer: Layer,
    parent: Affine,
    tween: VisualTween,
    mask: MaskMode,
}

struct Judgement {
    sprites: Vec<TweenSprite>,
    masks: Vec<(StaticMask, Vec<i32>)>,
    speed: f64,
    duration: f64,
}

impl Judgement {
    fn poses(
        &self,
        age: f64,
        display: HudDisplay,
    ) -> impl Iterator<Item = (&TweenSprite, [f64; 5])> + '_ {
        let time = age * self.speed;
        let visible = display != HudDisplay::Off && (0.0..self.duration).contains(&time);
        self.sprites.iter().filter_map(move |sprite| {
            if !visible || !(0.0..sprite.tween.duration).contains(&(time * sprite.tween.speed)) {
                return None;
            }
            let pose = sprite.tween.pose(time);
            let [_, _, sx, sy, alpha] = pose;
            (alpha > 0.0 && sx != 0.0 && sy != 0.0).then_some((sprite, pose))
        })
    }

    fn layers(
        &self,
        age: f64,
        position: i8,
        display: HudDisplay,
    ) -> impl Iterator<Item = (Layer, MaskMode)> + '_ {
        let time = age * self.speed;
        let offset = f64::from(position) * 40.0;
        self.poses(age, display)
            .map(move |(sprite, [x, y, sx, sy, alpha])| {
                let mut layer = sprite.layer.clone();
                layer.matrix = sprite.parent.compose(Affine([sx, 0.0, 0.0, sy, x, y]));
                layer.matrix.0[5] += offset;
                let [r, g, b] = sprite.tween.tint(time);
                layer.colour = [r, g, b, (alpha * 255.0).round_ties_even() as u8];
                layer.order = layer_order(layer.order, display);
                (layer, sprite.mask)
            })
    }

    fn draws(
        &self,
        view: Viewport,
        age: f64,
        options: PreviewEffects,
    ) -> Result<Vec<Draw>, String> {
        let masks: Vec<_> = self
            .masks
            .iter()
            .map(|(mask, orders)| {
                let mut mask = mask.clone();
                mask.layer.matrix.0[5] += f64::from(options.judgement_position) * 40.0;
                let mapped = orders
                    .iter()
                    .map(|&order| layer_order(order, options.judgement));
                if let (Some(back), Some(front)) = (mapped.clone().min(), mapped.max()) {
                    mask.sorting_range = Some((back.saturating_sub(1), front));
                }
                mask
            })
            .collect();
        let layers = self.layers(age, options.judgement_position, options.judgement);
        decoration::authored_draws(view, layers, &masks).map_err(|error| error.to_string())
    }

    fn bake(&self) -> Result<Vec<RgbaImage>, String> {
        let duration = self.duration / self.speed;
        if !duration.is_finite() || !(0.0..=30.0).contains(&duration) {
            return Err("Judgement animation duration exceeds the frame budget".into());
        }
        let count = (duration * 120.0).ceil().max(1.0) as usize;
        let time_at = |index| duration * (index as f64 + 0.5) / count as f64;
        // Determine the visible span before quantizing sprite opacity for rasterization.
        let mut visible = (0..count).filter(|&index| {
            self.poses(time_at(index), HudDisplay::Front)
                .any(|(_, pose)| pose[4] > 1.0 / 255.0)
        });
        let Some(first) = visible.next() else {
            return Ok(Vec::new());
        };
        let last = visible.next_back().unwrap_or(first);
        let frame_count = (JUDGEMENT_VISIBLE_MS / JUDGEMENT_FRAME_MS).ceil() as usize;
        let samples: Vec<_> = (0..frame_count)
            .map(|index| time_at(first + (2 * index + 1) * (last - first + 1) / (2 * frame_count)))
            .collect();
        let bounds = samples
            .iter()
            .flat_map(|&time| {
                self.layers(time, 0, HudDisplay::Front)
                    .map(|(layer, _)| layer.bounds())
            })
            .filter(|bounds| bounds.valid())
            .reduce(Bounds::union);
        let Some(bounds) = bounds else {
            return Ok(Vec::new());
        };
        let scale = (508.0 / bounds.width().max(bounds.height())).min(1.0);
        let width = (bounds.width() * scale).ceil() as u32 + 4;
        let height = (bounds.height() * scale).ceil() as u32 + 4;
        let left = bounds.left - 2.0 / scale;
        let top = bounds.top + 2.0 / scale;
        let view = Viewport {
            bounds: Bounds {
                left,
                top,
                bottom: top - f64::from(height) / scale,
                right: left + f64::from(width) / scale,
            },
            width,
            height,
        };
        let frames = samples
            .into_iter()
            .map(|time| {
                let mut draws = self.draws(view, time, PreviewEffects::default())?;
                for draw in &mut draws {
                    snap_unscaled_judgement(&mut draw.layer, view, scale);
                }
                scene_render::render(view, &draws).map_err(|error| error.to_string())
            })
            .collect::<Result<Vec<_>, _>>()?;
        if frames.iter().skip(1).all(|frame| frame == &frames[0])
            || frames
                .iter()
                .all(|frame| frame.pixels().all(|pixel| pixel[3] == 0))
        {
            return Ok(Vec::new());
        }
        Ok(frames)
    }
}

fn snap_unscaled_judgement(layer: &mut Layer, view: Viewport, scale: f64) {
    let [a, b, c, d, x, y] = layer.matrix.0;
    let width = layer.rect.width() * a * scale;
    let height = layer.rect.height() * d * scale;
    // At native texel size, keep thin strokes sharp through the stationary pose.
    if b != 0.0
        || c != 0.0
        || (width / f64::from(layer.image.width()) - 1.0).abs() > 4.0 * f64::EPSILON
        || (height / f64::from(layer.image.height()) - 1.0).abs() > 4.0 * f64::EPSILON
    {
        return;
    }
    let left = (a * layer.rect.left + x - view.bounds.left) * scale;
    let top = (view.bounds.top - (d * layer.rect.top + y)) * scale;
    layer.matrix.0[4] += (left.round() - left) / scale;
    layer.matrix.0[5] -= (top.round() - top) / scale;
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    #[test]
    fn native_size_judgement_keeps_a_one_pixel_stroke_sharp() {
        let mut sprite = RgbaImage::new(3, 2);
        for y in 0..2 {
            sprite.put_pixel(1, y, Rgba([255; 4]));
        }
        let view = Viewport {
            bounds: Bounds {
                left: 0.0,
                bottom: 0.0,
                right: 8.0,
                top: 8.0,
            },
            width: 8,
            height: 8,
        };
        let mut layer = Layer {
            image: Arc::new(sprite),
            matrix: Affine([1.0, 0.0, 0.0, 1.0, 2.3, 3.7]),
            rect: Bounds {
                left: 0.0,
                bottom: 0.0,
                right: 3.0,
                top: 2.0,
            },
            order: 0,
            colour: [255; 4],
            blend: Blend::Over,
            slice: None,
            clip_bottom: None,
        };
        snap_unscaled_judgement(&mut layer, view, 1.0);
        let rendered = scene_render::render(view, &[Draw { layer, mask: None }]).unwrap();
        assert_eq!(rendered.get_pixel(3, 2)[3], 255);
        assert_eq!(rendered.get_pixel(4, 2)[3], 0);
        assert_eq!(rendered.pixels().filter(|pixel| pixel[3] != 0).count(), 2);
    }
}

#[derive(Default)]
pub struct SourceJudgements {
    max: Option<Judgement>,
    entries: BTreeMap<u8, Judgement>,
}

impl SourceJudgements {
    /// Bake the native poses into the 50 ms legacy osu!mania frame slots.
    pub fn add_osk_animations(&self, skin: &mut Skin) -> Vec<String> {
        let mut warnings = Vec::new();
        for (target, source) in [
            ("300g", self.max.as_ref()),
            ("300", self.entries.get(&100)),
            ("200", self.entries.get(&80)),
            ("100", self.entries.get(&60)),
            ("50", self.entries.get(&40)),
            ("0", self.entries.get(&0)),
        ] {
            let Some(source) = source else { continue };
            match source.bake() {
                Ok(frames) => {
                    for (index, frame) in frames.into_iter().enumerate() {
                        skin.images
                            .insert(format!("mania-hit{target}-{index}.png"), Arc::new(frame));
                    }
                }
                Err(error) => warnings.push(format!("Judgement {target} animation: {error}")),
            }
        }
        warnings
    }

    pub(super) fn duration(&self) -> f64 {
        self.entries
            .values()
            .map(|clip| clip.duration / clip.speed)
            .fold(0.0, f64::max)
    }

    pub(super) fn draws(
        &self,
        view: Viewport,
        time: f64,
        hit: DemoHit,
        options: PreviewEffects,
    ) -> Result<Vec<Draw>, String> {
        match self.entries.get(&hit.grade) {
            Some(clip) => clip.draws(view, time - hit.when, options),
            None => Ok(Vec::new()),
        }
    }
}

fn sprite_bounds(frame: &FrameArt, units: f64) -> Bounds {
    let [x, y] = frame.pivot;
    let width = f64::from(frame.image.width()) / units;
    let height = f64::from(frame.image.height()) / units;
    Bounds {
        left: -x * width,
        right: (1.0 - x) * width,
        bottom: -y * height,
        top: (1.0 - y) * height,
    }
}

pub(super) fn layer_order(order: i32, display: HudDisplay) -> i32 {
    if display == HudDisplay::Back && order >= 200 {
        100 + order % 100
    } else {
        order
    }
}

#[derive(Clone, Copy)]
pub(super) struct StageTransform {
    pub parent: Affine,
    world: Affine,
    position: [f64; 2],
    scale: [f64; 2],
}

pub(super) fn read_visual_tween(
    data: Option<&UnityObject>,
    pose: StageTransform,
    [r, g, b, alpha]: [f64; 4],
    speed: f64,
    duration: f64,
) -> Result<VisualTween, String> {
    let mut curves = BTreeMap::new();
    for field in [
        "m_positionX",
        "m_positionY",
        "m_scaleX",
        "m_scaleY",
        "m_colorR",
        "m_colorG",
        "m_colorB",
        "m_colorA",
    ] {
        if let Some(curve) = data.and_then(|data| data.get(field)) {
            if curve
                .as_object()
                .is_some_and(|object| object.contains_key("m_Curve"))
            {
                curves.insert(field.to_owned(), read_keys(curve, None)?);
            }
        }
    }
    Ok(VisualTween {
        speed,
        duration,
        position: pose.position,
        scale: pose.scale,
        alpha,
        rgb: [r, g, b],
        curves,
    })
}

impl AssetStore {
    pub(super) fn read_fermion_sparks(
        &mut self,
        controller: ObjectId,
        data: &UnityObject,
        nodes: &[GameNode],
        seed: u32,
        preview: bool,
    ) -> Result<(Option<FermionSparks>, Vec<ObjectId>), String> {
        let mut hidden = Vec::new();
        let mut animations = Vec::new();
        if flag(data, "m_Enabled", true)? {
            for pointer in array(property(data, "m_spriteAnims")?)? {
                let Some(id) = self.resolve_value(controller.cab, pointer)? else {
                    continue;
                };
                let raw = self.read(id)?;
                let renderer = required(
                    self.resolve_value(id.cab, property(&raw, "m_targetSprite")?)?,
                    "Fermion spark renderer",
                )?;
                let owner = self.owner(renderer)?;
                hidden.push(owner);
                animations.push((id, owner));
            }
        }
        if !preview || animations.is_empty() {
            return Ok((None, hidden));
        }
        if animations.len() > MAX_FERMION_ANIMATIONS {
            return Err("Fermion spark pool exceeds the preview budget".into());
        }
        let poses = self.stage_transforms(nodes)?;
        let mut cache = SpriteCache::new();
        let mut pool = Vec::new();
        for (id, owner) in animations {
            let pose = *poses
                .get(&owner)
                .ok_or("Fermion spark transform outside prefab")?;
            pool.push((self.source_hit_animation(id, &poses, &mut cache)?, pose));
        }
        Ok((Some(FermionSparks { pool, seed }), hidden))
    }

    pub(super) fn stage_transforms(
        &mut self,
        nodes: &[GameNode],
    ) -> Result<HashMap<ObjectId, StageTransform>, String> {
        let mut poses = HashMap::<_, StageTransform>::new();
        for node in nodes {
            for &id in &node.components {
                if self.class_id(id)? != 4 {
                    continue;
                }
                let data = self.read(id)?;
                let parent = node
                    .parent
                    .and_then(|parent| poses.get(&parent))
                    .map_or(Affine::IDENTITY, |pose| pose.world);
                let [x, y] = vector(property(&data, "m_LocalPosition")?, ["x", "y"])?;
                let [sx, sy] = vector(property(&data, "m_LocalScale")?, ["x", "y"])?;
                let world = parent.compose(Affine([sx, 0.0, 0.0, sy, x, y]));
                poses.insert(
                    node.id,
                    StageTransform {
                        parent,
                        world,
                        position: [x, y],
                        scale: [sx, sy],
                    },
                );
                break;
            }
        }
        Ok(poses)
    }

    fn root_controller(&mut self, node: &GameNode, script: &str) -> Result<ObjectId, String> {
        for &id in &node.components {
            if self.script_name(id)?.as_deref() == Some(script) {
                return Ok(id);
            }
        }
        Err(format!("Missing {script}"))
    }

    pub fn extract_source_coolbombs(
        &mut self,
        root: ObjectId,
        mode: usize,
    ) -> Result<SourceCoolbombs, String> {
        let tracks = button_tracks(mode).ok_or("Unsupported original key mode")?;
        let nodes = self.walk_gameobjects(root)?;
        let controller = self.root_controller(&nodes[0], "SteamCoolbombController")?;
        let data = self.read(controller)?;
        let poses = self.stage_transforms(&nodes)?;
        let rows = array(property(&data, &format!("m_key{}Coolbombs", mode.min(6)))?)?;
        let triggers = array(property(&data, "m_lrCoolbombs")?)?;
        let mut result = SourceCoolbombs::default();
        let mut cache = SpriteCache::new();
        let mut animations = HashMap::<_, Arc<HitAnimation>>::new();
        for row in rows.iter().chain(triggers) {
            let track =
                u8::try_from(get_int(row, "TrackIndex")?).map_err(|_| "Invalid Coolbomb track")?;
            if !tracks.contains(&track) && !SIDE_TRACKS.contains(&track) {
                continue;
            }
            for (field_name, max) in [("NormalSpriteAnim", false), ("MaxSpriteAnim", true)] {
                let Some(id) = self.resolve_value(controller.cab, field(row, field_name)?)? else {
                    continue;
                };
                let animation = if let Some(animation) = animations.get(&id) {
                    animation.clone()
                } else {
                    let animation = Arc::new(self.source_hit_animation(id, &poses, &mut cache)?);
                    animations.insert(id, animation.clone());
                    animation
                };
                result.tracks.insert((track, max), animation);
            }
        }
        Ok(result)
    }

    pub(super) fn source_hit_animation(
        &mut self,
        id: ObjectId,
        poses: &HashMap<ObjectId, StageTransform>,
        cache: &mut SpriteCache,
    ) -> Result<HitAnimation, String> {
        let object = self.read(id)?;
        let fps = number(property(&object, "m_fps")?)?;
        if fps <= 0.0 {
            return Err("Invalid SpriteAnimator FPS".into());
        }
        let renderer = required(
            self.resolve_value(id.cab, property(&object, "m_targetSprite")?)?,
            "SpriteAnimator renderer",
        )?;
        let data = self.read(renderer)?;
        let owner = self.owner(renderer)?;
        let world = poses
            .get(&owner)
            .ok_or("SpriteAnimator renderer is outside the prefab")?
            .world;
        let flip = [
            boolean(property(&data, "m_FlipX")?)?,
            boolean(property(&data, "m_FlipY")?)?,
        ];
        let refs = array(property(&object, "m_sprites")?)?;
        if refs.len() > MAX_FRAMES {
            return Err("SpriteAnimator exceeds source frame budget".into());
        }
        let frames = refs
            .iter()
            .map(|reference| {
                self.resolve_value(id.cab, reference)?
                    .map(|id| self.source_sprite_frame(id, flip, false, cache))
                    .transpose()
            })
            .collect::<Result<_, String>>()?;
        let order = i32::try_from(integer(&data, "m_SortingOrder", 0)?)
            .map_err(|_| "Invalid SpriteAnimator sorting order")?;
        let alpha = rgba(property(&data, "m_Color")?)?[3];
        let blend = self.material_blend(renderer, &data)?;
        Ok(HitAnimation {
            frames,
            fps,
            world,
            order,
            alpha,
            blend,
        })
    }

    pub fn extract_source_judgements(
        &mut self,
        root: ObjectId,
    ) -> Result<SourceJudgements, String> {
        let nodes = self.walk_gameobjects(root)?;
        let controller = self.root_controller(&nodes[0], "SteamGearJudgmentController")?;
        let data = self.read(controller)?;
        let transforms = self.stage_transforms(&nodes)?;
        let mut cache = SpriteCache::new();
        let mut result = SourceJudgements::default();
        for grade in [
            None,
            Some(0),
            Some(1),
            Some(10),
            Some(20),
            Some(30),
            Some(40),
            Some(50),
            Some(60),
            Some(70),
            Some(80),
            Some(90),
            Some(100),
        ] {
            let name = if grade == Some(0) {
                "m_break".to_owned()
            } else if let Some(grade) = grade {
                format!("m_max{grade}")
            } else {
                "m_max".to_owned()
            };
            let Some(value) = data.get(&name) else {
                continue;
            };
            let Some(id) = self.resolve_value(controller.cab, value)? else {
                continue;
            };
            let raw = self.read(id)?;
            let speed = number(property(&raw, "m_speed")?)?;
            let duration = number(property(&raw, "m_duration")?)?;
            if speed <= 0.0 || duration <= 0.0 {
                continue;
            }
            let branch = self.owner(id)?;
            let masks = self.judgement_masks(branch, &transforms)?;
            let mut sprites = Vec::new();
            let mut leaves = Vec::new();
            self.tween_leaves(id, 1.0, 0, &mut leaves)?;
            for (leaf, rate) in leaves {
                let tween = self.read(leaf)?;
                let Some(renderer) =
                    self.resolve_value(leaf.cab, property(&tween, "m_cachedTarget")?)?
                else {
                    continue;
                };
                if self.class_id(renderer)? != 212 {
                    continue;
                }
                if let Some(sprite) =
                    self.judgement_sprite(renderer, &tween, rate / speed, &transforms, &mut cache)?
                {
                    sprites.push(sprite);
                }
            }
            let judgement = Judgement {
                sprites,
                masks,
                speed,
                duration,
            };
            if let Some(grade) = grade {
                result.entries.insert(grade, judgement);
            } else {
                result.max = Some(judgement);
            }
        }
        Ok(result)
    }

    fn tween_leaves(
        &mut self,
        id: ObjectId,
        speed: f64,
        depth: usize,
        leaves: &mut Vec<(ObjectId, f64)>,
    ) -> Result<(), String> {
        if depth >= 10 || leaves.len() >= MAX_NODES {
            return Err("Judgement tween graph exceeds budget".into());
        }
        let data = self.read(id)?;
        if let Some(children) = data.get("m_subTweener") {
            let speed = speed * number(property(&data, "m_speed")?)?;
            for child in array(children)? {
                if let Some(child) = self.resolve_value(id.cab, child)? {
                    self.tween_leaves(child, speed, depth + 1, leaves)?;
                }
            }
        } else {
            leaves.push((id, speed));
        }
        Ok(())
    }

    fn judgement_masks(
        &mut self,
        branch: ObjectId,
        transforms: &HashMap<ObjectId, StageTransform>,
    ) -> Result<Vec<(StaticMask, Vec<i32>)>, String> {
        let mut masks = Vec::new();
        for node in self.walk_gameobjects(branch)? {
            let mut orders = HashMap::new();
            for &id in &node.components {
                if self.script_name(id)?.as_deref() != Some("SpriteMaskSortingLayerHelper") {
                    continue;
                }
                let data = self.read(id)?;
                if !flag(&data, "m_Enabled", true)? {
                    continue;
                }
                let Some(target) = self.resolve_value(id.cab, property(&data, "m_targetMask")?)?
                else {
                    continue;
                };
                let mut target_orders = Vec::new();
                for ptr in array(property(&data, "m_targetSprites")?)? {
                    if let Some(id) = self.resolve_value(id.cab, ptr)? {
                        let order = integer(&self.read(id)?, "m_SortingOrder", 0)?;
                        target_orders.push(
                            i32::try_from(order)
                                .map_err(|_| "Invalid judgement mask sorting order")?,
                        );
                    }
                }
                orders.insert(target, target_orders);
            }
            for id in node.components {
                if self.class_id(id)? == 331 {
                    if let Some(mut mask) = self.read_static_mask(id)? {
                        mask.layer.matrix = transforms
                            .get(&node.id)
                            .ok_or("Judgement mask outside prefab")?
                            .world;
                        masks.push((mask, orders.remove(&id).unwrap_or_default()));
                    }
                }
            }
        }
        Ok(masks)
    }

    fn judgement_sprite(
        &mut self,
        renderer: ObjectId,
        data: &UnityObject,
        relative_speed: f64,
        transforms: &HashMap<ObjectId, StageTransform>,
        cache: &mut SpriteCache,
    ) -> Result<Option<TweenSprite>, String> {
        let raw = self.read(renderer)?;
        let Some(sprite) = self.resolve_value(renderer.cab, property(&raw, "m_Sprite")?)? else {
            return Ok(None);
        };
        let (frame, units) = self.source_sprite_frame(sprite, [false; 2], false, cache)?;
        let pose = transforms
            .get(&self.owner(renderer)?)
            .ok_or("Judgement sprite outside prefab")?;
        let speed = number(property(data, "m_speed")?)? * relative_speed;
        let duration = number(property(data, "m_duration")?)?;
        if speed <= 0.0 || duration <= 0.0 {
            return Ok(None);
        }
        let tween = read_visual_tween(
            Some(data),
            *pose,
            vector(property(&raw, "m_Color")?, ["r", "g", "b", "a"])?,
            speed,
            duration,
        )?;
        let order = i32::try_from(integer(&raw, "m_SortingOrder", 0)?)
            .map_err(|_| "Invalid judgement sorting order")?;
        let rect = sprite_bounds(&frame, units);
        let layer = Layer {
            image: frame.image,
            matrix: Affine::IDENTITY,
            rect,
            order,
            colour: rgba(property(&raw, "m_Color")?)?,
            blend: self.material_blend(renderer, &raw)?,
            slice: None,
            clip_bottom: None,
        };
        let mask = match integer(&raw, "m_MaskInteraction", 0)? {
            0 => MaskMode::None,
            1 => MaskMode::Inside,
            2 => MaskMode::Outside,
            _ => return Err("Invalid judgement SpriteMask interaction".into()),
        };
        Ok(Some(TweenSprite {
            parent: pose.parent,
            layer,
            tween,
            mask,
        }))
    }
}
