//! Original FAST/SLOW indicator drawn in DJMAX stage coordinates.
use super::{
    original_effects::{HudDisplay, StageTransform, layer_order, read_visual_tween},
    original_score::TmpFont,
    sprite_scene::SpriteCache,
    *,
};
use respect2mania::{
    gear::Affine,
    original_demo::TimingInput,
    scene_render::{Blend, Bounds, Layer},
    unity_curves::VisualTween,
};
use std::collections::hash_map::Entry;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TimingStyle {
    #[default]
    Both,
    Indicator,
    Text,
    Off,
    BothBack,
    IndicatorBack,
    TextBack,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TimingPreset {
    #[default]
    Normal,
    Hard,
    Max,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TimingSettings {
    pub style: TimingStyle,
    pub preset: TimingPreset,
    pub position: i8,
}

#[derive(Clone, Copy)]
struct TimingTier {
    width: f64,
    count: u8,
    better_grade: i32,
    better_count: u32,
    worse_count: u32,
}

impl TimingTier {
    fn dimensions(self) -> [f64; 2] {
        [self.width, self.width / f64::from(self.count)]
    }
}

pub struct SourceTimingHud {
    tiers: [Vec<TimingTier>; 3],
    transition: f64,
    maximum_marks: usize,
    center: Layer,
    area: Layer,
    arrows: [Layer; 2],
    ticks: Vec<TimingTick>,
    marks: [TimingPulse; 2],
    fast_slow: [TimingPulse; 2],
    colours: [[u8; 3]; 7],
}

struct TimingTick {
    index: i8,
    plain: Layer,
    labelled: Layer,
    text: Layer,
}

struct TimingPulse {
    layer: Layer,
    tween: VisualTween,
    duration: f64,
}

impl TimingPulse {
    fn at(&self, age: f64, x: f64, y: f64, tint: Option<[u8; 3]>) -> Option<Layer> {
        if !(0.0..self.duration).contains(&age) {
            return None;
        }
        let [px, py, sx, sy, alpha] = self.tween.pose(age / self.duration);
        let mut layer = self.layer.clone();
        layer.matrix = Affine([sx, 0.0, 0.0, sy, px + x, py + y]);
        let [r, g, b] = tint.unwrap_or([layer.colour[0], layer.colour[1], layer.colour[2]]);
        layer.colour = [r, g, b, (255.0 * alpha).round_ties_even() as u8];
        Some(layer)
    }
}

impl SourceTimingHud {
    pub fn layers(
        &self,
        samples: &[TimingInput],
        time: f64,
        settings: TimingSettings,
    ) -> Vec<Layer> {
        use TimingStyle::*;
        if settings.style == Off {
            return Vec::new();
        }
        let y = 80.0 + f64::from(settings.position) * 40.0;
        let tiers = &self.tiers[settings.preset as usize];
        let mut layers = Vec::new();
        let samples = &samples[..samples.partition_point(|event| event.when <= time)];

        if matches!(settings.style, Indicator | IndicatorBack | Both | BothBack) {
            let (tier, [width, spacing]) = timing_scale(tiers, samples, time, self.transition);
            layers.push(translate(self.center.clone(), 0.0, y));
            let mut area = self.area.clone();
            area.rect.left = -spacing;
            area.rect.right = spacing;
            layers.push(translate(area, 0.0, y));
            for (arrow, sign) in self.arrows.iter().zip([-1.0, 1.0]) {
                layers.push(translate(arrow.clone(), sign * (width - 160.0), y));
            }
            for tick in self
                .ticks
                .iter()
                .filter(|tick| tick.index.unsigned_abs() <= tiers[tier].count)
            {
                let labelled = tiers
                    .iter()
                    .any(|tier| tier.count == tick.index.unsigned_abs());
                let dx = spacing * f64::from(tick.index) - tick.plain.matrix.0[4];
                layers.push(translate(
                    if labelled {
                        tick.labelled.clone()
                    } else {
                        tick.plain.clone()
                    },
                    dx,
                    y,
                ));
                if labelled {
                    layers.push(translate(tick.text.clone(), dx, y));
                }
            }
            let recent = samples
                .iter()
                .rev()
                .filter(|hit| hit.offset.is_some())
                .take(self.maximum_marks)
                .collect::<Vec<_>>();
            for hit in recent.into_iter().rev() {
                let perfect = hit.grade == 100;
                let distance = (100_u8.saturating_sub(hit.grade) / 10) as usize;
                let shade = if hit.grade > 10 { distance.min(5) } else { 6 };
                let tint = (!perfect).then_some(self.colours[shade]);
                let x = (hit.offset.unwrap_or_default() * spacing).clamp(-width, width);
                layers.extend(self.marks[usize::from(!perfect)].at(time - hit.when, x, y, tint));
            }
        }

        if matches!(settings.style, Text | TextBack | Both | BothBack) {
            let text_y = y + if matches!(settings.style, Text | TextBack) {
                26.0
            } else {
                0.0
            };
            for (animation, sign) in self.fast_slow.iter().zip([-1.0, 1.0]) {
                let hit = samples.iter().rev().find(|hit| {
                    hit.grade < 100 && hit.offset.is_some_and(|offset| offset * sign > 0.0)
                });
                if let Some(hit) = hit {
                    layers.extend(animation.at(time - hit.when, 0.0, text_y, None));
                }
            }
        }

        if matches!(settings.style, BothBack | IndicatorBack | TextBack) {
            for layer in &mut layers {
                layer.order = layer_order(layer.order, HudDisplay::Back);
            }
        }
        layers
    }

    pub fn duration(&self) -> f64 {
        self.marks
            .iter()
            .chain(&self.fast_slow)
            .map(|pulse| pulse.duration)
            .fold(0.0, f64::max)
    }
}

fn timing_scale(
    tiers: &[TimingTier],
    samples: &[TimingInput],
    time: f64,
    duration: f64,
) -> (usize, [f64; 2]) {
    let (mut index, mut better, mut worse) = (0, 0, 0);
    let mut prior = tiers[0].dimensions();
    let mut changed = -duration;
    let blend = |old: [f64; 2], new: [f64; 2], at: f64, change: f64| {
        let phase = ((at - change) / duration).clamp(0.0, 1.0);
        std::array::from_fn(|i| old[i] + (new[i] - old[i]) * phase)
    };
    for event in samples {
        let tier = tiers[index];
        let minimum = 100_u8.saturating_sub(tier.count.saturating_mul(10)).max(1);
        better = if tier.better_count != 0 && i32::from(event.grade) >= tier.better_grade {
            better + 1
        } else {
            0
        };
        worse = if tier.worse_count != 0 && event.grade <= minimum {
            worse + 1
        } else {
            0
        };
        let next = if tier.better_count != 0 && better >= tier.better_count {
            (index + 1 < tiers.len()).then_some(index + 1)
        } else if tier.worse_count != 0 && worse >= tier.worse_count {
            index.checked_sub(1)
        } else {
            None
        };
        if let Some(next) = next {
            prior = blend(prior, tier.dimensions(), event.when, changed);
            index = next;
            changed = event.when;
            (better, worse) = (0, 0);
        }
    }
    (
        index,
        blend(prior, tiers[index].dimensions(), time, changed),
    )
}

fn translate(mut layer: Layer, x: f64, y: f64) -> Layer {
    layer.matrix.0[4] += x;
    layer.matrix.0[5] += y;
    layer
}

impl AssetStore {
    pub fn load_source_timing(&mut self, aa: &Path) -> Result<Option<SourceTimingHud>, String> {
        let sources =
            respect2mania::catalog::read_skin_sources(aa).map_err(|error| error.to_string())?;
        let Some(asset) = sources
            .iter()
            .find(|asset| asset.address == "Prefabs/Gear/RateMeter/RateIndicator")
        else {
            return Ok(None);
        };
        let root = self.load_prefab(aa, asset)?;
        self.read_timing_hud(root).map(Some)
    }

    fn read_timing_hud(&mut self, root: ObjectId) -> Result<SourceTimingHud, String> {
        let nodes = self.walk_gameobjects(root)?;
        let controller = self.timing_script(&nodes[0], "GearRateIndicatorController")?;
        let data = self.read(controller)?;
        let duration = number(property(&data, "sacleChageDuration")?)?;
        let maximum_marks = property(&data, "m_markPoolSize")?
            .as_i64()
            .ok_or("Invalid timing mark pool")?;
        if !(0.0 < duration && duration <= 5.0) || !(1..=64).contains(&maximum_marks) {
            return Err("Unsupported original timing transition or mark pool".into());
        }
        let tiers = [
            read_tiers(&data, "m_scaleLevelUpInfos")?,
            read_tiers(&data, "m_hardJudgScaleLevelUpInfos")?,
            read_tiers(&data, "m_maxJudgScaleLevelUpInfos")?,
        ];
        let colours = array(property(&data, "m_guideColor")?)?
            .iter()
            .map(|row| {
                vector(row, ["r", "g", "b"]).map(|rgb| {
                    rgb.map(|channel| (255.0 * channel.clamp(0.0, 1.0)).round_ties_even() as u8)
                })
            })
            .collect::<Result<Vec<_>, _>>()?
            .try_into()
            .map_err(|_| "Missing original timing colours")?;
        let mut sprites = SpriteCache::new();
        let mut fonts = HashMap::new();
        let transforms = self.stage_transforms(&nodes)?;
        let mut ticks = Vec::new();
        for (index, grade) in ["90", "80", "70", "60", "50", "40", "30", "20", "10", "01"]
            .into_iter()
            .enumerate()
        {
            for (side, sign) in [("L", -1), ("R", 1)] {
                let name = format!("Line {grade}{side}");
                let plain = self.timing_sprite(
                    timing_node(&nodes, &["Meter", "ScaleLines", &name, "Line"])?,
                    &mut sprites,
                )?;
                let path = ["Meter", "ScaleLines", &name, "LineWithLabel"];
                let labelled = self.timing_sprite(timing_node(&nodes, &path)?, &mut sprites)?;
                let text = self.timing_label(
                    timing_node(&nodes, &[&path[..], &["RateNumPro"]].concat())?,
                    &labelled,
                    &mut fonts,
                )?;
                ticks.push(TimingTick {
                    index: (index as i8 + 1) * sign,
                    plain,
                    labelled,
                    text,
                });
            }
        }
        let center =
            self.timing_sprite(timing_node(&nodes, &["Meter", "LineCenter"])?, &mut sprites)?;
        let area = self.timing_sprite(
            timing_node(&nodes, &["Meter", "ScaleLines", "Area100"])?,
            &mut sprites,
        )?;
        let left =
            self.timing_sprite(timing_node(&nodes, &["Meter", "ArrowLeft"])?, &mut sprites)?;
        let right =
            self.timing_sprite(timing_node(&nodes, &["Meter", "ArrowRight"])?, &mut sprites)?;
        let mut pulse =
            |path| self.timing_pulse(timing_node(&nodes, path)?, &transforms, &mut sprites);
        let marks = [
            pulse(&["Meter", "Pool", "GuideMark", "Max"][..])?,
            pulse(&["Meter", "Pool", "GuideMark", "Normal"][..])?,
        ];
        let fast_slow = [pulse(&["FS", "Fast"][..])?, pulse(&["FS", "Slow"][..])?];
        Ok(SourceTimingHud {
            tiers,
            transition: duration,
            maximum_marks: maximum_marks as usize,
            center,
            area,
            arrows: [left, right],
            ticks,
            marks,
            fast_slow,
            colours,
        })
    }

    fn timing_sprite(&mut self, node: &GameNode, cache: &mut SpriteCache) -> Result<Layer, String> {
        let renderer = self.timing_component(node, 212)?;
        let object = self.read(renderer)?;
        let transform = self.transform_of(renderer)?;
        let matrix = self.world_matrix(transform)?;
        self.source_sprite(renderer, &object, matrix, None, cache)?
            .map(|sprite| sprite.base)
            .ok_or_else(|| format!("Missing timing sprite {}", node.path.join("/")))
    }

    fn timing_pulse(
        &mut self,
        node: &GameNode,
        transforms: &HashMap<ObjectId, StageTransform>,
        cache: &mut SpriteCache,
    ) -> Result<TimingPulse, String> {
        let layer = self.timing_sprite(node, cache)?;
        let pointer = self.timing_script(node, "cvy")?;
        let data = self.read(pointer)?;
        let duration =
            number(property(&data, "m_duration")?)? / number(property(&data, "m_speed")?)?;
        if !(0.0 < duration && duration <= 10.0) {
            return Err("Invalid original timing pulse duration".into());
        }
        let transform = *transforms
            .get(&node.id)
            .ok_or("Missing original timing pulse transform")?;
        let colour = layer.colour.map(|value| f64::from(value) / 255.0);
        let mut tween = read_visual_tween(Some(&data), transform, colour, 1.0, 1.0)?;
        tween.position = [layer.matrix.0[4], layer.matrix.0[5]];
        Ok(TimingPulse {
            layer,
            tween,
            duration,
        })
    }

    fn timing_label(
        &mut self,
        node: &GameNode,
        line: &Layer,
        fonts: &mut HashMap<ObjectId, TmpFont>,
    ) -> Result<Layer, String> {
        let component = self.timing_script(node, "TextMeshPro")?;
        let text = self.read(component)?;
        let font = required(
            self.resolve_value(component.cab, property(&text, "m_fontAsset")?)?,
            "Timing font",
        )?;
        let font = match fonts.entry(font) {
            Entry::Occupied(entry) => entry.into_mut(),
            Entry::Vacant(entry) => entry.insert(self.read_tmp_font(font, "0123456789%")?),
        };
        let phrase = string(property(&text, "m_text")?, "Timing tick label")?;
        let glyphs = phrase
            .chars()
            .map(|ty| font.glyphs.get(&ty).ok_or("Missing timing tick glyph"))
            .collect::<Result<Vec<_>, _>>()?;
        let width = glyphs.iter().map(|glyph| glyph.advance).sum::<f64>();
        let height = font.ascent - font.descent;
        if !(0.0 < width && width <= 2048.0 && 0.0 < height && height <= 2048.0) {
            return Err("Invalid timing label dimensions".into());
        }
        let mut image = RgbaImage::new(width.ceil() as u32, height.ceil() as u32);
        let mut x = 0.0;
        for glyph in glyphs {
            let art = RgbaImage::from_fn(glyph.image.width(), glyph.image.height(), |x, y| {
                let coverage =
                    (4 * (i32::from(glyph.image.get_pixel(x, y)[3]) - 96)).clamp(0, 255) as u8;
                image::Rgba([255, 255, 255, coverage])
            });
            imageops::overlay(
                &mut image,
                &art,
                (x + glyph.x).round_ties_even() as i64,
                (font.ascent - glyph.top).round_ties_even() as i64,
            );
            x += glyph.advance;
        }
        let size = number(property(&text, "m_fontSize")?)? / font.point_size;
        let rect = self.timing_component(node, 224)?;
        let transform = self.read(rect)?;
        let [_, y] = vector(property(&transform, "m_AnchoredPosition")?, ["x", "y"])?;
        let (width, height) = (width * size / 2.0, height * size / 2.0);
        let matrix = Affine([1.0, 0.0, 0.0, 1.0, line.matrix.0[4], y]);
        Ok(Layer {
            image: Arc::new(image),
            matrix,
            rect: Bounds {
                left: -width,
                right: width,
                bottom: -height,
                top: height,
            },
            order: line.order,
            colour: rgba(property(&text, "m_fontColor")?)?,
            blend: Blend::Over,
            slice: None,
            clip_bottom: None,
        })
    }

    fn timing_component(&mut self, node: &GameNode, class: i32) -> Result<ObjectId, String> {
        for &id in &node.components {
            if self.class_id(id)? == class {
                return Ok(id);
            }
        }
        Err(format!(
            "Missing timing component {class} in {}",
            node.path.join("/")
        ))
    }

    fn timing_script(&mut self, node: &GameNode, name: &str) -> Result<ObjectId, String> {
        for &id in &node.components {
            if self.script_name(id)?.as_deref() == Some(name) {
                return Ok(id);
            }
        }
        Err(format!(
            "Missing timing script {name} in {}",
            node.path.join("/")
        ))
    }
}

fn timing_node<'a>(nodes: &'a [GameNode], path: &[&str]) -> Result<&'a GameNode, String> {
    nodes
        .iter()
        .find(|node| {
            node.path
                .iter()
                .skip(1)
                .map(String::as_str)
                .eq(path.iter().copied())
        })
        .ok_or_else(|| format!("Missing timing object {}", path.join("/")))
}

fn read_tiers(data: &UnityObject, key: &str) -> Result<Vec<TimingTier>, String> {
    let mut tiers = Vec::new();
    for item in array(property(data, key)?)? {
        let width = number(field(item, "m_width")?)?;
        let count = number(field(item, "m_scaleCount")?)?.round_ties_even();
        let better_grade = i32::try_from(get_int(item, "m_levelUpJudgement")?)
            .map_err(|_| "Invalid timing threshold")?;
        if width <= 0.0 || !(1.0..=10.0).contains(&count) || !(-100..=100).contains(&better_grade) {
            return Err("Invalid original timing tier".into());
        }
        let count = count as u8;
        let count_field = |name| {
            u32::try_from(get_int(item, name)?)
                .map_err(|_| "Invalid timing threshold count".to_owned())
        };
        tiers.push(TimingTier {
            width,
            count,
            better_grade: 100 - 10 * better_grade,
            better_count: count_field("m_levelUpCount")?,
            worse_count: count_field("m_levelDownCount")?,
        });
    }
    if tiers.is_empty() {
        return Err("Empty original timing profile".into());
    }
    Ok(tiers)
}
