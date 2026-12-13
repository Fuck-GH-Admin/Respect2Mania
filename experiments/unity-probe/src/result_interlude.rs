//! Native MaingameResultScene timing and the grade-specific NGUI animation.
use super::{legacy_clips::read_keys, result_accents::ResultAccent, *};
use respect2mania::{
    gear::Affine,
    original_demo::DemoScore,
    unity_curves::{self, Keyframe},
};
use unity_asset_binary::{
    error::{BinaryError, Result as BinaryResult},
    reader::BinaryReader,
};

const GRAPH_START: f64 = 0.25;
const ROTATIONS_PER_SECOND: f64 = 0.7;
const RATE_FINISH_DELAY: f64 = 0.55;
const SCORE_START_DELAY: f64 = 0.3;
const SCORE_ROLL_DURATION: f64 = 1.0;
const FRAME_LIMIT: u32 = 220;

struct ResultFill {
    duration: f64,
    keys: Vec<Keyframe>,
}

impl ResultFill {
    fn progress(&self, time: f64, duration: f64) -> f64 {
        let phase = if duration == 0.0 {
            f64::from(time >= 0.0)
        } else {
            (time / duration).clamp(0.0, 1.0)
        };
        unity_curves::sample(&self.keys, phase, false)
            .unwrap_or(0.0)
            .clamp(0.0, 1.0)
    }
}

pub struct ResultRing {
    backdrop: ResultFill,
    perfect: ResultFill,
    other: ResultFill,
}

pub struct ResultPose {
    pub disc: f64,
    pub yellow: f64,
    pub purple: f64,
    pub rate: f64,
    pub score: f64,
}

impl ResultRing {
    fn colour_shares(score: DemoScore) -> [f64; 2] {
        let total =
            (f64::from(score.max) + f64::from(score.other) + f64::from(score.breaks)).max(1.0);
        [f64::from(score.max) / total, f64::from(score.other) / total]
    }

    fn score_start(&self, score: DemoScore) -> f64 {
        let [perfect, other] = Self::colour_shares(score);
        GRAPH_START
            + self.backdrop.duration
            + (perfect + other) / ROTATIONS_PER_SECOND
            + SCORE_START_DELAY
    }

    pub fn rank_start(&self, score: DemoScore) -> f64 {
        self.score_start(score) + SCORE_ROLL_DURATION
    }

    pub fn pose(&self, score: DemoScore, time: f64) -> ResultPose {
        let [perfect, other] = Self::colour_shares(score);
        let perfect_duration = perfect / ROTATIONS_PER_SECOND;
        let other_duration = other / ROTATIONS_PER_SECOND;
        let elapsed = time - GRAPH_START;
        let colour_elapsed = elapsed - self.backdrop.duration;
        let score_phase = ((time - self.score_start(score)) / SCORE_ROLL_DURATION).clamp(0.0, 1.0);
        ResultPose {
            disc: self.backdrop.progress(elapsed, self.backdrop.duration),
            yellow: perfect * self.perfect.progress(colour_elapsed, perfect_duration),
            purple: other
                * self
                    .other
                    .progress(colour_elapsed - perfect_duration, other_duration),
            rate: (colour_elapsed / (perfect_duration + other_duration + RATE_FINISH_DELAY))
                .clamp(0.0, 1.0),
            score: 1.0 - (1.0 - score_phase).powi(2),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ResultWidget {
    pub offset: [f64; 2],
    pub size: [f64; 2],
}

pub struct ResultBadge {
    pub widget: ResultWidget,
    opacity: Vec<Keyframe>,
    scale: Vec<Keyframe>,
}

impl ResultBadge {
    pub fn pose(&self, time: f64) -> Option<(f64, f64)> {
        let alpha = unity_curves::sample(&self.opacity, time, false)?.clamp(0.0, 1.0);
        let zoom = unity_curves::sample(&self.scale, time, false)?;
        (time >= 0.0 && alpha > 0.0 && zoom > 0.0).then_some((alpha, zoom))
    }
}

pub struct ResultScene {
    pub rank: ResultWidget,
    pub fps: u32,
    pub ring: Option<ResultRing>,
    pub badge: Option<ResultBadge>,
    pub shine: Option<ResultAccent>,
    pub stars: Option<ResultAccent>,
    pub particles: Vec<ResultEmitter>,
}

pub struct RankFrames {
    pub art: RgbaImage,
    /// Rectangles in the repacked atlas, in the original sprite order.
    pub frames: Vec<[u32; 4]>,
}

impl AssetStore {
    pub fn load_rank_frames(
        aa: &Path,
        schema: Option<&Path>,
        grade: &str,
    ) -> Result<RankFrames, String> {
        let material = match grade {
            "S" => "rank_s_big_res",
            "A" => "rank_a_big_res",
            "B" => "rank_b_big_res",
            "C" => "rank_c_big_res",
            _ => return Err("Invalid original result grade".into()),
        };
        let (mut assets, cab) = Self::stage_resources(aa, schema)?;
        let sprites =
            assets.read_ngui_atlas(cab, material, &["00000"], Some(FRAME_LIMIT), |name| {
                name.len() == 5 && name.parse::<u32>().is_ok_and(|index| index < 160)
            })?;
        let columns = (sprites.len() as u32).isqrt().next_power_of_two();
        let rows = (sprites.len() as u32).div_ceil(columns);
        let cell = FRAME_LIMIT + 2;
        let mut art = RgbaImage::new(columns * cell, rows * cell);
        let mut frames = Vec::with_capacity(sprites.len());
        for (index, sprite) in sprites.into_values().enumerate() {
            let col = index as u32 % columns;
            let row = index as u32 / columns;
            let (x, y) = (col * cell + 1, row * cell + 1);
            imageops::replace(&mut art, &sprite, i64::from(x), i64::from(y));
            frames.push([x, y, sprite.width(), sprite.height()]);
        }
        Ok(RankFrames { art, frames })
    }

    pub(super) fn read_result_scene(&mut self, cab: usize) -> Result<ResultScene, String> {
        const GRAPH: [&str; 4] = ["MaingameResultScene", "ResultView", "GraphParent", "Rank"];
        let root = self.named_stage_object(cab, 1, "MaingameResultScene")?;
        let nodes = self.walk_gameobjects(root)?;
        let ring_node = |name| find_node(&nodes, [GRAPH.as_slice(), &[name]].concat().as_slice());
        let reference_node = ring_node("ranking_bg")?;
        let reference = self.result_matrix(reference_node)?;
        let rank_node = find_node(&nodes, &[&GRAPH[..], &["ranking", "rank_anim"]].concat())?;
        let rank = self.result_widget(rank_node, reference)?;
        let fps = self
            .result_script(rank_node, "UISpriteAnimation", |reader| {
                reader.skip_bytes(4)?;
                reader.read_i32()
            })?
            .ok_or("Missing native result rank frame rate")?;
        if !(1..=120).contains(&fps) {
            return Err("Invalid result rank frame rate".into());
        }
        let ring = (|| -> Result<ResultRing, String> {
            Ok(ResultRing {
                backdrop: self.result_fill(reference_node)?,
                perfect: self.result_fill(ring_node("ranking_prog_y")?)?,
                other: self.result_fill(ring_node("ranking_prog_r")?)?,
            })
        })()
        .ok();
        let badge = self.read_result_badge(cab, &nodes, reference).ok();
        let accent = |name| find_node(&nodes, &[&GRAPH[..], &["ranking", name]].concat());
        let shine = accent("rank_shine")
            .and_then(|node| self.read_result_accent(cab, node, "RankShine"))
            .ok();
        let stars = accent("fake_particle")
            .and_then(|node| self.read_result_accent(cab, node, "FakeParticle"))
            .ok();
        let particles = self
            .read_perfect_emitters(cab, &nodes, reference)
            .unwrap_or_default();
        Ok(ResultScene {
            rank,
            fps: fps as u32,
            ring,
            badge,
            shine,
            stars,
            particles,
        })
    }

    pub(super) fn result_matrix(&mut self, node: &GameNode) -> Result<Affine, String> {
        for &component in &node.components {
            if matches!(self.class_id(component)?, 4 | 224) {
                return self.world_matrix(component);
            }
        }
        Err(format!("Missing Transform for {}", node.path.join("/")))
    }

    fn result_widget(
        &mut self,
        node: &GameNode,
        reference: Affine,
    ) -> Result<ResultWidget, String> {
        let dimensions = self
            .result_script(node, "UISprite", |reader| {
                reader.skip_bytes(100)?;
                let pivot = reader.read_i32()?;
                let width = reader.read_i32()?;
                let height = reader.read_i32()?;
                Ok((pivot, width, height))
            })?
            .ok_or("Missing result UISprite")?;
        let (pivot, width, height) = dimensions;
        let [sx, _, _, sy, x, y] = self.result_matrix(node)?.0;
        let [unit, _, _, _, left, top] = reference.0;
        if pivot != 4
            || !(1..=2048).contains(&width)
            || !(1..=2048).contains(&height)
            || unit <= 0.0
        {
            return Err("Unsupported result UISprite geometry".into());
        }
        Ok(ResultWidget {
            offset: [(x - left) / unit, (y - top) / unit],
            size: [f64::from(width) * sx / unit, f64::from(height) * sy / unit],
        })
    }

    fn result_fill(&mut self, node: &GameNode) -> Result<ResultFill, String> {
        let (method, style, duration, delay, keys) = self
            .result_script(node, "jq", |reader| {
                let method = reader.read_i32()?;
                let style = reader.read_i32()?;
                let count = reader.read_i32()?;
                if !(2..=16).contains(&count) || reader.remaining() < 28 * count as usize + 28 {
                    return Err(BinaryError::InvalidData(
                        "Unsupported native result tween key count".into(),
                    ));
                }
                let mut keys = Vec::with_capacity(count as usize);
                for _ in 0..count {
                    keys.push(Keyframe {
                        time: f64::from(reader.read_f32()?),
                        value: f64::from(reader.read_f32()?),
                        in_slope: f64::from(reader.read_f32()?),
                        out_slope: f64::from(reader.read_f32()?),
                        weighted_mode: reader.read_i32()? as u8,
                        in_weight: f64::from(reader.read_f32()?),
                        out_weight: f64::from(reader.read_f32()?),
                    });
                }
                reader.skip_bytes(16)?;
                let delay = reader.read_f32()?;
                reader.skip_bytes(4)?;
                let duration = reader.read_f32()?;
                Ok((method, style, duration, delay, keys))
            })?
            .ok_or("Missing native result fill tween")?;
        if method != 0
            || style != 0
            || delay != 0.0
            || !(0.0 < duration && duration <= 5.0)
            || keys.first().map(|key| key.time) != Some(0.0)
            || keys.last().map(|key| key.time) != Some(1.0)
            || keys.windows(2).any(|pair| pair[0].time >= pair[1].time)
            || keys.iter().any(|key| {
                key.weighted_mode > 3
                    || [
                        key.time,
                        key.value,
                        key.in_slope,
                        key.out_slope,
                        key.in_weight,
                        key.out_weight,
                    ]
                    .into_iter()
                    .any(|value| !value.is_finite())
            })
        {
            return Err("Invalid native result fill tween".into());
        }
        Ok(ResultFill {
            duration: f64::from(duration),
            keys,
        })
    }

    fn read_result_badge(
        &mut self,
        cab: usize,
        nodes: &[GameNode],
        reference: Affine,
    ) -> Result<ResultBadge, String> {
        let node = find_node(
            nodes,
            &["MaingameResultScene", "ResultView", "Perfect", "icn"],
        )?;
        let widget = self.result_widget(node, reference)?;
        let opacity = self
            .read_stage_curves(cab, "GoodRecordP1Anim")?
            .remove(&("icn".into(), "alpha".into()))
            .ok_or("Missing original perfect badge opacity")?;
        let clip = self.named_stage_object(cab, 74, "GoodRecordP1Anim")?;
        let animation = self.read(clip)?;
        let scale = array(property(&animation, "m_ScaleCurves")?)?
            .iter()
            .find(|track| field(track, "path").ok().and_then(UnityValue::as_str) == Some("icn"))
            .ok_or("Missing original perfect badge scale")?;
        let scale = read_keys(field(scale, "curve")?, Some("x"))?;
        Ok(ResultBadge {
            widget,
            opacity,
            scale,
        })
    }

    fn result_script<T>(
        &mut self,
        node: &GameNode,
        class: &str,
        read: impl Fn(&mut BinaryReader<'_>) -> BinaryResult<T>,
    ) -> Result<Option<T>, String> {
        for &component in &node.components {
            if self.class_id(component)? != 114 {
                continue;
            }
            let (bytes, byte_order) = {
                let file = self.load(component.cab)?;
                let info = file
                    .find_object(component.path_id)
                    .ok_or("Missing result behaviour")?;
                let bytes = file.object_bytes(info).map_err(|error| error.to_string())?;
                if bytes.len() > 65_536 {
                    continue;
                }
                (bytes.to_vec(), file.header.byte_order())
            };
            let mut reader = BinaryReader::new(&bytes, byte_order);
            let (file_id, path_id) = (|| -> BinaryResult<(i32, i64)> {
                reader.skip_bytes(16)?;
                let script = (reader.read_i32()?, reader.read_i64()?);
                reader.read_string_limited(1024)?;
                reader.align()?;
                Ok(script)
            })()
            .map_err(|error| error.to_string())?;
            let Some(script) = self.resolve(component.cab, file_id, path_id)? else {
                continue;
            };
            let script = self.read(script)?;
            if script.get("m_ClassName").and_then(UnityValue::as_str) == Some(class) {
                return read(&mut reader)
                    .map(Some)
                    .map_err(|error| error.to_string());
            }
        }
        Ok(None)
    }
}

fn find_node<'a>(nodes: &'a [GameNode], path: &[&str]) -> Result<&'a GameNode, String> {
    nodes
        .iter()
        .find(|node| node.path == path)
        .ok_or_else(|| format!("Missing original result node {}", path.join("/")))
}
