//! Glyphs and layout for the original score and RATE displays in a Gear prefab.
use super::{
    sprite_scene::{flag, integer},
    *,
};
use respect2mania::{
    legacy_animation::Pose,
    scene_render::{Blend, Bounds, Layer},
    skin_effects::Glyph,
};
use std::collections::{BTreeMap, hash_map::Entry};

const SCORE_CHARACTERS: &str = "0123456789.%";

enum TextValue {
    Score,
    Rate,
    Label(String),
}

pub(super) struct ScoreText {
    value: TextValue,
    glyphs: Arc<BTreeMap<char, Glyph>>,
    scale: f64,
    order: i32,
    colour: [u8; 4],
    anchor_x: f64,
    alignment: f64,
    baseline: f64,
    spacing: f64,
    pub animated_opacity: Option<f64>,
}

impl ScoreText {
    pub fn layers<'a>(
        &'a self,
        pose: Pose,
        score: &'a str,
        rate: &'a str,
    ) -> impl Iterator<Item = Layer> + 'a {
        let text = match &self.value {
            TextValue::Score => score,
            TextValue::Rate => rate,
            TextValue::Label(text) => text,
        };
        let mut colour = self.colour;
        let opacity = pose
            .style
            .text_alpha
            .or(self.animated_opacity)
            .unwrap_or(1.0)
            .clamp(0.0, 1.0);
        colour[3] = (f64::from(colour[3]) * opacity).round_ties_even() as u8;
        let glyphs = text.chars().filter_map(|ch| self.glyphs.get(&ch));
        let advance = |glyph: &Glyph| glyph.advance * self.scale + self.spacing;
        let width = glyphs.clone().map(advance).sum::<f64>() - self.spacing;
        let mut x = self.anchor_x - self.alignment * width;
        glyphs.filter_map(move |glyph| {
            let left = x + glyph.x * self.scale;
            let top = self.baseline + glyph.top * self.scale;
            x += advance(glyph);
            let bounds = Bounds {
                left,
                bottom: top - glyph.height * self.scale,
                right: left + glyph.width * self.scale,
                top,
            };
            (pose.active && colour[3] != 0 && bounds.valid()).then(|| Layer {
                image: glyph.image.clone(),
                matrix: pose.world,
                rect: bounds,
                order: self.order,
                colour,
                blend: Blend::Over,
                slice: None,
                clip_bottom: None,
            })
        })
    }
}

pub(super) struct TmpFont {
    pub point_size: f64,
    pub ascent: f64,
    pub descent: f64,
    pub glyphs: Arc<BTreeMap<char, Glyph>>,
}

impl AssetStore {
    pub(super) fn read_gear_score_text(
        &mut self,
        controller: ObjectId,
        data: &UnityObject,
    ) -> Result<HashMap<ObjectId, ScoreText>, String> {
        let mut texts = HashMap::new();
        let mut fonts = HashMap::new();
        for (name, value) in [
            ("m_scoreTextPro", TextValue::Score),
            ("m_rateGuideTextPro", TextValue::Rate),
        ] {
            let Some(ptr) = data.get(name) else { continue };
            let Some(id) = self.resolve_value(controller.cab, ptr)? else {
                continue;
            };
            let raw = self.read(id)?;
            if !flag(&raw, "m_Enabled", true)? {
                continue;
            }
            let Some(font) = self.resolve_value(id.cab, property(&raw, "m_fontAsset")?)? else {
                continue;
            };
            let owner = self.owner(id)?;
            let Some(renderer) = self.score_mesh_renderer(owner)? else {
                continue;
            };
            let renderer = self.read(renderer)?;
            if !flag(&renderer, "m_Enabled", true)? {
                continue;
            }
            let font = match fonts.entry(font) {
                Entry::Occupied(entry) => entry.into_mut(),
                Entry::Vacant(entry) => entry.insert(self.read_tmp_font(font, SCORE_CHARACTERS)?),
            };
            let transform = self.transform_of(id)?;
            let transform = self.read(transform)?;
            let font_size = number(property(&raw, "m_fontSize")?)?;
            let scale = font_size / font.point_size;
            if !scale.is_finite() || scale <= 0.0 {
                return Err("Invalid score font size".into());
            }
            let [width, height] = vector(property(&transform, "m_SizeDelta")?, ["x", "y"])?;
            let [x, y] = vector(property(&transform, "m_Pivot")?, ["x", "y"])?;
            let [margin_left, margin_top, margin_right, margin_bottom] =
                vector(property(&raw, "m_margin")?, ["x", "y", "z", "w"])?;
            let left = -width * x + margin_left;
            let right = width * (1.0 - x) - margin_right;
            let bottom = -height * y + margin_bottom;
            let top = height * (1.0 - y) - margin_top;
            let alignment = match integer(&raw, "m_HorizontalAlignment", 2)? {
                1 => 0.0,
                4 => 1.0,
                _ => 0.5,
            };
            let baseline = match integer(&raw, "m_VerticalAlignment", 512)? {
                256 => top - font.ascent * scale,
                1024 => bottom - font.descent * scale,
                _ => (top + bottom - (font.ascent + font.descent) * scale) / 2.0,
            };
            texts.insert(
                owner,
                ScoreText {
                    value,
                    glyphs: font.glyphs.clone(),
                    colour: rgba(property(&raw, "m_fontColor")?)?,
                    order: display_order(&renderer)?,
                    scale,
                    anchor_x: left + (right - left) * alignment,
                    alignment,
                    baseline,
                    spacing: number(property(&raw, "m_characterSpacing")?)? * font_size * 0.01,
                    animated_opacity: self.score_opacity(owner)?,
                },
            );
        }
        if let Some(guide) = data.get("m_rateGuide") {
            if let Some(guide) = self.resolve_value(controller.cab, guide)? {
                self.read_rate_labels(guide, &mut texts)?;
            }
        }
        Ok(texts)
    }

    fn read_rate_labels(
        &mut self,
        guide: ObjectId,
        texts: &mut HashMap<ObjectId, ScoreText>,
    ) -> Result<(), String> {
        for node in self.walk_gameobjects(guide)? {
            for mesh in node.components {
                if self.class_id(mesh)? != 102 {
                    continue;
                }
                let raw = self.read(mesh)?;
                let label = string(property(&raw, "m_Text")?, "Rate label")?;
                if !label.trim().eq_ignore_ascii_case("rate")
                    || self
                        .resolve_value(mesh.cab, property(&raw, "m_Font")?)?
                        .is_none()
                {
                    continue;
                }
                let Some(renderer) = self.score_mesh_renderer(node.id)? else {
                    continue;
                };
                let glyphs = self.bitmap_glyphs(mesh, renderer, label)?;
                let renderer = self.read(renderer)?;
                texts.insert(
                    node.id,
                    ScoreText {
                        value: TextValue::Label(label.to_owned()),
                        glyphs: Arc::new(glyphs),
                        scale: 1.0,
                        order: display_order(&renderer)?,
                        colour: rgba(property(&raw, "m_Color")?)?,
                        anchor_x: 0.0,
                        alignment: (integer(&raw, "m_Anchor", 0)? % 3) as f64 * 0.5,
                        baseline: 0.0,
                        spacing: 0.0,
                        animated_opacity: self.score_opacity(node.id)?,
                    },
                );
            }
        }
        Ok(())
    }

    fn score_mesh_renderer(&mut self, owner: ObjectId) -> Result<Option<ObjectId>, String> {
        for component in self.components_of(owner)? {
            if self.class_id(component)? == 23 {
                return Ok(Some(component));
            }
        }
        Ok(None)
    }

    fn score_opacity(&mut self, owner: ObjectId) -> Result<Option<f64>, String> {
        for component in self.components_of(owner)? {
            if self.script_name(component)?.as_deref() == Some("csx") {
                let data = self.read(component)?;
                if flag(&data, "m_Enabled", true)? {
                    return number(property(&data, "alpha")?).map(Some);
                }
            }
        }
        Ok(None)
    }

    pub(super) fn read_tmp_font(
        &mut self,
        font: ObjectId,
        characters: &str,
    ) -> Result<TmpFont, String> {
        let data = self.read(font)?;
        let face = property(&data, "m_FaceInfo")?;
        let point_size = number(field(face, "m_PointSize")?)?;
        let ascent = number(field(face, "m_AscentLine")?)?;
        let descent = number(field(face, "m_DescentLine")?)?;
        let mut rects = HashMap::new();
        for glyph in array(property(&data, "m_GlyphTable")?)? {
            rects.insert(get_int(glyph, "m_Index")?, glyph);
        }
        let pages = array(property(&data, "m_AtlasTextures")?)?;
        let mut atlases = HashMap::new();
        let mut glyphs = BTreeMap::new();
        for entry in array(property(&data, "m_CharacterTable")?)? {
            let Some(ch) = u32::try_from(get_int(entry, "m_Unicode")?)
                .ok()
                .and_then(char::from_u32)
                .filter(|ch| characters.contains(*ch))
            else {
                continue;
            };
            let raw = rects
                .get(&get_int(entry, "m_GlyphIndex")?)
                .ok_or("Missing scoreboard glyph")?;
            let region = field(raw, "m_GlyphRect")?;
            let coord = |key| {
                u32::try_from(get_int(region, key)?)
                    .map_err(|_| "Invalid scoreboard glyph region".to_owned())
            };
            let (width, height) = (coord("m_Width")?, coord("m_Height")?);
            if width == 0 || height == 0 {
                continue;
            }
            let index = usize::try_from(get_int(raw, "m_AtlasIndex")?)
                .map_err(|_| "Invalid scoreboard atlas index")?;
            let atlas = match atlases.entry(index) {
                Entry::Occupied(entry) => entry.into_mut(),
                Entry::Vacant(entry) => {
                    let pointer = pages.get(index).ok_or("Missing scoreboard atlas page")?;
                    let texture = required(
                        self.resolve_value(font.cab, pointer)?,
                        "Scoreboard atlas page",
                    )?;
                    entry.insert(self.decode_texture(texture)?)
                }
            };
            let image = sprite::crop_bottom_rect(
                atlas,
                BottomRect {
                    x: coord("m_X")?,
                    y: coord("m_Y")?,
                    width,
                    height,
                },
            )
            .map_err(|error| error.to_string())?;
            let metrics = field(raw, "m_Metrics")?;
            let measure = |key| number(field(metrics, key)?);
            glyphs.insert(
                ch,
                Glyph {
                    image: Arc::new(image),
                    x: measure("m_HorizontalBearingX")?,
                    top: measure("m_HorizontalBearingY")?,
                    width: measure("m_Width")?,
                    height: measure("m_Height")?,
                    advance: measure("m_HorizontalAdvance")?,
                },
            );
        }
        Ok(TmpFont {
            point_size,
            ascent,
            descent,
            glyphs: Arc::new(glyphs),
        })
    }
}

fn display_order(renderer: &UnityObject) -> Result<i32, String> {
    i32::try_from(integer(renderer, "m_SortingOrder", 0)?)
        .map_err(|_| "Invalid Gear text sorting order".into())
}
