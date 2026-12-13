//! Shared DJMAX Fever artwork and its source rendering timebase.
use super::{
    original_effects::{
        HitAnimation, HudDisplay, PreviewEffects, StageTransform, layer_order, read_visual_tween,
    },
    sprite_scene::{SpriteCache, flag, integer},
    *,
};
use respect2mania::{
    decoration::FrameArt,
    original_demo::FeverState,
    scene_render::{Bounds, Draw, Layer},
    unity_curves::VisualTween,
};

const FEVER_SCROLL_SPEEDS: [f64; 4] = [1.0, 1.3, 1.6, 1.9];
const FEVER_POSITION_STEP: f64 = 40.0;

// Health uses the first three event slots in Gear's legacy animation scene.
pub(super) const FEVER_START_EVENT: usize = 3;
pub(super) const FEVER_STOP_EVENT: usize = 4;
pub(super) const FEVER_LEVEL_OFFSET: usize = 5;
pub(super) const GEAR_EVENT_COUNT: usize = FEVER_LEVEL_OFFSET + 7;

pub(super) fn gear_event_ages(time: f64, fever: FeverState) -> [Option<f64>; GEAR_EVENT_COUNT] {
    let mut ages = [None; GEAR_EVENT_COUNT];
    let event = if fever.level != 0 {
        FEVER_START_EVENT
    } else {
        FEVER_STOP_EVENT
    };
    ages[event] = fever.gear_transition_at.map(|when| (time - when).max(0.0));
    if (1..=6).contains(&fever.level) {
        ages[FEVER_LEVEL_OFFSET + usize::from(fever.level)] =
            fever.transition_at.map(|when| (time - when).max(0.0));
    }
    ages
}

struct FeverPart {
    layer: Layer,
    palette: Vec<FrameArt>,
    parent: Affine,
    tween: VisualTween,
    seconds: f64,
    looping: bool,
}

impl FeverPart {
    fn layer(&self, elapsed: f64, colour: usize, fraction: f64) -> Option<Layer> {
        if fraction <= 0.0 {
            return None;
        }
        let phase = if self.seconds > 0.0 {
            elapsed / self.seconds
        } else {
            0.0
        };
        let phase = if self.looping {
            phase.rem_euclid(1.0)
        } else {
            phase
        };
        let [x, y, sx, sy, alpha] = self.tween.pose(phase);
        if alpha < 1.0 / 255.0 || sx <= 0.0 || sy <= 0.0 {
            return None;
        }
        let mut layer = self.layer.clone();
        layer.matrix = self
            .parent
            .compose(Affine([sx * fraction, 0.0, 0.0, sy, x, y]));
        layer.colour[3] = (alpha * 255.0).round_ties_even() as u8;
        if let Some(palette) = self.palette.get(colour) {
            layer.rect = rect(palette, layer.rect.width(), layer.rect.height());
            layer.image = palette.image.clone();
        }
        Some(layer)
    }
}

pub struct SourceFever {
    backing: FeverPart,
    fill: FeverPart,
    hits: Vec<FeverPart>,
    ambient: Vec<FeverPart>,
    smoke: [HitAnimation; 2],
    fire: [HitAnimation; 2],
    energy: HitAnimation,
    pulse_seconds: f64,
}

impl SourceFever {
    pub(super) fn draws(&self, time: f64, state: FeverState, options: PreviewEffects) -> Vec<Draw> {
        let mut draws = Vec::new();
        let tier = usize::from(state.level.min(5));
        let age = state
            .transition_at
            .map_or(0.0, |when| (time - when).max(0.0));
        if options.fever != HudDisplay::Off {
            let mut gauge = |layer: Option<Layer>| {
                if let Some(mut layer) = layer {
                    layer.order = layer_order(layer.order, options.fever);
                    layer.matrix.0[5] += f64::from(options.fever_position) * FEVER_POSITION_STEP;
                    draws.push(Draw { layer, mask: None });
                }
            };
            gauge(self.backing.layer(0.0, 0, 1.0));
            gauge(self.fill.layer(0.0, tier.saturating_sub(1), state.progress));
            if tier > 0 && age < self.pulse_seconds {
                for part in &self.hits {
                    let colour = if part.palette.len() == 5 {
                        tier - 1
                    } else {
                        tier.saturating_sub(2)
                    };
                    gauge(part.layer(age, colour, 1.0));
                }
            }
        }
        if tier == 0 {
            return draws;
        }
        let colour = tier.saturating_sub(2);
        let ambient = self
            .ambient
            .iter()
            .filter_map(|part| part.layer(age * FEVER_SCROLL_SPEEDS[colour], colour, 1.0));
        let fire = (tier >= 4).then_some(&self.fire).into_iter().flatten();
        let energy = (tier == 5 && options.fever != HudDisplay::Off).then_some(&self.energy);
        let burst = self
            .smoke
            .iter()
            .chain(fire)
            .chain(energy)
            .filter_map(|animation| animation.layer(age));
        draws.extend(ambient.chain(burst).map(|layer| Draw { layer, mask: None }));
        draws
    }
}

fn rect(art: &FrameArt, width: f64, height: f64) -> Bounds {
    let [x, y] = art.pivot;
    Bounds {
        left: -x * width,
        right: (1.0 - x) * width,
        bottom: -y * height,
        top: (1.0 - y) * height,
    }
}

fn tile_height(mut art: FrameArt, pixels: f64) -> Result<FrameArt, String> {
    let height = pixels.ceil();
    let tile = &art.image;
    if height <= f64::from(tile.height()) {
        return Ok(art);
    }
    if height > 8192.0 || height * f64::from(tile.width()) > 16_777_216.0 {
        return Err("Fever tiled sprite exceeds image budget".into());
    }
    let height = height as u32;
    let cycle = tile.height();
    let phase = cycle - (height % cycle) / 2;
    art.image = Arc::new(RgbaImage::from_fn(tile.width(), height, |x, y| {
        *tile.get_pixel(x, (y + phase) % cycle)
    }));
    Ok(art)
}

impl AssetStore {
    pub fn load_source_fever(&mut self, aa: &Path) -> Result<Option<SourceFever>, String> {
        let catalogue =
            respect2mania::catalog::read_skin_sources(aa).map_err(|error| error.to_string())?;
        let Some(asset) = catalogue
            .iter()
            .find(|asset| asset.address == "Gears/GearFeverEffect")
        else {
            return Ok(None);
        };
        let root = self.load_prefab(aa, asset)?;
        self.extract_source_fever(root).map(Some)
    }

    fn extract_source_fever(&mut self, root: ObjectId) -> Result<SourceFever, String> {
        let nodes = self.walk_gameobjects(root)?;
        let poses = self.stage_transforms(&nodes)?;
        let (mut effect, mut gauge, mut backing) = (None, None, None);
        for node in &nodes {
            for &id in &node.components {
                match self.script_name(id)?.as_deref() {
                    Some("SteamGearFeverEffectController") => effect = Some(id),
                    Some("SteamGearFeverGaugeController") => gauge = Some(id),
                    _ => {}
                }
                if node
                    .path
                    .iter()
                    .rev()
                    .take(2)
                    .map(String::as_str)
                    .eq(["BG", "Fever"])
                    && self.class_id(id)? == 212
                {
                    backing = Some(id);
                }
            }
        }
        let effect = required(effect, "Fever effect controller")?;
        let gauge = required(gauge, "Fever gauge controller")?;
        let effect_data = self.read(effect)?;
        let gauge_data = self.read(gauge)?;
        let mut cache = SpriteCache::new();
        let mut palettes = HashMap::new();
        for (owner, data, fields) in [
            (
                gauge,
                &gauge_data,
                &[
                    ("m_hitNumSprite", "m_numSprites"),
                    ("m_hitRingOuterSprite", "m_ringSprites"),
                    ("m_hitRingInnerSprite", "m_ringSprites"),
                    ("m_hitBar", "m_barSprites"),
                    ("m_normalBar", "m_barSprites"),
                ][..],
            ),
            (
                effect,
                &effect_data,
                &[
                    ("m_gearBgSprite", "m_gearBgFeverSprites"),
                    ("m_gearLeftSideSprite", "m_gearSideFeverSprites"),
                    ("m_gearRightSideSprite", "m_gearSideFeverSprites"),
                ][..],
            ),
        ] {
            for &(renderer, palette) in fields {
                let Some(id) = self.resolve_value(owner.cab, property(data, renderer)?)? else {
                    continue;
                };
                let mut sprites = Vec::new();
                for value in array(property(data, palette)?)? {
                    sprites.push(required(
                        self.resolve_value(owner.cab, value)?,
                        "Fever palette sprite",
                    )?);
                }
                palettes.insert(id, sprites);
            }
        }
        let mut binding = |owner: ObjectId, data: &UnityObject, field: &str| {
            let mut parts = Vec::new();
            for value in array(property(data, field)?)? {
                let id = required(self.resolve_value(owner.cab, value)?, "Fever tweener")?;
                let tween = self.read(id)?;
                let renderer = required(
                    self.resolve_value(id.cab, property(&tween, "m_cachedTarget")?)?,
                    "Fever tween target",
                )?;
                let palette = palettes.get(&renderer).map_or(&[][..], Vec::as_slice);
                parts.push(self.fever_part(renderer, Some(&tween), palette, &poses, &mut cache)?);
            }
            Ok::<_, String>(parts)
        };
        let hits = binding(gauge, &gauge_data, "m_hitTweens")?;
        let ambient = binding(effect, &effect_data, "m_gearTweens")?;
        let fill = required(
            self.resolve_value(gauge.cab, property(&gauge_data, "m_normalBar")?)?,
            "Fever fill",
        )?;
        let fill_palette = palettes.get(&fill).ok_or("Missing Fever fill palette")?;
        let fill = self.fever_part(fill, None, fill_palette, &poses, &mut cache)?;
        let backing = self.fever_part(
            required(backing, "Fever backing sprite")?,
            None,
            &[],
            &poses,
            &mut cache,
        )?;
        let mut animation = |field: &str| {
            let id = required(
                self.resolve_value(effect.cab, property(&effect_data, field)?)?,
                field,
            )?;
            self.source_hit_animation(id, &poses, &mut cache)
        };
        let smoke = [
            animation("m_smokeLeftAnim")?,
            animation("m_smokeRightAnim")?,
        ];
        let fire = [animation("m_fireLeftAnim")?, animation("m_fireRightAnim")?];
        let energy = animation("m_energyAnim")?;
        let pulse_seconds = hits.iter().map(|part| part.seconds).fold(0.0, f64::max);
        Ok(SourceFever {
            backing,
            fill,
            hits,
            ambient,
            smoke,
            fire,
            energy,
            pulse_seconds,
        })
    }

    fn fever_part(
        &mut self,
        renderer: ObjectId,
        data: Option<&UnityObject>,
        palette: &[ObjectId],
        poses: &HashMap<ObjectId, StageTransform>,
        cache: &mut SpriteCache,
    ) -> Result<FeverPart, String> {
        let raw = self.read(renderer)?;
        let sprite = required(
            self.resolve_value(renderer.cab, property(&raw, "m_Sprite")?)?,
            "Fever sprite",
        )?;
        let flip = [flag(&raw, "m_FlipX", false)?, flag(&raw, "m_FlipY", false)?];
        let (art, units) = self.source_sprite_frame(sprite, flip, false, cache)?;
        let draw_mode = integer(&raw, "m_DrawMode", 0)?;
        let [width, height] = if draw_mode != 0 {
            vector(property(&raw, "m_Size")?, ["x", "y"])?
        } else {
            [
                f64::from(art.image.width()) / units,
                f64::from(art.image.height()) / units,
            ]
        };
        let prepare = |art, units| {
            if draw_mode == 2 {
                tile_height(art, height * units)
            } else {
                Ok(art)
            }
        };
        let art = prepare(art, units)?;
        let mut variants = Vec::new();
        for &id in palette {
            let (art, units) = self.source_sprite_frame(id, flip, false, cache)?;
            variants.push(prepare(art, units)?);
        }
        let pose = *poses
            .get(&self.owner(renderer)?)
            .ok_or("Fever sprite outside prefab")?;
        let colour = vector(property(&raw, "m_Color")?, ["r", "g", "b", "a"])?;
        let tween = read_visual_tween(data, pose, colour, 1.0, 1.0)?;
        let (seconds, looping) = if let Some(data) = data {
            let speed = number(property(data, "m_speed")?)?;
            let duration = number(property(data, "m_duration")?)?;
            if speed <= 0.0 || duration < 0.0 {
                return Err("Invalid Fever tween timing".into());
            }
            (duration / speed, flag(data, "m_isLooping", false)?)
        } else {
            (0.0, false)
        };
        let layer = Layer {
            rect: rect(&art, width, height),
            image: art.image,
            matrix: Affine::IDENTITY,
            order: i32::try_from(integer(&raw, "m_SortingOrder", 0)?)
                .map_err(|_| "Invalid Fever sorting order")?,
            colour: rgba(property(&raw, "m_Color")?)?,
            blend: self.material_blend(renderer, &raw)?,
            slice: None,
            clip_bottom: None,
        };
        Ok(FeverPart {
            layer,
            palette: variants,
            parent: pose.parent,
            tween,
            seconds,
            looping,
        })
    }
}
