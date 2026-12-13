//! Original countdown and stage-clear animations and their NGUI sprites.
use super::{legacy_clips::read_keys, *};
use respect2mania::unity_curves::{self, Keyframe};
use std::collections::BTreeMap;
use unity_asset_binary::reader::BinaryReader;
use unity_asset_binary::typetree::{
    CompositeTypeTreeRegistry, InMemoryTypeTreeRegistry, TypeTree, TypeTreeNode,
};

const COUNTDOWN_SPRITES: [&str; 5] = [
    "continue_1",
    "continue_2",
    "continue_3",
    "continue_bg",
    "continue_ring",
];

const CLEAR_SPRITES: [&str; 5] = [
    "stageclear_title",
    "result_001",
    "result_ranking_bg",
    "result_ranking_circle_yellow",
    "result_ranking_circle_purple",
];

pub struct StageInterludes {
    pub countdown: Result<ResumeCountdown, String>,
    pub clear: Result<StageClear, String>,
    pub result: Result<ResultScene, String>,
    pub opening: StageOpening,
    pub awards: Result<StageAwards, String>,
    pub timing: Result<Option<SourceTimingHud>, String>,
}

pub struct StageClear {
    pub art: [RgbaImage; 5],
    pub perfect_badge_art: Option<RgbaImage>,
    title: Vec<Keyframe>,
    invert: Vec<Keyframe>,
    covers: [[Vec<Keyframe>; 2]; 2],
    duration: f64,
}

pub struct ClearPose {
    pub title: f64,
    pub invert: bool,
    pub covers: [[f64; 2]; 2],
}

impl StageClear {
    pub fn duration(&self) -> f64 {
        self.duration
    }

    pub fn pose(&self, elapsed: f64) -> ClearPose {
        let sample = |keys: &[Keyframe]| {
            unity_curves::sample(keys, elapsed, false)
                .unwrap_or(0.0)
                .clamp(0.0, 1.0)
        };
        ClearPose {
            title: sample(&self.title),
            invert: unity_curves::sample(&self.invert, elapsed, true).unwrap_or(0.0) >= 0.5,
            covers: self
                .covers
                .each_ref()
                .map(|edges| edges.each_ref().map(|keys| sample(keys))),
        }
    }
}

#[derive(Default)]
pub struct CountdownArt {
    pub digits: [RgbaImage; 3],
    pub background: RgbaImage,
    pub ring: RgbaImage,
}

struct DigitCurves {
    active: Vec<Keyframe>,
    width: Vec<Keyframe>,
    height: Vec<Keyframe>,
}

pub struct ResumeCountdown {
    pub art: CountdownArt,
    digits: [DigitCurves; 3],
    ring: Vec<Keyframe>,
    background: Vec<Keyframe>,
    duration: f64,
}

pub struct CountdownPose {
    pub digit: Option<(usize, [f64; 2])>,
    pub ring_fill: f64,
    pub background_opacity: f64,
}

impl ResumeCountdown {
    pub fn duration(&self) -> f64 {
        self.duration
    }

    pub fn pose(&self, elapsed: f64) -> CountdownPose {
        let sample =
            |keys: &[Keyframe], step| unity_curves::sample(keys, elapsed, step).unwrap_or(0.0);
        let digit = self
            .digits
            .iter()
            .enumerate()
            .rev()
            .find_map(|(index, curves)| {
                (sample(&curves.active, true) >= 0.5).then(|| {
                    (
                        index,
                        [sample(&curves.width, false), sample(&curves.height, false)],
                    )
                })
            });
        CountdownPose {
            digit,
            ring_fill: sample(&self.ring, false).clamp(0.0, 1.0),
            background_opacity: sample(&self.background, false).clamp(0.0, 1.0),
        }
    }
}

impl AssetStore {
    pub fn load_resume_countdown(
        aa: &Path,
        schema: Option<&Path>,
    ) -> Result<ResumeCountdown, String> {
        let (mut assets, cab) = Self::stage_resources(aa, schema)?;
        assets.read_resume_countdown(cab)
    }

    pub fn load_stage_interludes(
        aa: &Path,
        schema: Option<&Path>,
    ) -> Result<StageInterludes, String> {
        let (mut assets, cab) = Self::stage_resources(aa, schema)?;
        Ok(StageInterludes {
            countdown: assets.read_resume_countdown(cab),
            clear: assets.read_stage_clear(cab),
            result: assets.read_result_scene(cab),
            opening: assets.read_stage_opening(cab),
            awards: assets.load_stage_awards(aa),
            timing: assets.load_source_timing(aa),
        })
    }

    pub(super) fn stage_resources(
        aa: &Path,
        schema: Option<&Path>,
    ) -> Result<(Self, usize), String> {
        let data = aa
            .ancestors()
            .nth(2)
            .ok_or("Invalid original game directory")?
            .join("data.unity3d");
        let mut assets = Self::new();
        if let Some(schema) = schema {
            assets.load_tpk(schema)?;
        }
        let mut registry =
            CompositeTypeTreeRegistry::new(assets.registry.take().into_iter().collect());
        registry.push(Arc::new(interlude_registry()?));
        assets.registry = Some(Arc::new(registry));
        assets.add_bundle(&data)?;
        let cab = assets.cab("resources.assets")?;
        Ok((assets, cab))
    }

    pub(super) fn read_stage_curves(
        &mut self,
        cab: usize,
        name: &str,
    ) -> Result<HashMap<(String, String), Vec<Keyframe>>, String> {
        let clip = self.named_stage_object(cab, 74, name)?;
        let animation = self.read(clip)?;
        let mut curves = HashMap::new();
        for track in array(property(&animation, "m_FloatCurves")?)? {
            let path = string(field(track, "path")?, "Stage animation path")?;
            let name = path.rsplit('/').next().unwrap_or(path);
            let property = string(field(track, "attribute")?, "Stage animation property")?;
            let keys = read_keys(field(track, "curve")?, None)?;
            if !keys.is_empty() {
                curves.insert((name.to_owned(), property.to_owned()), keys);
            }
        }
        Ok(curves)
    }

    fn read_stage_clear(&mut self, cab: usize) -> Result<StageClear, String> {
        let mut curves = self.read_stage_curves(cab, "StageClearAnim")?;
        let mut duration = 0.0_f64;
        let mut take = |name: &str, property: &str| {
            take_stage_curve(&mut curves, &mut duration, name, property)
        };
        let title = take("StageClear", "fillAmount")?;
        let invert = take("StageClear", "mInvert")?;
        let mut cover = |name| {
            Ok::<_, String>([
                take(name, "m_leftFillAmount")?,
                take(name, "m_rightFillAmount")?,
            ])
        };
        let covers = [cover("StageCover1")?, cover("StageCover2")?];
        if !(0.0..=30.0).contains(&duration) || duration == 0.0 {
            return Err("Invalid original stage clear duration".into());
        }
        let mut sprites = self.read_ngui_atlas(cab, "Outgame_1", &CLEAR_SPRITES, None, |name| {
            name == "result_icn_perfect_shadow"
        })?;
        let art =
            CLEAR_SPRITES.map(|name| sprites.remove(name).expect("all required atlas sprites"));
        Ok(StageClear {
            art,
            perfect_badge_art: sprites.remove("result_icn_perfect_shadow"),
            title,
            invert,
            covers,
            duration,
        })
    }

    fn read_resume_countdown(&mut self, cab: usize) -> Result<ResumeCountdown, String> {
        let mut curves = self.read_stage_curves(cab, "PausePopupCountdown")?;
        let mut duration = 0.0_f64;
        let mut take = |name: &str, property: &str| {
            take_stage_curve(&mut curves, &mut duration, name, property)
        };
        let mut digit = |name| {
            Ok::<_, String>(DigitCurves {
                active: take(name, "m_IsActive")?,
                width: take(name, "width")?,
                height: take(name, "height")?,
            })
        };
        let digits = [
            digit("Continue_1")?,
            digit("Continue_2")?,
            digit("Continue_3")?,
        ];
        let ring = take("Continue_ring", "fillAmount")?;
        let background = take("Continue_bg", "fillAmount")?;
        if !(0.0..=30.0).contains(&duration) || duration == 0.0 {
            return Err("Invalid original resume countdown duration".into());
        }
        let [one, two, three, bg, ring_art] =
            self.read_ngui_sprites(cab, "Pause", COUNTDOWN_SPRITES)?;
        let art = CountdownArt {
            digits: [one, two, three],
            background: bg,
            ring: ring_art,
        };
        Ok(ResumeCountdown {
            art,
            digits,
            ring,
            background,
            duration,
        })
    }

    pub(super) fn named_stage_object(
        &mut self,
        cab: usize,
        class: i32,
        name: &str,
    ) -> Result<ObjectId, String> {
        let file = self.load(cab)?;
        for info in file.objects.iter().filter(|object| object.type_id == class) {
            if let Some(handle) = file.find_object_handle(info.path_id) {
                if handle.peek_name().ok().flatten().as_deref() == Some(name) {
                    return Ok(ObjectId {
                        cab,
                        path_id: info.path_id,
                    });
                }
            }
        }
        Err(format!("Missing original resource {name}"))
    }

    pub(super) fn read_ngui_sprites<const N: usize>(
        &mut self,
        cab: usize,
        material_name: &str,
        names: [&str; N],
    ) -> Result<[RgbaImage; N], String> {
        let mut sprites = self.read_ngui_atlas(cab, material_name, &names, None, |_| false)?;
        Ok(names.map(|name| sprites.remove(name).expect("all required atlas sprites")))
    }

    pub(super) fn read_ngui_atlas(
        &mut self,
        cab: usize,
        material_name: &str,
        required_names: &[&str],
        max_dimension: Option<u32>,
        optional: impl Fn(&str) -> bool,
    ) -> Result<BTreeMap<String, RgbaImage>, String> {
        let material = self.named_stage_object(cab, 21, material_name)?;
        let byte_order = self.load(cab)?.header.byte_order();
        // Older NGUI scripts retain only their standard MonoBehaviour header in the TypeTree.
        let candidates = {
            let file = self.load(cab)?;
            file.objects
                .iter()
                .filter(|info| info.type_id == 114 && (48..=1_048_576).contains(&info.byte_size))
                .filter_map(|info| {
                    let bytes = file.object_bytes(info).ok()?;
                    let mut reader = BinaryReader::new(bytes, byte_order);
                    reader.skip_bytes(16).ok()?; // owner PPtr, enabled flag and alignment
                    let script = (reader.read_i32().ok()?, reader.read_i64().ok()?);
                    reader.read_string_limited(1024).ok()?;
                    reader.align().ok()?;
                    let (target_file, target_id) =
                        (reader.read_i32().ok()?, reader.read_i64().ok()?);
                    let count = reader.read_i32().ok()?;
                    if target_file != 0
                        || target_id != material.path_id
                        || !(1..=4096).contains(&count)
                        || count as usize > reader.remaining() / 52
                        || !required_names.iter().all(|name| {
                            bytes
                                .windows(name.len())
                                .any(|part| part == name.as_bytes())
                        })
                    {
                        return None;
                    }
                    Some((script, count, reader.remaining_slice().to_vec()))
                })
                .take(32)
                .collect::<Vec<_>>()
        };
        for ((file_id, path_id), count, bytes) in candidates {
            let mut reader = BinaryReader::new(&bytes, byte_order);
            let script = required(self.resolve(cab, file_id, path_id)?, "NGUI atlas script")?;
            let data = self.read(script)?;
            if !matches!(
                data.get("m_ClassName").and_then(UnityValue::as_str),
                Some("UIAtlas" | "NGUIAtlas")
            ) {
                continue;
            }
            let texture = self.material_main_texture(material)?;
            let atlas = self.decode_texture(texture)?;
            let mut sprites = BTreeMap::new();
            for _ in 0..count {
                let read = |result: Result<_, unity_asset_binary::error::BinaryError>| {
                    result.map_err(|error| error.to_string())
                };
                let name = reader
                    .read_string_limited(1024)
                    .map_err(|error| error.to_string())?;
                reader.align().map_err(|error| error.to_string())?;
                let mut fields = [0; 12];
                for value in &mut fields {
                    *value = read(reader.read_i32())?;
                }
                if !required_names.contains(&name.as_str()) && !optional(&name) {
                    continue;
                }
                let [x, y, width, height, _, _, _, _, left, right, top, bottom] = fields;
                if [x, y, left, right, top, bottom]
                    .into_iter()
                    .any(|value| value < 0)
                    || width <= 0
                    || height <= 0
                    || i64::from(x) + i64::from(width) > i64::from(atlas.width())
                    || i64::from(y) + i64::from(height) > i64::from(atlas.height())
                {
                    return Err(format!("Invalid NGUI atlas rectangle for {name}"));
                }
                let w = i64::from(width) + i64::from(left) + i64::from(right);
                let h = i64::from(height) + i64::from(top) + i64::from(bottom);
                if w > 8192 || h > 8192 || w * h > 16_777_216 {
                    return Err("NGUI sprite exceeds image budget".into());
                }
                let source = image::imageops::crop_imm(
                    &atlas,
                    x as u32,
                    y as u32,
                    width as u32,
                    height as u32,
                )
                .to_image();
                let mut output = RgbaImage::new(w as u32, h as u32);
                image::imageops::replace(&mut output, &source, i64::from(left), i64::from(top));
                if let Some(size) =
                    max_dimension.filter(|&size| output.width().max(output.height()) > size)
                {
                    output = image::DynamicImage::ImageRgba8(output)
                        .resize(size, size, imageops::FilterType::Lanczos3)
                        .into_rgba8();
                }
                sprites.insert(name, output);
            }
            if required_names
                .iter()
                .all(|&name| sprites.contains_key(name))
            {
                return Ok(sprites);
            }
        }
        Err(format!("Missing original NGUI atlas for {material_name}"))
    }
}

fn take_stage_curve(
    curves: &mut HashMap<(String, String), Vec<Keyframe>>,
    duration: &mut f64,
    name: &str,
    property: &str,
) -> Result<Vec<Keyframe>, String> {
    let keys = curves
        .remove(&(name.to_owned(), property.to_owned()))
        .ok_or_else(|| format!("Missing stage curve for {name} {property}"))?;
    *duration = duration.max(keys.last().expect("nonempty stage curve").time);
    Ok(keys)
}

fn interlude_registry() -> Result<InMemoryTypeTreeRegistry, String> {
    let schema = include_str!("../schemas/unity-6000.3.28f1-interludes.tsv");
    let mut registry = InMemoryTypeTreeRegistry::default();
    let invalid = || "Invalid built-in interlude TypeTree".to_owned();
    for class in [
        1,
        4,
        21,
        28,
        48,
        74,
        111,
        115,
        198,
        199,
        212,
        213,
        224,
        SPRITE_ATLAS,
    ] {
        let prefix = format!("{class}\t");
        let mut stack: Vec<TypeTreeNode> = Vec::new();
        let attach_last = |stack: &mut Vec<TypeTreeNode>| {
            let node = stack.pop().ok_or_else(invalid)?;
            stack.last_mut().ok_or_else(invalid)?.children.push(node);
            Ok::<_, String>(())
        };
        for row in schema.lines().filter_map(|line| line.strip_prefix(&prefix)) {
            let columns: Vec<_> = row.split('\t').collect();
            let [level, size, flags, version, meta, type_name, name] = columns.as_slice() else {
                return Err(invalid());
            };
            let level = level.parse::<i32>().map_err(|_| invalid())?;
            let depth = usize::try_from(level).map_err(|_| invalid())?;
            while stack.len() > depth {
                attach_last(&mut stack)?;
            }
            if stack.len() != depth {
                return Err(invalid());
            }
            stack.push(TypeTreeNode {
                type_name: (*type_name).to_owned(),
                name: (*name).to_owned(),
                level,
                byte_size: size.parse().map_err(|_| invalid())?,
                type_flags: flags.parse().map_err(|_| invalid())?,
                version: version.parse().map_err(|_| invalid())?,
                meta_flags: meta.parse().map_err(|_| invalid())?,
                ..TypeTreeNode::default()
            });
        }
        while stack.len() > 1 {
            attach_last(&mut stack)?;
        }
        let mut tree = TypeTree::new();
        tree.add_node(stack.pop().ok_or_else(invalid)?);
        registry.insert_exact("6000.3.28f1".to_owned(), class, tree);
    }
    Ok(registry)
}
