//! SpriteRenderer and SpriteAnimator bindings shared by source-scene assets.
use super::*;
use respect2mania::{
    decoration::{AnimatedLayer, BeatOpacity, FrameArt, MaskMode, Timing},
    scene_render::{Blend, Bounds, Layer, Slice},
};

pub(super) fn flag(object: &UnityObject, field: &str, fallback: bool) -> Result<bool, String> {
    object
        .get(field)
        .map(boolean)
        .transpose()
        .map(|value| value.unwrap_or(fallback))
}

pub(super) fn integer(object: &UnityObject, field: &str, fallback: i64) -> Result<i64, String> {
    object
        .get(field)
        .map(|value| {
            value
                .as_i64()
                .ok_or_else(|| format!("Invalid integer {field}"))
        })
        .transpose()
        .map(|value| value.unwrap_or(fallback))
}

pub(super) type SpriteCache = HashMap<(ObjectId, [bool; 2], bool), (FrameArt, f64)>;

pub(super) struct SpriteAnimation {
    pointers: Vec<Option<ObjectId>>,
    timing: Timing,
}

pub(super) struct SourceSprite {
    pub id: ObjectId,
    pub flip: [bool; 2],
    pub draw_mode: i64,
    pub mask: MaskMode,
    pub base: Layer,
    frame: FrameArt,
}

impl AssetStore {
    pub(super) fn source_sprite(
        &mut self,
        renderer: ObjectId,
        object: &UnityObject,
        matrix: Affine,
        tail_minimum: Option<f64>,
        cache: &mut SpriteCache,
    ) -> Result<Option<SourceSprite>, String> {
        self.source_sprite_with_override(renderer, object, matrix, tail_minimum, cache, None)
    }

    pub(super) fn source_sprite_with_override(
        &mut self,
        renderer: ObjectId,
        object: &UnityObject,
        matrix: Affine,
        tail_minimum: Option<f64>,
        cache: &mut SpriteCache,
        sprite_override: Option<ObjectId>,
    ) -> Result<Option<SourceSprite>, String> {
        if !flag(object, "m_Enabled", true)? || integer(object, "m_SortingLayerID", 0)? != 0 {
            return Ok(None);
        }
        let id = match sprite_override {
            Some(id) => id,
            None => match self.resolve_value(renderer.cab, property(object, "m_Sprite")?)? {
                Some(id) => id,
                None => return Ok(None),
            },
        };
        let flip = [
            boolean(property(object, "m_FlipX")?)?,
            boolean(property(object, "m_FlipY")?)?,
        ];
        let draw_mode = integer(object, "m_DrawMode", 0)?;
        let sliced = draw_mode == 1 || tail_minimum.is_some();
        // Obtain the source pixel density even for unsliced renderers.
        let (frame, units) = self.source_sprite_frame(id, flip, sliced, cache)?;
        let [width, mut height] = if draw_mode != 0 {
            vector(property(object, "m_Size")?, ["x", "y"])?
        } else {
            [
                f64::from(frame.image.width()) / units,
                f64::from(frame.image.height()) / units,
            ]
        };
        if height <= 0.0 {
            height = tail_minimum.unwrap_or(height);
        }
        if [width, height]
            .into_iter()
            .any(|value| !value.is_finite() || value <= 0.0)
        {
            return Ok(None);
        }
        let mask = match integer(object, "m_MaskInteraction", 0)? {
            0 => MaskMode::None,
            1 => MaskMode::Inside,
            2 => MaskMode::Outside,
            _ => {
                return Err(format!(
                    "Invalid SpriteMask interaction on renderer {}",
                    renderer.path_id
                ));
            }
        };
        let [x, y] = frame.pivot;
        let rect = Bounds {
            left: -x * width,
            bottom: -y * height,
            right: (1.0 - x) * width,
            top: (1.0 - y) * height,
        };
        let order = i32::try_from(integer(object, "m_SortingOrder", 0)?)
            .map_err(|_| "Invalid Sprite sorting order")?;
        let base = Layer {
            image: frame.image.clone(),
            matrix,
            rect,
            order,
            colour: rgba(property(object, "m_Color")?)?,
            blend: self.material_blend(renderer, object)?,
            slice: frame.slice,
            clip_bottom: None,
        };
        Ok(Some(SourceSprite {
            id,
            flip,
            draw_mode,
            mask,
            base,
            frame,
        }))
    }

    pub(super) fn source_sprite_frame(
        &mut self,
        id: ObjectId,
        flip: [bool; 2],
        sliced: bool,
        cache: &mut SpriteCache,
    ) -> Result<(FrameArt, f64), String> {
        let key = (id, flip, sliced);
        if let Some(frame) = cache.get(&key) {
            return Ok(frame.clone());
        }
        let sprite = self.decode_sprite(id, flip[0], flip[1])?;
        let units = sprite.pixels_per_unit;
        let frame = FrameArt {
            image: Arc::new(sprite.image),
            pivot: sprite.pivot,
            slice: sliced.then_some(Slice {
                border: sprite.border,
                units,
            }),
        };
        cache.insert(key, (frame.clone(), units));
        Ok((frame, units))
    }

    pub(super) fn sprite_animators(
        &mut self,
        node: &GameNode,
        beat_rates: &HashMap<ObjectId, f64>,
        excluded: &HashSet<ObjectId>,
        triggered: &HashSet<ObjectId>,
    ) -> Result<HashMap<ObjectId, SpriteAnimation>, String> {
        let mut animators = HashMap::new();
        for &id in &node.components {
            if excluded.contains(&id) || self.script_name(id)?.as_deref() != Some("SpriteAnimator")
            {
                continue;
            }
            let object = self.read(id)?;
            let beat = beat_rates.get(&id).copied();
            let automatic = flag(&object, "m_playAutomatically", false)?;
            let fps = object.get("m_fps").map(number).transpose()?.unwrap_or(0.0);
            let event = triggered.contains(&id) && fps > 0.0;
            if beat.is_none() && ((!automatic && !event) || fps <= 0.0) {
                continue;
            }
            let Some(target) = self.resolve_value(id.cab, property(&object, "m_targetSprite")?)?
            else {
                continue;
            };
            let Some(frames) = object.get("m_sprites") else {
                continue;
            };
            let frames = array(frames)?;
            if frames.is_empty() {
                continue;
            }
            if frames.len() > MAX_FRAMES {
                return Err("SpriteAnimator frame budget exceeded".into());
            }
            let pointers = frames
                .iter()
                .map(|ptr| self.resolve_value(id.cab, ptr))
                .collect::<Result<_, _>>()?;
            let looping = flag(&object, "m_looping", false)?;
            let timing = if event {
                Timing::Triggered { fps, looping, beat }
            } else if let Some(rate) = beat {
                Timing::Beat {
                    cycles_per_measure: rate,
                    idle_fps: if automatic { fps } else { 0.0 },
                    looping,
                }
            } else {
                Timing::Automatic { fps, looping }
            };
            animators.insert(target, SpriteAnimation { pointers, timing });
        }
        Ok(animators)
    }

    pub(super) fn animate_sprite(
        &mut self,
        sprite: SourceSprite,
        animation: Option<SpriteAnimation>,
        opacity: Option<BeatOpacity>,
        cache: &mut SpriteCache,
    ) -> Result<AnimatedLayer, String> {
        let (frames, timing) = match animation {
            Some(animation) => {
                let sliced = sprite.base.slice.is_some();
                let frames = animation
                    .pointers
                    .into_iter()
                    .map(|image| match image {
                        Some(image) => self
                            .source_sprite_frame(image, sprite.flip, sliced, cache)
                            .map(|(frame, _)| frame),
                        None => Ok(sprite.frame.clone()),
                    })
                    .collect::<Result<_, _>>()?;
                (frames, animation.timing)
            }
            None => (Vec::new(), Timing::Static),
        };
        Ok(AnimatedLayer {
            base: sprite.base,
            frames,
            timing,
            opacity,
        })
    }

    pub(super) fn material_blend(
        &mut self,
        renderer: ObjectId,
        object: &UnityObject,
    ) -> Result<Blend, String> {
        let Some(materials) = object.get("m_Materials") else {
            return Ok(Blend::Over);
        };
        let Some(first) = array(materials)?.first() else {
            return Ok(Blend::Over);
        };
        let Some(material) = self.resolve_value(renderer.cab, first)? else {
            return Ok(Blend::Over);
        };
        let data = self.read(material)?;
        let Some(pointer) = data.get("m_Shader") else {
            return Ok(Blend::Over);
        };
        let Some(shader) = self.resolve_value(material.cab, pointer)? else {
            return Ok(Blend::Over);
        };
        let data = self.read(shader)?;
        let name = data
            .get("m_ParsedForm")
            .and_then(UnityValue::as_object)
            .and_then(|form| form.get("m_Name"))
            .and_then(UnityValue::as_str)
            .or_else(|| data.get("m_Name").and_then(UnityValue::as_str))
            .unwrap_or("");
        Ok(
            if name.contains("Additive") || name == "Steam/SteamGearScreen" {
                Blend::Add
            } else {
                Blend::Over
            },
        )
    }
}
