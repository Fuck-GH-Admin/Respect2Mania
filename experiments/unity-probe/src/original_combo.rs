//! Source-space combo title and digit tweens.
use super::{
    original_effects::{layer_order, read_visual_tween, sprite_bounds, StageTransform},
    sprite_scene::{integer, SpriteCache},
    *,
};
use respect2mania::{
    original_demo::ComboPose,
    scene_render::{Blend, Bounds, Draw, Layer},
    skin_effects::Glyph,
    unity_curves::VisualTween,
};
use std::collections::BTreeMap;

const COMBO_Y: f64 = 300.0;
const POSITION_STEP: f64 = 30.0;

pub struct SourceCombo {
    root: Affine,
    duration: f64,
    speed: f64,
    title: Layer,
    heading: VisualTween,
    heading_rise: f64,
    digits: BTreeMap<char, Glyph>,
    number: VisualTween,
    digits_order: i32,
}

impl SourceCombo {
    pub fn duration(&self) -> f64 {
        self.duration / self.speed
    }

    pub(super) fn draws(&self, combo: ComboPose, options: PreviewEffects) -> Vec<Draw> {
        if options.combo == HudDisplay::Off {
            return Vec::new();
        }
        let time = combo.hit_age * self.speed;
        let mut root = self.root;
        root.0[5] = COMBO_Y + f64::from(options.combo_position) * POSITION_STEP;
        let [x, y, sx, sy, _] = self.heading.pose(time);
        let title_time = time.max((combo.visible_age * self.speed).min(self.heading_rise));
        let mut title = self.title.clone();
        title.matrix = root.compose(Affine([sx, 0.0, 0.0, sy, x, y]));
        title.colour = colour(self.heading.tint(time), self.heading.opacity(title_time));
        title.order = layer_order(title.order, options.combo);

        let number = combo.count.to_string();
        let glyphs = || number.chars().map(|digit| &self.digits[&digit]);
        let mut offset = -glyphs().map(|glyph| glyph.advance).sum::<f64>() / 2.0;
        let [x, y, sx, sy, alpha] = self.number.pose(time);
        let tint = colour(self.number.tint(time), alpha);
        let order = layer_order(self.digits_order, options.combo);
        let mut draws = vec![Draw {
            layer: title,
            mask: None,
        }];
        for glyph in glyphs() {
            let layer = Layer {
                image: glyph.image.clone(),
                matrix: root.compose(Affine([sx, 0.0, 0.0, sy, x + sx * offset, y])),
                rect: Bounds {
                    left: glyph.x,
                    right: glyph.x + glyph.width,
                    top: glyph.top,
                    bottom: glyph.top - glyph.height,
                },
                order,
                colour: tint,
                blend: Blend::Over,
                slice: None,
                clip_bottom: None,
            };
            draws.push(Draw { layer, mask: None });
            offset += glyph.advance;
        }
        draws
    }
}

fn colour([r, g, b]: [u8; 3], alpha: f64) -> [u8; 4] {
    [r, g, b, (alpha * 255.0).round_ties_even() as u8]
}

fn timing(data: &UnityObject) -> Result<(f64, f64), String> {
    let speed = number(property(data, "m_speed")?)?;
    let duration = number(property(data, "m_duration")?)?;
    if speed <= 0.0 || duration <= 0.0 || !(duration / speed).is_finite() {
        return Err("Invalid combo tween timing".into());
    }
    Ok((speed, duration))
}

fn tween(
    data: &UnityObject,
    pose: StageTransform,
    raw: &UnityObject,
) -> Result<VisualTween, String> {
    let (speed, duration) = timing(data)?;
    let serialized_colour = property(raw, "m_Color")?;
    let colour = if serialized_colour
        .as_object()
        .is_some_and(|colour| colour.contains_key("rgba"))
    {
        rgba(serialized_colour)?.map(|value| f64::from(value) / 255.0)
    } else {
        vector(serialized_colour, ["r", "g", "b", "a"])?
    };
    read_visual_tween(Some(data), pose, colour, speed, duration)
}

impl AssetStore {
    pub(super) fn combo_tweeners(
        &mut self,
        root: &GameNode,
    ) -> Result<(UnityObject, HashMap<ObjectId, UnityObject>), String> {
        for &component in &root.components {
            if self.script_name(component)?.as_deref() != Some("GroupTweener") {
                continue;
            }
            let group = self.read(component)?;
            let mut bindings = HashMap::new();
            for reference in array(property(&group, "m_subTweener")?)? {
                if let Some(id) = self.resolve_value(component.cab, reference)? {
                    let data = self.read(id)?;
                    if let Some(owner) =
                        self.resolve_value(id.cab, property(&data, "m_GameObject")?)?
                    {
                        bindings.insert(owner, data);
                    }
                }
            }
            if !bindings.is_empty() {
                return Ok((group, bindings));
            }
        }
        Err("Combo GroupTweener bindings missing".into())
    }

    pub fn extract_source_combo(&mut self, root: ObjectId) -> Result<SourceCombo, String> {
        let nodes = self.walk_gameobjects(root)?;
        let (group, bindings) = self.combo_tweeners(nodes.first().ok_or("Empty combo prefab")?)?;
        let (speed, duration) = timing(&group)?;
        let transforms = self.stage_transforms(&nodes)?;
        let root = transforms
            .get(&root)
            .ok_or("Missing combo root transform")?
            .world;
        let mut title = None;
        let mut number = None;
        let mut sprites = SpriteCache::default();

        for node in nodes.iter().skip(1) {
            let Some(data) = bindings.get(&node.id) else {
                continue;
            };
            let pose = *transforms
                .get(&node.id)
                .ok_or("Missing combo child transform")?;
            let (mut mesh, mut renderer) = (None, None);
            for &component in &node.components {
                match self.class_id(component)? {
                    212 => {
                        let raw = self.read(component)?;
                        let sprite = required(
                            self.resolve_value(component.cab, property(&raw, "m_Sprite")?)?,
                            "combo title sprite",
                        )?;
                        let (frame, units) =
                            self.source_sprite_frame(sprite, [false; 2], false, &mut sprites)?;
                        let rect = sprite_bounds(&frame, units);
                        title = Some((
                            Layer {
                                image: frame.image,
                                rect,
                                order: i32::try_from(integer(&raw, "m_SortingOrder", 0)?)
                                    .map_err(|_| "Invalid combo title order")?,
                                matrix: Affine::IDENTITY,
                                colour: [255; 4],
                                blend: Blend::Over,
                                slice: None,
                                clip_bottom: None,
                            },
                            tween(data, pose, &raw)?,
                        ));
                    }
                    102 => mesh = Some(component),
                    23 => renderer = Some(component),
                    _ => {}
                }
            }
            if let (Some(mesh), Some(renderer)) = (mesh, renderer) {
                let digits = self.bitmap_glyphs(mesh, renderer, "0123456789")?;
                if digits.len() != 10 {
                    return Err("Combo font atlas missing decimal digits".into());
                }
                let raw = self.read(renderer)?;
                let order = i32::try_from(integer(&raw, "m_SortingOrder", 0)?)
                    .map_err(|_| "Invalid combo digits order")?;
                number = Some((digits, order, tween(data, pose, &self.read(mesh)?)?));
            }
        }

        let (title, heading) = title.ok_or("Combo title binding missing")?;
        let (digits, digits_order, number) = number.ok_or("Combo digits binding missing")?;
        let heading_rise = heading
            .curves
            .get("m_colorA")
            .and_then(|keys| keys.iter().rev().max_by(|a, b| a.value.total_cmp(&b.value)))
            .map_or(0.0, |key| key.time / heading.speed);
        Ok(SourceCombo {
            root,
            duration,
            speed,
            title,
            heading,
            heading_rise,
            digits,
            number,
            digits_order,
        })
    }
}
