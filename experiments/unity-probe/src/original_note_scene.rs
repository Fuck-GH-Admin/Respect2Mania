//! DJMAX source note objects, sampled in their authored Unity coordinates.
use super::{
    idle_decorations::{GearFrame, GearKeys, GearScene},
    original_effects::{PreviewEffects, SourceCoolbombs, SourceJudgements},
    sprite_scene::SpriteCache,
    *,
};
use respect2mania::{
    decoration::{self, AnimatedLayer, FrameArt, MaskMode, Slot, StaticMask},
    legacy_animation::Scene,
    original_demo::{
        button_tracks, ComboStreak, DemoChart, DemoProfile, DemoResult, FeverState, NotePosition,
        SIDE_TRACKS, TRIGGER_TRACKS,
    },
    scene_render::{self, Bounds, Draw, Viewport},
};
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum TriggerColour {
    #[default]
    Red,
    Green,
    Blue,
    Yellow,
    Custom([u8; 3]),
}

impl TriggerColour {
    fn palette_index(self) -> usize {
        match self {
            Self::Red => 0,
            Self::Green => 1,
            Self::Blue => 2,
            Self::Yellow => 3,
            Self::Custom(_) => 4,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NoteColours {
    pub side: [u8; 3],
    pub trigger: TriggerColour,
}

impl Default for NoteColours {
    fn default() -> Self {
        Self {
            side: [0, 255, 234],
            trigger: TriggerColour::Red,
        }
    }
}

struct NoteLayer {
    sprite: AnimatedLayer,
    node: usize,
    resizable: bool,
    mask: MaskMode,
    tail_minimum: Option<f64>,
    variants: [Option<FrameArt>; 5],
}

struct MovingSpriteScene {
    motion: Scene,
    layers: Vec<NoteLayer>,
    masks: Vec<(usize, StaticMask)>,
}

struct Sample {
    elapsed: f64,
    measure: Option<f64>,
    y: f64,
    tail_span: Option<f64>,
    clip_bottom: Option<f64>,
    trigger: Option<TriggerColour>,
    tint: Option<[u8; 3]>,
}

impl MovingSpriteScene {
    fn animated(&self) -> bool {
        !self.motion.clips.is_empty()
            || self
                .layers
                .iter()
                .any(|layer| !layer.sprite.frames.is_empty())
    }

    fn draws(&self, view: Viewport, sample: Sample) -> Result<Vec<Draw>, String> {
        let poses = self
            .motion
            .sample_authored(sample.elapsed, sample.measure, Default::default(), |_| {
                false
            })
            .map_err(|error| error.to_string())?;
        let shift = |mut matrix: Affine| {
            matrix.0[5] += sample.y;
            matrix
        };
        let masks: Vec<_> = self
            .masks
            .iter()
            .filter_map(|(index, template)| {
                let pose = poses[*index];
                pose.active.then(|| {
                    let mut mask = template.clone();
                    mask.layer.matrix = shift(pose.world);
                    mask
                })
            })
            .collect();
        let layers = self.layers.iter().filter_map(|source| {
            let mut sprite = source.sprite.authored_layer(
                sample.elapsed,
                sample.measure,
                poses[source.node],
                source.resizable,
                None,
            )?;
            let width = sprite.rect.width();
            let mut height = sprite.rect.height();
            if let Some((min, span)) = source.tail_minimum.zip(sample.tail_span) {
                height = min.max(span);
            }
            let pivot = if let Some(frame) = sample
                .trigger
                .and_then(|colour| source.variants[colour.palette_index()].as_ref())
            {
                sprite.image = frame.image.clone();
                sprite.slice = frame.slice;
                frame.pivot
            } else {
                [
                    -sprite.rect.left / width,
                    -sprite.rect.bottom / sprite.rect.height(),
                ]
            };
            let [x, y] = pivot;
            sprite.rect = Bounds {
                left: -x * width,
                right: (1.0 - x) * width,
                bottom: -y * height,
                top: (1.0 - y) * height,
            };
            sprite.matrix = shift(sprite.matrix);
            sprite.clip_bottom = sample.clip_bottom;
            if let Some(tint) = sample.tint {
                for (channel, tint) in sprite.colour[..3].iter_mut().zip(tint) {
                    *channel = ((u16::from(*channel) * u16::from(tint) + 127) / 255) as u8;
                }
            }
            sprite.rect.valid().then_some((sprite, source.mask))
        });
        decoration::authored_draws(view, layers, &masks).map_err(|error| error.to_string())
    }
}

struct TrackNote {
    tap: MovingSpriteScene,
    hold: Option<MovingSpriteScene>,
}

pub struct OriginalNoteScene {
    tracks: [Option<TrackNote>; 16],
    measure_line: Option<MovingSpriteScene>,
    floor: f64,
    mode: usize,
}

impl OriginalNoteScene {
    fn animated(&self) -> bool {
        self.tracks.iter().flatten().any(|note| {
            note.tap.animated() || note.hold.as_ref().is_some_and(MovingSpriteScene::animated)
        })
    }

    fn note_draws(
        &self,
        view: Viewport,
        position: NotePosition,
        elapsed: f64,
        measure: Option<f64>,
        colours: NoteColours,
    ) -> Result<Vec<Draw>, String> {
        let Some(note) = self.tracks[usize::from(position.track)].as_ref() else {
            return Ok(Vec::new());
        };
        let scene = if position.hold {
            note.hold.as_ref().unwrap_or(&note.tap)
        } else {
            &note.tap
        };
        let trigger = TRIGGER_TRACKS
            .contains(&position.track)
            .then_some(colours.trigger);
        let tint = if SIDE_TRACKS.contains(&position.track) {
            Some(colours.side)
        } else if let Some(TriggerColour::Custom(colour)) = trigger {
            Some(colour)
        } else {
            None
        };
        scene.draws(
            view,
            Sample {
                elapsed,
                measure,
                y: position.y,
                tail_span: position.tail_span,
                clip_bottom: position.clipped.then_some(self.floor),
                trigger,
                tint,
            },
        )
    }

    fn preview_draws(
        &self,
        view: Viewport,
        frame: &StageFrame,
        chart: &DemoChart,
    ) -> Result<Vec<Draw>, String> {
        let mut draws = Vec::new();
        if let Some(time) = frame.demo_time {
            let measure = Some(chart.measure(time));
            if let Some(line) = &self.measure_line {
                for y in chart.measure_lines(time, frame.speed_tenths) {
                    draws.extend(line.draws(
                        view,
                        Sample {
                            elapsed: time,
                            measure: None,
                            y,
                            tail_span: None,
                            clip_bottom: None,
                            trigger: None,
                            tint: None,
                        },
                    )?);
                }
            }
            for position in chart.notes(time, frame.speed_tenths, self.floor) {
                draws.extend(self.note_draws(view, position, time, measure, frame.colours)?);
            }
        } else {
            let heights = [335.0, 145.0, 210.0, 95.0, 380.0, 290.0, 220.0, 55.0];
            let tracks = button_tracks(self.mode).expect("supported mode");
            for (index, (&track, y)) in tracks.iter().zip(heights).enumerate() {
                let position = NotePosition {
                    track,
                    y,
                    hold: index == 1,
                    tail_span: None,
                    clipped: false,
                };
                draws.extend(self.note_draws(
                    view,
                    position,
                    frame.elapsed,
                    None,
                    frame.colours,
                )?);
            }
        }
        Ok(draws)
    }
}

#[derive(Clone)]
pub struct StageFrame {
    pub elapsed: f64,
    pub demo_time: Option<f64>,
    pub demo_profile: DemoProfile,
    pub keys: GearKeys,
    pub speed_tenths: u16,
    pub colours: NoteColours,
    pub effects: PreviewEffects,
    pub fever: FeverState,
}

#[derive(Default)]
pub struct StageOverlays<'a> {
    pub guide: Option<(&'a SpriteOverlay, f64)>,
    pub hide_score: bool,
    pub award: Option<(&'a StageAwards, respect2mania::original_demo::ClearEvent)>,
    pub timing: Option<&'a SourceTimingHud>,
    pub fog_time: Option<f64>,
    pub manual_combo: ComboStreak,
}

pub struct OriginalStage {
    pub gear: Option<GearScene>,
    pub notes: Option<OriginalNoteScene>,
    replaced_slots: Vec<Slot>,
    decoration_gears: Vec<(GearScene, Vec<Slot>)>,
    charts: [DemoChart; 4],
    judgements: SourceJudgements,
    coolbombs: SourceCoolbombs,
    fever: Option<SourceFever>,
    combo: Option<SourceCombo>,
}

impl OriginalStage {
    pub fn new(
        gear: Option<GearScene>,
        notes: Option<OriginalNoteScene>,
        mode: usize,
    ) -> Result<Self, String> {
        button_tracks(mode).ok_or("Unsupported original key mode")?;
        let sides = SIDE_TRACKS.map(|track| {
            notes
                .as_ref()
                .is_none_or(|notes| notes.tracks[usize::from(track)].is_some())
        });
        let charts = DemoProfile::ALL.map(|profile| {
            DemoChart::with_side_tracks(mode, profile, sides).expect("validated original key mode")
        });
        Ok(Self {
            gear,
            notes,
            replaced_slots: Vec::new(),
            decoration_gears: Vec::new(),
            charts,
            judgements: SourceJudgements::default(),
            coolbombs: SourceCoolbombs::default(),
            fever: None,
            combo: None,
        })
    }

    pub fn with_decoration_gears(
        mut self,
        replaced: Vec<Slot>,
        sources: Vec<(GearScene, Vec<Slot>)>,
    ) -> Self {
        self.replaced_slots = replaced;
        self.decoration_gears = sources;
        self
    }

    pub fn with_effects(
        mut self,
        judgements: SourceJudgements,
        coolbombs: SourceCoolbombs,
    ) -> Self {
        self.judgements = judgements;
        self.coolbombs = coolbombs;
        self
    }

    pub fn with_fever(mut self, fever: Option<SourceFever>) -> Self {
        self.fever = fever;
        self
    }

    pub fn with_combo(mut self, combo: Option<SourceCombo>) -> Self {
        self.combo = combo;
        self
    }

    pub fn combo_duration(&self) -> f64 {
        self.combo.as_ref().map_or(0.0, SourceCombo::duration)
    }

    pub fn visual_duration(&self) -> f64 {
        self.judgements
            .duration()
            .max(self.coolbombs.duration())
            .max(self.gear.as_ref().map_or(0.0, GearScene::fermion_duration))
    }

    pub fn animated(&self) -> bool {
        self.gear_scenes().any(GearScene::animated)
            || self.notes.as_ref().is_some_and(OriginalNoteScene::animated)
    }

    fn gear_scenes(&self) -> impl Iterator<Item = &GearScene> {
        self.gear
            .iter()
            .chain(self.decoration_gears.iter().map(|(gear, _)| gear))
    }

    pub fn uses_key_intervals(&self) -> bool {
        (!self.replaced_slots.contains(&Slot::Bottom)
            && self
                .gear
                .as_ref()
                .is_some_and(GearScene::uses_key_intervals))
            || self
                .decoration_gears
                .iter()
                .any(|(gear, slots)| slots.contains(&Slot::Bottom) && gear.uses_key_intervals())
    }

    pub fn fever_release_seconds(&self) -> f64 {
        self.gear_scenes()
            .map(GearScene::fever_release_seconds)
            .fold(0.0, f64::max)
    }

    pub fn button_centers(&self) -> [Option<f64>; 16] {
        std::array::from_fn(|index| {
            let track = self.notes.as_ref()?.tracks[index].as_ref()?;
            track.tap.motion.nodes.first().map(|node| node.position[0])
        })
    }

    pub fn demo_durations(&self) -> Option<[f64; 4]> {
        self.notes
            .as_ref()
            .map(|_| std::array::from_fn(|index| self.charts[index].duration()))
    }

    pub fn demo_result(&self, profile: DemoProfile, level: u8, pauses: &[f64]) -> DemoResult {
        self.charts[profile as usize].result(level, pauses)
    }

    pub fn has_side_warnings(&self) -> bool {
        self.gear.as_ref().is_some_and(GearScene::has_side_warnings)
    }

    pub fn has_fever_flash(&self) -> bool {
        self.gear_scenes().any(GearScene::has_fever_flash)
    }

    pub fn background_start(&self) -> f64 {
        self.charts[0].background_start()
    }

    pub fn frame(&self, width: u32, height: u32, state: StageFrame) -> Result<RgbaImage, String> {
        self.frame_and_fever(width, height, state, &[])
            .map(|(image, _)| image)
    }

    pub fn frame_and_fever(
        &self,
        width: u32,
        height: u32,
        state: StageFrame,
        pauses: &[f64],
    ) -> Result<(RgbaImage, FeverState), String> {
        self.frame_with_overlays(width, height, state, pauses, StageOverlays::default())
    }

    pub fn frame_with_overlays(
        &self,
        width: u32,
        height: u32,
        mut state: StageFrame,
        pauses: &[f64],
        overlays: StageOverlays<'_>,
    ) -> Result<(RgbaImage, FeverState), String> {
        if !state.elapsed.is_finite()
            || state
                .demo_time
                .is_some_and(|time| !time.is_finite() || time < 0.0)
        {
            return Err("Invalid original stage time".into());
        }
        let view = Viewport {
            bounds: GearScene::VIEW,
            width,
            height,
        };
        let mut draws = Vec::new();
        let chart = &self.charts[state.demo_profile as usize];
        if state.demo_profile == DemoProfile::Failure {
            state.demo_time = state.demo_time.map(|time| time.min(chart.duration()));
        }
        let combo_duration = self.combo_duration();
        let (fever, combo_pose) = match state.demo_time {
            Some(time) => {
                let (mut fever, combo) =
                    chart.preview_fever_and_combo(time, state.fever.level, pauses, combo_duration);
                if state.demo_profile != DemoProfile::Failure
                    && time >= chart.duration()
                    && fever.level > 0
                {
                    fever.select(0, chart.duration());
                    fever.progress = 0.0;
                }
                (fever, combo)
            }
            None => (
                state.fever,
                overlays.manual_combo.pose(state.elapsed, combo_duration),
            ),
        };
        if self.gear.is_some() || !self.decoration_gears.is_empty() {
            let demo_keys;
            let (time, measure, keys, health_changes) = match state.demo_time {
                Some(time) => {
                    demo_keys = GearKeys::from_demo(chart.keys(time));
                    (
                        time,
                        Some(chart.measure(time)),
                        &demo_keys,
                        chart.health_changes(),
                    )
                }
                None => (state.elapsed, None, &state.keys, &[][..]),
            };
            let gear_frame = GearFrame {
                elapsed: time,
                measure,
                keys,
                speed_tenths: state.speed_tenths,
                health_changes,
                fever,
                score: (!overlays.hide_score).then(|| {
                    state
                        .demo_time
                        .map_or_else(Default::default, |time| chart.score(time))
                }),
                transparency: state.effects.gear_transparency,
                side_warnings: state
                    .demo_time
                    .map_or([None; 2], |time| chart.side_warnings(time)),
                side_display: state.effects.side_display,
                key_light: state.effects.key_light,
                fog_time: overlays.fog_time,
                demo_presses: state.demo_time.map(|time| chart.key_press_times(time)),
                demo_intervals: state.demo_time.map(|_| chart.key_intervals()),
            };
            if let Some(gear) = &self.gear {
                draws.extend(gear.draws_in_slots(view, gear_frame, |slot| {
                    slot.is_none_or(|slot| !self.replaced_slots.contains(&slot))
                })?);
            }
            for (gear, slots) in &self.decoration_gears {
                draws.extend(gear.draws_in_slots(view, gear_frame, |slot| {
                    slot.is_some_and(|slot| slots.contains(&slot))
                })?);
            }
        }
        if let Some(notes) = &self.notes {
            draws.extend(notes.preview_draws(view, &state, chart)?);
        }
        if let Some(source) = &self.fever {
            draws.extend(source.draws(
                state.demo_time.unwrap_or(state.elapsed),
                fever,
                state.effects,
            ));
        }
        if self.visual_duration() > 0.0 {
            let (time, contacts, last) = if let Some(time) = state.demo_time {
                let events = chart.hits(time);
                let mut contacts = [None; 16];
                for &hit in events {
                    contacts[usize::from(hit.track)] = hit.contact.then_some(hit);
                }
                (time, contacts, events.last().copied())
            } else {
                let contacts = state.keys.manual_hits();
                let last = contacts
                    .iter()
                    .flatten()
                    .copied()
                    .max_by(|a, b| a.when.total_cmp(&b.when));
                (state.elapsed, contacts, last)
            };
            if state.effects.hit_explosions {
                draws.extend(self.coolbombs.draws(time, &contacts));
            }
            if let Some(hit) = last {
                draws.extend(self.judgements.draws(view, time, hit, state.effects)?);
            }
        }
        if let Some(timing) = overlays.timing {
            let (samples, elapsed) = match state.demo_time {
                Some(time) => (chart.timing_inputs(time), time),
                None => (state.keys.manual_timing(), state.elapsed),
            };
            draws.extend(
                timing
                    .layers(samples, elapsed, state.effects.timing)
                    .into_iter()
                    .map(|layer| Draw { layer, mask: None }),
            );
        }
        if let Some((combo, pose)) = self.combo.as_ref().zip(combo_pose) {
            draws.extend(combo.draws(pose, state.effects));
        }
        if let Some((overlay, age)) = overlays.guide {
            draws.extend(
                decoration::authored_draws(
                    view,
                    overlay.layers(age).map(|layer| (layer, MaskMode::None)),
                    &[],
                )
                .map_err(|error| error.to_string())?,
            );
        }
        if let Some(((awards, event), time)) = overlays.award.zip(state.demo_time) {
            draws.extend(awards.draws(view, event, time - chart.duration())?);
        }
        scene_render::render(view, &draws)
            .map(|image| (image, fever))
            .map_err(|error| error.to_string())
    }
}

#[derive(Default)]
struct NoteSprites {
    sprites: SpriteCache,
    names: HashMap<usize, HashMap<String, ObjectId>>,
}

impl AssetStore {
    pub fn extract_original_note_scene(
        &mut self,
        root: ObjectId,
        mode: usize,
        cancelled: Option<&AtomicBool>,
    ) -> Result<OriginalNoteScene, String> {
        let buttons = button_tracks(mode).ok_or("Original notes support 4B, 5B, 6B and 8B")?;
        let nodes = self.walk_gameobjects(root)?;
        let mut pool = None;
        let mut source = None;
        for (index, node) in nodes.iter().enumerate() {
            check_cancelled(cancelled)?;
            for &id in &node.components {
                match self.script_name(id)?.as_deref() {
                    Some("SteamNotePoolV2") if index == 0 => {
                        pool = Some(id);
                    }
                    Some("SteamNoteSource") if source.is_none() => {
                        source = Some(id);
                    }
                    _ => {}
                }
            }
            if pool.is_some() && source.is_some() {
                break;
            }
        }
        let pool = pool.ok_or("Missing SteamNotePoolV2")?;
        let pool_data = self.read(pool)?;
        let floor = number(field(property(&pool_data, "m_noteRange")?, "m_end")?)?;
        let source = source.ok_or("Missing SteamNoteSource")?;
        let source_data = self.read(source)?;
        let field_name = match mode {
            4 => "m_key4NoteSources",
            5 => "m_key5NoteSource",
            _ => "m_key6NoteSource",
        };
        let mut rows = HashMap::new();
        for row in array(property(&source_data, field_name)?)?
            .iter()
            .chain(array(property(&source_data, "m_lrSource")?)?)
        {
            rows.insert(get_int(row, "TrackIndex")?, row);
        }

        let mut cache = NoteSprites::default();
        let mut tracks = std::array::from_fn(|_| None);
        for &track in buttons.iter().chain(&SIDE_TRACKS) {
            check_cancelled(cancelled)?;
            let tap = rows
                .get(&i64::from(track))
                .and_then(|row| field(row, "TrackSingleNoteSource").ok())
                .map(|reference| self.resolve_value(source.cab, reference))
                .transpose()?
                .flatten();
            let Some(tap) = tap else {
                if SIDE_TRACKS.contains(&track) {
                    continue;
                }
                return Err(format!(
                    "Missing short-note prefab for {mode}B track {track}"
                ));
            };
            let trigger = TRIGGER_TRACKS.contains(&track);
            let data = self.read(tap)?;
            let beat = self.note_beat_animators(tap, &data, &["m_spriteAnimator"])?;
            let tap_owner = self.owner(tap)?;
            let tap = self.moving_sprite_scene(tap_owner, &beat, None, trigger, &mut cache)?;
            let hold = self.resolve_value(
                source.cab,
                field(rows[&i64::from(track)], "TrackLongNoteSource")?,
            )?;
            let hold = if let Some(id) = hold {
                let data = self.read(id)?;
                let beat = self.note_beat_animators(
                    id,
                    &data,
                    &["m_headSpriteAnimator", "m_tailSpriteAnimator"],
                )?;
                let tail = self.resolve_value(id.cab, property(&data, "m_tail")?)?;
                let min = number(property(&data, "m_tailMinSize")?)?;
                let owner = self.owner(id)?;
                Some(self.moving_sprite_scene(
                    owner,
                    &beat,
                    tail.map(|tail| (tail, min)),
                    trigger,
                    &mut cache,
                )?)
            } else {
                None
            };
            tracks[usize::from(track)] = Some(TrackNote { tap, hold });
        }

        let mut measure_line = None;
        if let Some(reference) = pool_data.get("m_measureLines") {
            if let Some(container) = self.resolve_value(pool.cab, reference)? {
                let data = self.read(container)?;
                if let Some(reference) = array(property(&data, "m_measureLines")?)?.first() {
                    if let Some(line) = self.resolve_value(container.cab, reference)? {
                        let owner = self.owner(line)?;
                        measure_line = Some(self.moving_sprite_scene(
                            owner,
                            &HashMap::new(),
                            None,
                            false,
                            &mut cache,
                        )?);
                    }
                }
            }
        }
        Ok(OriginalNoteScene {
            tracks,
            measure_line,
            floor,
            mode,
        })
    }

    fn note_beat_animators(
        &mut self,
        controller: ObjectId,
        data: &UnityObject,
        fields: &[&str],
    ) -> Result<HashMap<ObjectId, f64>, String> {
        let mut rates = HashMap::new();
        for field in fields {
            if let Some(value) = data.get(field) {
                if let Some(id) = self.resolve_value(controller.cab, value)? {
                    rates.insert(id, 2.0);
                }
            }
        }
        Ok(rates)
    }

    fn moving_sprite_scene(
        &mut self,
        root: ObjectId,
        rates: &HashMap<ObjectId, f64>,
        tail: Option<(ObjectId, f64)>,
        trigger: bool,
        cache: &mut NoteSprites,
    ) -> Result<MovingSpriteScene, String> {
        let nodes = self.walk_gameobjects(root)?;
        let mut motion = self.decoration_motion(
            &nodes,
            &mut HashSet::new(),
            &HashMap::new(),
            &HashMap::new(),
            &HashSet::new(),
            &HashMap::new(),
            true,
        )?;
        // DJMAX assigns root Y from the chart. Keep every local descendant offset.
        motion.nodes[0].position[1] = 0.0;
        let visible = motion.potentially_visible();
        let authored = motion
            .sample(&[], 0.0, 1.0)
            .map_err(|error| error.to_string())?;
        let mut masks = Vec::new();
        let mut layers = Vec::new();
        let excluded = HashSet::new();
        for (index, node) in nodes
            .iter()
            .enumerate()
            .filter(|(index, _)| visible[*index])
        {
            let mut animations = self.sprite_animators(node, rates, &excluded, &excluded)?;
            for &id in &node.components {
                match self.class_id(id)? {
                    331 => {
                        if let Some(mask) = self.read_static_mask(id)? {
                            masks.push((index, mask));
                        }
                    }
                    212 => {
                        let object = self.read(id)?;
                        let min = tail.filter(|&(tail, _)| tail == id).map(|(_, min)| min);
                        let Some(sprite) = self.source_sprite(
                            id,
                            &object,
                            authored[index].world,
                            min,
                            &mut cache.sprites,
                        )?
                        else {
                            continue;
                        };
                        let variants = if trigger {
                            self.trigger_variants(
                                sprite.id,
                                sprite.flip,
                                sprite.base.slice.is_some(),
                                cache,
                            )?
                        } else {
                            std::array::from_fn(|_| None)
                        };
                        let (mask, resizable) = (sprite.mask, sprite.draw_mode != 0);
                        let sprite = self.animate_sprite(
                            sprite,
                            animations.remove(&id),
                            None,
                            &mut cache.sprites,
                        )?;
                        layers.push(NoteLayer {
                            sprite,
                            node: index,
                            resizable,
                            mask,
                            tail_minimum: min,
                            variants,
                        });
                    }
                    _ => {}
                }
            }
        }
        Ok(MovingSpriteScene {
            motion,
            layers,
            masks,
        })
    }

    fn trigger_variants(
        &mut self,
        id: ObjectId,
        flip: [bool; 2],
        sliced: bool,
        cache: &mut NoteSprites,
    ) -> Result<[Option<FrameArt>; 5], String> {
        let data = self.read(id)?;
        let name = property(&data, "m_Name")?
            .as_str()
            .unwrap_or("")
            .to_ascii_lowercase();
        let mut variants = std::array::from_fn(|_| None);
        if !name.starts_with("note_l1_") && !name.starts_with("note_r1_") {
            return Ok(variants);
        }
        let Some((prefix, _)) = name.rsplit_once('_') else {
            return Ok(variants);
        };
        if let std::collections::hash_map::Entry::Vacant(entry) = cache.names.entry(id.cab) {
            let mut names = HashMap::new();
            for sprite in self.objects_of_class(id.cab, 213)? {
                let object = self.read(sprite)?;
                if let Some(name) = object.get("m_Name").and_then(UnityValue::as_str) {
                    names.insert(name.to_ascii_lowercase(), sprite);
                }
            }
            entry.insert(names);
        }
        for (index, suffix) in ["r", "g", "b", "y", "w"].into_iter().enumerate() {
            if let Some(&sprite) = cache.names[&id.cab].get(&format!("{prefix}_{suffix}")) {
                variants[index] = Some(
                    self.source_sprite_frame(sprite, flip, sliced, &mut cache.sprites)?
                        .0,
                );
            }
        }
        Ok(variants)
    }
}

fn check_cancelled(cancelled: Option<&AtomicBool>) -> Result<(), String> {
    if cancelled.is_some_and(|flag| flag.load(Ordering::Relaxed)) {
        Err("Original note preview cancelled".into())
    } else {
        Ok(())
    }
}
