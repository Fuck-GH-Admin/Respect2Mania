//! Gear decoration extraction with authored automatic and beat-driven motion.
use super::*;
use super::gear_fog::FogEmitter;
use super::legacy_clips::ClipRoute;
use super::muse_dash::{MuseDash, MusePose};
use super::original_effects::{FermionSparks, MAX_FERMION_ANIMATIONS};
use super::original_fever::{FEVER_LEVEL_OFFSET, FEVER_START_EVENT, FEVER_STOP_EVENT, GEAR_EVENT_COUNT, gear_event_ages};
use super::original_health::{HealthBinding, HealthGauge};
use super::original_score::ScoreText;
use super::sprite_scene::{flag as optional_bool, integer as optional_integer, SpriteCache};
use respect2mania::{decoration::{self,AnimatedLayer,BeatOpacity,Decorations,FrameArt,MotionBindings,Slot,MaskMode,StaticMask},
    legacy_animation::{AuthoredEvents, KeyPhase, Playback, Scene}, original_demo::{DemoScore, FeverState, KeyInterval}, scene_render::{self,Blend,Bounds,Draw,Layer,Slice,Viewport}};
use std::{collections::{BTreeMap,BTreeSet}, sync::atomic::{AtomicBool,Ordering}};

#[derive(Default)]
struct SlotSource {
    layers: Vec<AnimatedLayer>,
    modes: Vec<MaskMode>,
    nodes: Vec<(usize, bool)>,
}

pub(crate) struct DecorationSource {
    slots: BTreeMap<Slot, SlotSource>,
    motion: Scene,
    masks: Vec<StaticMask>,
    mask_nodes: Vec<usize>,
}

#[derive(Clone, Copy)]
struct KeyGate {
    track: u8,
    press: bool,
    channel: Option<usize>,
    beam: bool,
}

#[derive(Clone, Default)]
pub struct GearKeys {
    pressed: u16,
    changed: [Option<f64>; 16],
    hits: [Option<respect2mania::original_demo::DemoHit>; 16],
    timing: Option<respect2mania::original_demo::TimingInput>,
    press_times: [f64; MAX_FERMION_ANIMATIONS],
    press_count: usize,
    recording: Option<Arc<KeyRecording>>,
}

#[derive(Clone, Default)]
struct KeyRecording {
    intervals: Vec<KeyInterval>,
    active: [Option<usize>; 16],
}

impl GearKeys {
    pub fn record_intervals(&mut self) {
        self.recording.get_or_insert_with(Default::default);
    }

    fn intervals(&self) -> &[KeyInterval] {
        self.recording.as_ref().map_or(&[], |recording| recording.intervals.as_slice())
    }

    pub fn set(&mut self, pressed: u16, time: f64) {
        let changed = self.pressed ^ pressed;
        if let Some(recording) = self.recording.as_mut().filter(|_| changed != 0) {
            let recording = Arc::make_mut(recording);
            for (track, active) in recording.active.iter_mut().enumerate() {
                let bit = 1 << track;
                if changed & bit != 0 {
                    if pressed & bit != 0 {
                        *active = Some(recording.intervals.len());
                        recording.intervals.push(KeyInterval { track: track as u8, down: time, up: None });
                    } else if let Some(index) = active.take() {
                        recording.intervals[index].up = Some(time);
                    }
                }
            }
        }
        for index in 0..self.changed.len() {
            if changed & (1 << index) != 0 {
                self.changed[index] = Some(time);
                if pressed & (1 << index) != 0 {
                    let slot = if self.press_count < self.press_times.len() {
                        self.press_count
                    } else {
                        self.press_times.rotate_left(1);
                        self.press_times.len() - 1
                    };
                    self.press_times[slot] = time;
                    self.press_count = self.press_count.saturating_add(1);
                    self.report_hit(index as u8, time, 100, None);
                }
            }
        }
        self.pressed = pressed;
    }

    pub fn pressed(&self) -> u16 {
        self.pressed
    }

    pub fn report_hit(&mut self, track: u8, when: f64, grade: u8, offset: Option<f64>) {
        if let Some(slot) = self.hits.get_mut(usize::from(track)) {
            *slot = Some(respect2mania::original_demo::DemoHit { when, track, grade, contact: grade != 0, weight: 2 });
            self.timing = Some(respect2mania::original_demo::TimingInput::new(when, grade, offset));
        }
    }

    pub(super) fn manual_hits(&self) -> [Option<respect2mania::original_demo::DemoHit>; 16] {
        self.hits
    }

    pub(super) fn manual_timing(&self) -> &[respect2mania::original_demo::TimingInput] {
        self.timing.as_slice()
    }

    fn manual_presses(&self) -> (usize, &[f64]) {
        let len = self.press_count.min(self.press_times.len());
        (self.press_count - len, &self.press_times[..len])
    }

    pub(super) fn from_demo(keys: [Option<(bool, f64)>; 16]) -> Self {
        let mut state = Self::default();
        for (index, key) in keys.into_iter().enumerate() {
            if let Some((down, time)) = key {
                state.changed[index] = Some(time);
                if down {
                    state.pressed |= 1 << index;
                }
            }
        }
        state
    }
}

#[derive(Default)]
struct KeyChannel {
    track: u8,
    press: f64,
    hold: bool,
    release: f64,
}

struct SpeedDigits {
    divisor: u16,
    digits: [Option<SpeedDigit>; 10],
}

struct SpeedDigit {
    art: FrameArt,
    size: [f64; 2],
}

impl SpeedDigits {
    fn update(&self, layer: &mut Layer, speed: u16, resizable: bool) {
        let Some(digit) = &self.digits[usize::from((speed / self.divisor) % 10)] else {
            return;
        };
        let [width, height] = if resizable { [layer.rect.width(), layer.rect.height()] } else { digit.size };
        let [x, y] = digit.art.pivot;
        layer.image = digit.art.image.clone();
        layer.slice = digit.art.slice;
        layer.rect = Bounds { left: -x * width, bottom: -y * height, right: (1.0-x) * width, top: (1.0-y) * height };
    }
}

impl KeyChannel {
    fn phase(&self, keys: &GearKeys, time: f64) -> Option<(KeyPhase, f64)> {
        let age = (time - keys.changed[self.track as usize]?).max(0.0);
        if keys.pressed & (1 << self.track) != 0 {
            if self.hold && age >= self.press {
                Some((KeyPhase::Hold, age - self.press))
            } else {
                Some((KeyPhase::Press, age))
            }
        } else {
            (age < self.release).then_some((KeyPhase::Release, age))
        }
    }
}

/// Source-space Gear artwork. Its stage uses Unity's 1920 by 1080 world,
/// including the original hit line, non-column 8B buttons, and overlays.
pub struct GearScene {
    art: SlotSource,
    decoration_slots: Vec<Option<Slot>>,
    motion: Scene,
    masks: Vec<StaticMask>,
    mask_nodes: Vec<usize>,
    gates: Vec<Option<KeyGate>>,
    channels: Vec<KeyChannel>,
    speed_art: HashMap<usize, SpeedDigits>,
    backdrops: HashMap<usize, Backdrop>,
    health: Option<HealthGauge>,
    score_text: Vec<(usize, ScoreText)>,
    warning_nodes: Vec<Option<WarningNode>>,
    warning_durations: [f64; 2],
    fog: Option<(FogEmitter, usize)>,
    fog_icon: Option<usize>,
    fermion: Option<FermionSparks>,
    muse_dash: Option<MuseDash>,
}

const WARNING_EVENT_OFFSET: usize = GEAR_EVENT_COUNT;
const WARNING_PANEL_STEP: f64 = 60.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SideAlarm {
    #[default]
    Full,
    Panel,
    Light,
    Off,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SideSettings {
    pub alarm: SideAlarm,
    pub panel_position: i8,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum KeyLight {
    #[default]
    Full,
    Half,
    Quarter,
    Off,
}

impl KeyLight {
    fn scale(self) -> f64 {
        match self {
            Self::Full => 1.0,
            Self::Half => 0.5,
            Self::Quarter => 0.25,
            Self::Off => 0.0,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum WarningPart { Root, Panel, Light }

#[derive(Clone, Copy)]
struct WarningNode {
    side: usize,
    part: WarningPart,
}

impl WarningNode {
    fn from_path(path: &[String]) -> Option<Self> {
        if path.get(1)?.as_str() != "FgPanel" || path.get(2)?.as_str() != "AnalogGuide" {
            return None;
        }
        let side = match path.get(3)?.as_str() {
            "AnalogGuideL" => 0,
            "AnalogGuideR" => 1,
            _ => return None,
        };
        let part = match path.get(4).map(String::as_str) {
            None => WarningPart::Root,
            Some("bg_glow") => WarningPart::Light,
            Some(_) => WarningPart::Panel,
        };
        Some(Self { side, part })
    }

    fn visible(self, alarm: SideAlarm) -> bool {
        match alarm {
            SideAlarm::Full => true,
            SideAlarm::Panel => self.part != WarningPart::Light,
            SideAlarm::Light => self.part != WarningPart::Panel,
            SideAlarm::Off => false,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct GearFrame<'a> {
    pub elapsed: f64,
    pub measure: Option<f64>,
    pub keys: &'a GearKeys,
    pub speed_tenths: u16,
    pub health_changes: &'a [(f64, f64)],
    pub fever: FeverState,
    pub score: Option<DemoScore>,
    pub transparency: u8,
    pub side_warnings: [Option<f64>; 2],
    pub side_display: SideSettings,
    pub key_light: KeyLight,
    pub fog_time: Option<f64>,
    pub demo_presses: Option<&'a [f64]>,
    pub demo_intervals: Option<&'a [KeyInterval]>,
}

#[derive(Clone, Copy)]
enum Backdrop { Background, Cover }

impl Backdrop {
    fn opacity(self, transparency: u8) -> f64 {
        let value = f64::from(transparency.min(100)) / 100.0;
        match self {
            Self::Background => (2.0 * (1.0 - value)).min(1.0),
            Self::Cover => (1.0 - 2.0 * value).max(0.0),
        }
    }
}

impl GearScene {
    pub const VIEW: Bounds = Bounds { left: -960.0, right: 960.0, bottom: -540.0, top: 540.0 };

    pub fn animated(&self) -> bool {
        self.muse_dash.is_some()
            || self.motion.clips.iter().any(|clip| !matches!(clip.playback, Playback::Settled | Playback::Key { .. } | Playback::Triggered { .. }))
            || self.art.layers.iter().any(|layer| layer.opacity.is_some() || !layer.frames.is_empty() && !matches!(layer.timing, decoration::Timing::Triggered { .. }))
    }

    pub fn uses_key_intervals(&self) -> bool { self.muse_dash.is_some() }

    pub fn has_decoration(&self, slot: Slot) -> bool {
        self.decoration_slots.contains(&Some(slot))
    }

    pub fn key_release_seconds(&self) -> f64 {
        self.channels.iter().map(|channel| channel.release).fold(0.0, f64::max)
    }

    pub(super) fn has_fever_flash(&self) -> bool {
        self.motion.clips.iter().any(|clip| {
            matches!(clip.playback, Playback::Triggered { event, .. } if event == FEVER_LEVEL_OFFSET + 6)
        })
    }

    pub fn fever_release_seconds(&self) -> f64 {
        self.motion.clips.iter().filter_map(|clip| {
            matches!(clip.playback, Playback::Triggered { event: FEVER_STOP_EVENT, .. }).then_some(clip.duration)
        }).fold(0.0, f64::max)
    }

    pub fn has_side_warnings(&self) -> bool {
        self.warning_durations.iter().any(|duration| *duration > 0.0)
    }

    pub fn has_fog(&self) -> bool { self.fog.is_some() }

    pub(super) fn fermion_duration(&self) -> f64 {
        self.fermion.as_ref().map_or(0.0, FermionSparks::duration)
    }

    pub fn render_side_warning(
        &self, view: Viewport, elapsed: f64, warnings: [Option<f64>; 2], display: SideSettings,
    ) -> Result<RgbaImage, String> {
        let keys = GearKeys::default();
        let draws = self.draws(view, GearFrame {
            elapsed, measure: None, keys: &keys, speed_tenths: 60,
            health_changes: &[], fever: FeverState::default(), score: Some(DemoScore::default()),
            transparency: 0, side_warnings: warnings, side_display: display, key_light: KeyLight::Full, fog_time: None, demo_presses: None, demo_intervals: None,
        })?;
        scene_render::render(view, &draws).map_err(|error| error.to_string())
    }

    pub fn frame(
        &self, width: u32, height: u32, elapsed: f64, measure: Option<f64>, keys: &GearKeys,
        speed_tenths: u16,
    ) -> Result<RgbaImage, String> {
        let view = Viewport { bounds: Self::VIEW, width, height };
        let draws = self.draws(view, GearFrame {
            elapsed, measure, keys, speed_tenths, health_changes: &[], fever: FeverState::default(), score: Some(DemoScore::default()), transparency: 0,
            side_warnings: [None; 2], side_display: SideSettings::default(), key_light: KeyLight::Full, fog_time: None, demo_presses: None, demo_intervals: None,
        })?;
        scene_render::render(view, &draws).map_err(|error| error.to_string())
    }

    pub(super) fn draws(&self, view: Viewport, frame: GearFrame<'_>) -> Result<Vec<Draw>, String> {
        self.draws_in_slots(view, frame, |_| true)
    }

    pub(super) fn draws_in_slots(
        &self, view: Viewport, frame: GearFrame<'_>, show: impl Fn(Option<Slot>) -> bool,
    ) -> Result<Vec<Draw>, String> {
        let GearFrame { elapsed, measure, keys, speed_tenths, health_changes, fever, score, transparency,
            side_warnings, side_display, key_light, fog_time, demo_presses, demo_intervals } = frame;
        if !elapsed.is_finite() || measure.is_some_and(|measure| !measure.is_finite()) {
            return Err("Invalid source Gear time".into());
        }
        let elapsed = elapsed.max(0.0);
        let muse_pose: Option<(&MuseDash, MusePose)> = self.muse_dash.as_ref().map(|muse| {
            (muse, muse.pose(elapsed, demo_intervals.unwrap_or_else(|| keys.intervals())))
        });
        let events: Vec<_> = self.channels.iter().map(|channel| channel.phase(keys, elapsed)).collect();
        let sides: [Option<f64>; 2] = std::array::from_fn(|side| {
            side_warnings[side].filter(|age| (0.0..self.warning_durations[side]).contains(age))
        });
        let hidden = |index: usize| {
            if muse_pose.as_ref().is_some_and(|(muse, pose)| muse.hides(index, pose)) {
                return true;
            }
            if let Some(node) = self.warning_nodes[index] {
                if sides[node.side].is_none() || !node.visible(side_display.alarm) {
                    return true;
                }
            }
            self.gates[index].is_some_and(|gate| {
                if gate.beam && key_light == KeyLight::Off {
                    return true;
                }
                let down = keys.pressed & (1 << gate.track) != 0;
                if gate.press {
                    let fading = gate.channel.and_then(|channel| events[channel])
                        .is_some_and(|(phase, _)| phase == KeyPhase::Release);
                    !down && !fading
                } else {
                    down
                }
            })
        };
        let health = self.health.as_ref().map(|gauge| gauge.frame(elapsed, health_changes));
        let fill_sprite = self.health.as_ref().and_then(|gauge| gauge.fill_sprite);
        let mut ages = [None; GEAR_EVENT_COUNT + 2];
        ages[..GEAR_EVENT_COUNT].copy_from_slice(&gear_event_ages(elapsed, fever));
        ages[WARNING_EVENT_OFFSET..].copy_from_slice(&sides);
        let mut overrides = &[][..];
        if let Some(health) = &health {
            ages[..health.ages.len()].copy_from_slice(&health.ages);
            overrides = &health.overrides;
        }
        let authored_events = AuthoredEvents { keys: &events, ages: &ages, overrides };
        let mut poses = self.motion.sample_authored(elapsed, measure, authored_events, hidden).map_err(|error| error.to_string())?;
        let panel_shift = f64::from(side_display.panel_position) * WARNING_PANEL_STEP;
        for (pose, node) in poses.iter_mut().zip(&self.warning_nodes) {
            if node.is_some_and(|node| node.part == WarningPart::Panel) {
                pose.world.0[5] += panel_shift;
            }
        }
        let masks: Vec<_> = self.masks.iter().zip(&self.mask_nodes).filter_map(|(mask, &index)| {
            let pose = poses[index];
            pose.active.then(|| {
                let mut mask = mask.clone();
                mask.layer.matrix = pose.world;
                mask
            })
        }).collect();
        let layers = self.art.layers.iter().zip(&self.art.nodes).zip(&self.art.modes).enumerate()
            .filter_map(|(sprite, ((layer, &(index, resize)), &mode))| {
                if !show(self.decoration_slots[sprite]) || self.fog_icon == Some(sprite) && fog_time.is_none() {
                    return None;
                }
                let mut pose = poses[index];
                if let Some(backdrop) = self.backdrops.get(&sprite) {
                    let alpha = Some(backdrop.opacity(transparency));
                    pose.style.alpha = alpha;
                    pose.style.playing_alpha = alpha;
                }
                let event = self.warning_nodes[index].map_or(FEVER_START_EVENT, |node| WARNING_EVENT_OFFSET + node.side);
                let trigger = if let Some((muse, frame)) = muse_pose.as_ref().filter(|(muse, _)| muse.has_pose(index)) {
                    muse.frame_age(frame, measure)
                } else {
                    ages[event]
                };
                let mut layer = layer.authored_layer(elapsed, measure, pose, resize, trigger)?;
                if self.gates[index].is_some_and(|gate| gate.beam) {
                    layer.rect.top *= key_light.scale();
                    layer.rect.bottom *= key_light.scale();
                }
                if let Some(digits) = self.speed_art.get(&sprite) {
                    digits.update(&mut layer, speed_tenths, resize);
                }
                if fill_sprite == Some(sprite) && health.as_ref().is_some_and(|health| !health.apply_fill(&mut layer)) {
                    return None;
                }
                Some((layer, mode))
            });
        let values = score.unwrap_or_default();
        let points = values.points.to_string();
        let rate = format!("{:.2}%", values.rate);
        let text = self.score_text.iter().filter(|_| score.is_some() && show(None)).flat_map(|(node, display)| {
            display.layers(poses[*node], &points, &rate).map(|glyph| (glyph, MaskMode::None))
        });
        let mut draws = decoration::authored_draws(view, layers.chain(text), &masks).map_err(|error| error.to_string())?;
        if show(None) {
            if let Some(((fog, parent), time)) = self.fog.as_ref().zip(fog_time) {
                let origin = poses[*parent];
                if origin.active {
                    draws.extend(fog.layers(time, origin.world).into_iter().map(|layer| Draw { layer, mask: None }));
                }
            }
            if let Some(fermion) = &self.fermion {
                let (skipped, presses) = demo_presses.map_or_else(|| keys.manual_presses(), |times| (0, times));
                draws.extend(fermion.draws(elapsed, skipped, presses));
            }
        }
        Ok(draws)
    }
}

impl DecorationSource {
    pub(crate) fn bake(
        &self, slot: Slot, still: bool, cancelled: Option<&AtomicBool>,
    ) -> Result<Option<decoration::BakedSlot>, String> {
        let Some(source) = self.slots.get(&slot) else { return Ok(None); };
        let bindings = MotionBindings {
            scene: &self.motion, layers: &source.nodes, masks: &self.mask_nodes, cancelled,
        };
        decoration::bake_slot_with_motion(slot, &source.layers, &source.modes, &self.masks, still, &bindings)
            .map_err(|error| format!("{} decoration: {error}", slot.name()))
    }
}

fn decoration_slot(path: &[String], bounds: Bounds) -> Option<Slot> {
    if let [gear, panel, group, ..] = path {
        if gear == "GearMusedash" && panel == "GearPanel" && group == "BeatMapAni" {
            // The tiles scroll behind the same footer mask, starting at offstage positions.
            return Some(Slot::Bottom);
        }
    }
    decoration::classify(path, bounds)
}

#[derive(Default)]
struct Bindings{
    hidden:HashSet<ObjectId>, omitted:HashSet<ObjectId>,
    forced_active: HashSet<ObjectId>, keys: HashMap<ObjectId, KeyGate>,
    channels: Vec<u8>,
    speed_fields: HashMap<ObjectId, u16>,
    backdrops: HashMap<ObjectId, Backdrop>, initial_opacity: HashMap<ObjectId, u8>,
    health: Option<HealthBinding>,
    fog: Option<FogEmitter>,
    fermion_controller: Option<ObjectId>,
    score_text: HashMap<ObjectId, ScoreText>,
    beat_rates:HashMap<ObjectId,f64>, beat_alpha:HashMap<ObjectId,BeatOpacity>,
    triggered:HashSet<ObjectId>, clip_routes:HashMap<ObjectId,ClipRoute>, warnings:BTreeSet<String>,
    event_sprites: HashSet<ObjectId>, fever_variants: HashMap<ObjectId, Vec<(ObjectId, usize)>>,
}
impl AssetStore{
    fn owner_or_object(&mut self,id:ObjectId)->Result<ObjectId,String>{
        if self.class_id(id)?==1{Ok(id)}else{self.owner(id)}
    }

    fn speed_sheet(&mut self, sprite: ObjectId, object: &UnityObject) -> Result<Option<ObjectId>, String> {
        if let Some(ptr) = object.get("m_SpriteAtlas") {
            if let Some(atlas) = self.resolve_value(sprite.cab, ptr)? {
                return Ok(Some(atlas));
            }
        }
        self.resolve_value(sprite.cab, field(property(object, "m_RD")?, "texture")?)
    }

    fn speed_digits(
        &mut self, renderer: ObjectId, object: &UnityObject, divisor: u16,
        draw_mode: i64, flip_x: bool, flip_y: bool,
    ) -> Result<SpeedDigits, String> {
        let original = required(self.resolve_value(renderer.cab, property(object, "m_Sprite")?)?, "speed sprite")?;
        let original_data = self.read(original)?;
        let Some(sheet) = self.speed_sheet(original, &original_data)? else {
            return Ok(SpeedDigits { divisor, digits: std::array::from_fn(|_| None) });
        };
        let prefix = if divisor == 10 { "effect_speed_" } else { "effect_speed_p_" };
        let mut digits: [Option<SpeedDigit>; 10] = std::array::from_fn(|_| None);
        for sprite in self.objects_of_class(original.cab, 213)? {
            let data = self.read(sprite)?;
            let Some(digit) = data.get("m_Name").and_then(UnityValue::as_str)
                .and_then(|name| name.strip_prefix(prefix))
                .filter(|name| name.len() == 1)
                .and_then(|number| number.parse::<usize>().ok()) else { continue };
            if digits[digit].is_some() || self.speed_sheet(sprite, &data)? != Some(sheet) { continue; }
            let decoded = self.decode_sprite(sprite, flip_x, flip_y)?;
            let size = [f64::from(decoded.image.width()) / decoded.pixels_per_unit, f64::from(decoded.image.height()) / decoded.pixels_per_unit];
            let slice = (draw_mode == 1).then_some(Slice { border: decoded.border, units: decoded.pixels_per_unit });
            let art = FrameArt { image: Arc::new(decoded.image), pivot: decoded.pivot, slice };
            digits[digit] = Some(SpeedDigit { art, size });
            if digits.iter().all(Option::is_some) { break; }
        }
        Ok(SpeedDigits { divisor, digits })
    }

    fn route_clips(&mut self, bindings: &mut Bindings, controller: ObjectId, data: &UnityObject,
        field_name: &str, entry_key: Option<&str>, route: ClipRoute) -> Result<(), String> {
        let Some(rows) = data.get(field_name) else { return Ok(()); };
        for row in array(rows)? {
            let value = match entry_key { Some(key) => field(row, key)?, None => row };
            if let Some(player) = self.resolve_value(controller.cab, value)? {
                bindings.clip_routes.insert(player, route);
            }
        }
        Ok(())
    }
    fn gear_bindings(&mut self, root: &GameNode, mode: Option<i64>) -> Result<Bindings, String> {
        let mut b=Bindings::default();
        for &id in &root.components{
            let Some(name)=self.script_name(id)?else{continue;};
            let data=self.read(id)?;
            match name.as_str(){
                "SteamGearButtonsController"=>{
                    if let Some(rows)=data.get("m_buttonRoots"){
                        for row in array(rows)?{
                            let selected = match mode {
                                Some(mode) => get_int(row, "m_keyMode")? == mode,
                                None => false,
                            };
                            if let Some(owner) = self.resolve_value(id.cab, field(row, "m_root")?)? {
                                let owner = self.owner_or_object(owner)?;
                                if selected {
                                    b.forced_active.insert(owner);
                                } else {
                                    b.hidden.insert(owner);
                                }
                            }
                        }
                    }
                    for row in array(property(&data,"m_trackButtons")?)?{
                        let selected = match mode {
                            Some(mode) => get_int(row, "m_keyMode")? == mode,
                            None => false,
                        };
                        for key in ["m_btnDefault","m_btnPressAnim","m_keyPressBarAnim"]{
                            if let Some(ptr)=row.as_object().and_then(|r|r.get(key)){
                                if let Some(component) = self.resolve_value(id.cab, ptr)? {
                                    let owner = self.owner_or_object(component)?;
                                    if selected {
                                        let track = u8::try_from(get_int(row, "m_trackId")?)
                                            .ok().filter(|&track| track < 16).ok_or("Gear track outside preview range")?;
                                        let press = key != "m_btnDefault";
                                        let channel = if press && self.class_id(component)? == 111 {
                                            let index = b.channels.len();
                                            b.channels.push(track);
                                            b.clip_routes.insert(component, ClipRoute::Key(index));
                                            Some(index)
                                        } else {
                                            None
                                        };
                                        let beam = key == "m_keyPressBarAnim";
                                        b.keys.insert(owner, KeyGate { track, press, channel, beam });
                                        if press {
                                            b.forced_active.insert(owner);
                                        }
                                    } else if mode.is_none() {
                                        b.hidden.insert(owner);
                                    }
                                }
                            }
                        }
                    }
                },
                "SteamGearControllerV2"=>{
                    if mode.is_some() {
                        match self.read_fog(id, &data) {
                            Ok(fog) => b.fog = fog,
                            Err(error) => { b.warnings.insert(format!("Original Gear fog: {error}")); }
                        }
                        match self.read_gear_score_text(id, &data) {
                            Ok(text) => b.score_text = text,
                            Err(error) => { b.warnings.insert(format!("Original score text: {error}")); }
                        }
                        for (field, divisor) in [("m_speedIcon", 10), ("m_speedIconD", 1)] {
                            if let Some(ptr) = data.get(field) {
                                if let Some(renderer) = self.resolve_value(id.cab, ptr)? {
                                    b.speed_fields.insert(renderer, divisor);
                                }
                            }
                        }
                    }
                    for key in ["m_backgroundSprite","m_backgroundCover","m_faderIcon","m_chaosIcon","m_mixupIcon"]{
                        if let Some(ptr) = data.get(key) {
                            if let Some(renderer) = self.resolve_value(id.cab, ptr)? {
                                if mode.is_some() && matches!(key, "m_backgroundSprite" | "m_backgroundCover") {
                                    let role = if key == "m_backgroundSprite" { Backdrop::Background } else { Backdrop::Cover };
                                    b.backdrops.insert(renderer, role);
                                } else if !b.fog.as_ref().and_then(|fog| fog.icon).is_some_and(|(icon, _)| icon == renderer) {
                                    b.omitted.insert(renderer);
                                }
                            }
                        }
                    }
                    if let Some(hp)=data.get("m_hp"){
                        if let Some(hp)=self.resolve_value(id.cab,hp)?{
                            let hp_data=self.read(hp)?;
                            if let Some(renderer) = self.gear_health_renderer(hp, &hp_data)? {
                                if mode.is_some() {
                                    b.health = self.original_health_binding(hp, &hp_data, renderer, &mut b.clip_routes)?;
                                    if let Some(health) = &b.health {
                                        b.forced_active.extend([health.thumb, health.full].into_iter().flatten());
                                    }
                                } else {
                                    b.omitted.insert(renderer);
                                }
                            }
                        }
                    }
                },
                "SteamGearBeatSensingContoller"=>{
                    if let Some(rows)=data.get("m_spriteAnims"){
                        for row in array(rows)?{
                            let rate=number(field(row,"BeatPerMeasure")?)?;
                            if rate>0.0{if let Some(anim)=self.resolve_value(id.cab,field(row,"SpriteAnim")?)?{b.beat_rates.insert(anim,rate);}}
                        }
                    }
                    if let Some(rows)=data.get("m_animatedAlpha"){
                        for row in array(rows)?{
                            let rate=number(field(row,"BeatPerMeasure")?)?;let mode=get_int(row,"PlayMode")?;
                            if rate<=0.0||!(0..=3).contains(&mode){continue;}
                            if let Some(alpha)=self.resolve_value(id.cab,field(row,"SpriteRendererAnimatedAlpha")?)?{
                                let obj=self.read(alpha)?;
                                if optional_bool(&obj,"m_Enabled",true)?{
                                    let go=required(self.resolve_value(alpha.cab,property(&obj,"m_GameObject")?)?,"beat alpha owner")?;
                                    b.beat_alpha.insert(go,BeatOpacity{cycles_per_measure:rate,mode:mode as u8});
                                    if let Some(alpha) = obj.get("m_alpha") {
                                        b.initial_opacity.insert(go, (number(alpha)?.clamp(0.0, 1.0) * 255.0).round_ties_even() as u8);
                                    }
                                }
                            }
                        }
                    }
                    if let Some(rows)=data.get("m_animations"){
                        for row in array(rows)?{
                            let rate = number(field(row, "BeatPerMeasure")?)?;
                            if rate > 0.0 {
                                if let Some(anim) = self.resolve_value(id.cab, field(row, "Anim")?)? {
                                    b.clip_routes.entry(anim).or_insert(ClipRoute::Beat(rate));
                                }
                            }
                        }
                    }
                },
                "SteamGearFeverSensingController"=>{
                    if let Some(rows) = data.get("m_spriteAnimators") {
                        for row in array(rows)? {
                            if let Some(anim) = self.resolve_value(id.cab, row)? {
                                if mode.is_some() { b.event_sprites.insert(anim); }
                                else { b.triggered.insert(anim); }
                            }
                        }
                    }
                    let settle = root.path[0] == "GearVex2";
                    let (start, stop) = if mode.is_some() {
                        (ClipRoute::Fever { event: FEVER_START_EVENT, settle }, ClipRoute::Fever { event: FEVER_STOP_EVENT, settle: false })
                    } else {
                        (if settle { ClipRoute::FeverRest } else { ClipRoute::Event }, ClipRoute::Event)
                    };
                    self.route_clips(&mut b, id, &data, "m_anim", None, start)?;
                    self.route_clips(&mut b, id, &data, "m_stopAnim", None, stop)?;
                    self.route_clips(&mut b, id, &data, "m_levelAnimSets", Some("m_anim"), ClipRoute::Event)?;
                    if let Some(rows) = data.get("m_levelAnimSets").filter(|_| mode.is_some()) {
                        for row in array(rows)? {
                            let Some(player) = self.resolve_value(id.cab, field(row, "m_anim")?)? else { continue; };
                            let mut variants = Vec::new();
                            for bind in array(field(row, "m_sets")?)? {
                                let level = get_int(bind, "m_feverLevel")?;
                                if (1..=6).contains(&level) {
                                    if let Some(clip) = self.resolve_value(id.cab, field(bind, "m_clip")?)? {
                                        variants.push((clip, FEVER_LEVEL_OFFSET + level as usize));
                                    }
                                }
                            }
                            b.fever_variants.insert(player, variants);
                        }
                    }
                },
                "SteamGearJudgSensingController"=>{
                    if let Some(rows)=data.get("m_typeSpriteAnims"){for row in array(rows)?{if let Some(anim)=self.resolve_value(id.cab,field(row,"SpriteAnim")?)?{b.triggered.insert(anim);}}}
                    self.route_clips(&mut b, id, &data, "m_animations", None, ClipRoute::Event)?;
                    self.route_clips(&mut b, id, &data, "m_typeAnims", Some("Anim"), ClipRoute::Event)?;
                    self.route_clips(&mut b, id, &data, "m_typeAnimSets", Some("Anim"), ClipRoute::Event)?;
                },
                "SteamGearFermionExFunction" => b.fermion_controller = Some(id),
                _=>{}
            }
        }
        b.hidden.retain(|id| !b.forced_active.contains(id));
        Ok(b)
    }
    pub(super) fn read_static_mask(&mut self,id:ObjectId)->Result<Option<StaticMask>,String>{
        let obj=self.read(id)?;
        if !optional_bool(&obj,"m_Enabled",true)?{return Ok(None);}
        let Some(sprite_id)=self.resolve_value(id.cab,property(&obj,"m_Sprite")?)?else{return Ok(None)};
        let sprite=self.decode_sprite(sprite_id,false,false)?;
        let cutoff=number(property(&obj,"m_MaskAlphaCutoff")?)?;
        let pixels=decoration::threshold_mask(&sprite.image,cutoff).map_err(|e|e.to_string())?;
        let w=f64::from(pixels.width())/sprite.pixels_per_unit;
        let h=f64::from(pixels.height())/sprite.pixels_per_unit;
        let transform=self.transform_of(id)?;let matrix=self.world_matrix(transform)?;
        let sorting_range=if optional_bool(&obj,"m_IsCustomRangeActive",false)?{
            let back=i32::try_from(optional_integer(&obj,"m_BackSortingOrder",0)?).map_err(|_|"Invalid mask back order")?;
            let front=i32::try_from(optional_integer(&obj,"m_FrontSortingOrder",0)?).map_err(|_|"Invalid mask front order")?;
            Some((back,front))
        }else{None};
        let rect=Bounds{left:-sprite.pivot[0]*w,bottom:-sprite.pivot[1]*h,right:(1.0-sprite.pivot[0])*w,top:(1.0-sprite.pivot[1])*h};
        Ok(Some(StaticMask{layer:Layer{image:Arc::new(pixels),matrix,rect,order:0,colour:[255;4],blend:Blend::Over,slice:None,clip_bottom:None},sorting_range}))
    }
    pub fn extract_idle_decorations(&mut self,root:ObjectId)->Result<(Decorations,Vec<String>),String>{
        let (source, warnings) = self.decoration_source(root, GearVariant::default())?;
        let mut baked = Decorations::new();
        for &slot in source.slots.keys() {
            if let Some(sequence) = source.bake(slot, false, None)? { baked.insert(slot, sequence); }
        }
        Ok((baked, warnings))
    }

    pub(crate) fn decoration_source(&mut self, root: ObjectId, variant: GearVariant) -> Result<(DecorationSource, Vec<String>), String> {
        let (slots, scene, warnings) = self.gear_artwork(root, None, variant, None)?;
        let GearScene { motion, masks, mask_nodes, .. } = scene;
        Ok((DecorationSource { slots, motion, masks, mask_nodes }, warnings))
    }

    pub fn extract_gear_scene(
        &mut self, root: ObjectId, mode: usize, cancelled: Option<&AtomicBool>,
    ) -> Result<(GearScene, Vec<String>), String> {
        self.extract_gear_scene_variant(root, mode, GearVariant::default(), cancelled)
    }

    pub fn extract_gear_scene_variant(
        &mut self, root: ObjectId, mode: usize, variant: GearVariant, cancelled: Option<&AtomicBool>,
    ) -> Result<(GearScene, Vec<String>), String> {
        if !matches!(mode, 4 | 5 | 6 | 8) {
            return Err("Original Gear supports 4B, 5B, 6B and 8B".into());
        }
        let (_, scene, warnings) = self.gear_artwork(root, Some(mode as i64), variant, cancelled)?;
        Ok((scene, warnings))
    }

    fn gear_artwork(
        &mut self, root: ObjectId, mode: Option<i64>, variant: GearVariant, cancelled: Option<&AtomicBool>,
    ) -> Result<(BTreeMap<Slot, SlotSource>, GearScene, Vec<String>), String> {
        let nodes=self.walk_gameobjects(root)?;
        let mut b=self.gear_bindings(nodes.first().ok_or("Empty Gear prefab")?, mode)?;
        let mut fermion = None;
        if let Some(controller) = b.fermion_controller {
            let data = self.read(controller)?;
            match self.read_fermion_sparks(controller, &data, &nodes, variant.seed, mode.is_some()) {
                Ok((effects, hidden)) => {
                    fermion = effects;
                    b.hidden.extend(hidden);
                }
                Err(error) => { b.warnings.insert(format!("Original Fermion sparks: {error}")); }
            }
        }
        let art_variants = self.read_gear_variants(&nodes, variant).unwrap_or_else(|error| {
            b.warnings.insert(format!("Original Gear variant: {error}"));
            Default::default()
        });
        for (owner, active) in art_variants.objects {
            if active {
                b.hidden.remove(&owner);
                b.forced_active.insert(owner);
            } else {
                b.forced_active.remove(&owner);
                b.hidden.insert(owner);
            }
        }
        let muse_bindings = if let Some(seed) = art_variants.muse_seed {
            match self.read_muse_dash(&nodes, mode.unwrap_or(4)) {
                Ok(muse) => {
                    b.clip_routes.remove(&muse.player);
                    b.keys.remove(&muse.player_owner);
                    for character in &muse.characters {
                        for (index, &(owner, animator)) in character.iter().enumerate() {
                            if mode.is_some() || index == 0 {
                                b.forced_active.insert(owner);
                                if mode.is_some() {
                                    b.event_sprites.insert(animator);
                                }
                            } else {
                                b.hidden.insert(owner);
                            }
                        }
                    }
                    mode.map(|_| (muse, seed))
                }
                Err(error) => {
                    b.warnings.insert(format!("Original Muse Dash character: {error}"));
                    None
                }
            }
        } else {
            None
        };
        let warning_nodes: Vec<_> = nodes.iter().map(|node| {
            mode.and_then(|_| WarningNode::from_path(&node.path))
        }).collect();
        for (node, binding) in nodes.iter().zip(&warning_nodes) {
            let Some(warning) = binding else { continue };
            for &component in &node.components {
                if self.class_id(component)? == 111 {
                    b.clip_routes.insert(component, ClipRoute::SideWarning(WARNING_EVENT_OFFSET + warning.side));
                } else if self.script_name(component)?.as_deref() == Some("SpriteAnimator") {
                    b.event_sprites.insert(component);
                }
            }
        }
        let score_text_nodes = b.score_text.iter().map(|(&node, text)| (node, text.animated_opacity.is_some())).collect();
        let motion = self.decoration_motion(&nodes, &mut b.hidden, &b.clip_routes, &b.fever_variants, &b.forced_active, &score_text_nodes, mode.is_some())?;
        let mut warning_durations = [0.0_f64; 2];
        for clip in &motion.clips {
            if let Playback::Triggered { event, .. } = clip.playback {
                if let Some(duration) = event.checked_sub(WARNING_EVENT_OFFSET)
                    .and_then(|side| warning_durations.get_mut(side))
                {
                    *duration = duration.max(clip.duration);
                }
            }
        }
        let mut channels: Vec<_> = b.channels.iter().map(|&track| KeyChannel { track, ..KeyChannel::default() }).collect();
        for clip in &motion.clips {
            if let Playback::Key { channel, phase, .. } = clip.playback {
                match phase {
                    KeyPhase::Press => channels[channel].press = clip.duration,
                    KeyPhase::Hold => channels[channel].hold = true,
                    KeyPhase::Release => channels[channel].release = clip.duration,
                }
            }
        }
        let visible = motion.potentially_visible();
        let muse_dash = muse_bindings.map(|(bindings, seed)| bindings.bind(&nodes, &visible, seed));
        let authored = motion.sample(&[], 0.0, 1.0).map_err(|error| error.to_string())?;
        let mut slots = BTreeMap::<Slot, SlotSource>::new();
        let mut art = SlotSource::default();
        let mut decoration_slots = Vec::new();
        let mut controls = HashSet::new();
        let mut speed_art = HashMap::new();
        let mut backdrops = HashMap::new();
        let mut health_sprite = None;
        let mut fog_icon = None;
        let mut score_text = Vec::new();
        let mut masks = Vec::new();
        let mut mask_nodes = Vec::new();
        let gates = nodes.iter().map(|node| b.keys.get(&node.id).copied()).collect();
        let mut sprite_cache = SpriteCache::new();
        for (index, node) in nodes.iter().enumerate() {
            if cancelled.is_some_and(|flag| flag.load(Ordering::Relaxed)) {
                return Err("Original Gear preview cancelled".into());
            }
            if !visible[index] { continue; }
            let is_control = b.keys.contains_key(&node.id) || b.score_text.contains_key(&node.id)
                || warning_nodes[index].is_some() || node.parent.is_some_and(|parent| controls.contains(&parent));
            if is_control {
                controls.insert(node.id);
            }
            if let Some(text) = b.score_text.remove(&node.id) {
                score_text.push((index, text));
            }
            for &id in &node.components{
                if self.class_id(id)?==331{
                    if let Some(mask)=self.read_static_mask(id)?{
                        masks.push(mask);
                        mask_nodes.push(index);
                    }
                }
            }
            if mode.is_none() && (node.path.len()<3 || !matches!(node.path[1].as_str(),"GearPanel"|"FgPanel")){continue;}
            let mut animators = self.sprite_animators(node, &b.beat_rates, &b.triggered, &b.event_sprites)?;
            let mut alpha=b.beat_alpha.get(&node.id).copied();
            for &renderer in &node.components{
                if b.omitted.contains(&renderer)||self.class_id(renderer)?!=212{continue;}
                let object=self.read(renderer)?;
                let fog_override = b.fog.as_ref().and_then(|fog| fog.icon)
                    .filter(|&(icon, _)| icon == renderer).map(|(_, sprite)| sprite);
                let sprite_override = fog_override.or_else(|| art_variants.sprites.get(&renderer).copied());
                let Some(mut sprite) = self.source_sprite_with_override(renderer, &object, authored[index].world, None, &mut sprite_cache, sprite_override)? else { continue };
                let source = if mode.is_some() {
                    let is_control = is_control || b.backdrops.contains_key(&renderer)
                        || b.speed_fields.contains_key(&renderer) || fog_override.is_some()
                        || b.health.as_ref().is_some_and(|gauge| gauge.renderer == renderer);
                    let slot = if is_control {
                        None
                    } else if muse_dash.as_ref().is_some_and(|muse| muse.has_pose(index)) {
                        Some(Slot::Bottom)
                    } else {
                        decoration_slot(&node.path, sprite.base.bounds())
                    };
                    decoration_slots.push(slot);
                    if let Some(&role) = b.backdrops.get(&renderer) {
                        backdrops.insert(art.layers.len(), role);
                    } else if alpha.is_some() {
                        if let Some(&initial) = b.initial_opacity.get(&node.id) {
                            sprite.base.colour[3] = initial;
                        }
                    }
                    &mut art
                } else {
                    let Some(slot) = decoration_slot(&node.path, sprite.base.bounds()) else { continue };
                    slots.entry(slot).or_default()
                };
                if let Some(&divisor) = b.speed_fields.get(&renderer) {
                    let [flip_x, flip_y] = sprite.flip;
                    speed_art.insert(source.layers.len(), self.speed_digits(renderer, &object, divisor, sprite.draw_mode, flip_x, flip_y)?);
                }
                if b.health.as_ref().is_some_and(|gauge| gauge.renderer == renderer) {
                    health_sprite = Some(source.layers.len());
                }
                if fog_override.is_some() {
                    fog_icon = Some(source.layers.len());
                }
                source.modes.push(sprite.mask);
                source.nodes.push((index, sprite.draw_mode != 0));
                source.layers.push(self.animate_sprite(sprite, animators.remove(&renderer), alpha.take(), &mut sprite_cache)?);
            }
        }
        let health = b.health.map(|gauge| gauge.bind(&nodes, &motion, health_sprite));
        let fog = b.fog.and_then(|emitter| {
            let parent = nodes.iter().position(|node| node.id == emitter.parent)?;
            Some((emitter, parent))
        });
        Ok((slots, GearScene { art, decoration_slots, motion, masks, mask_nodes, gates, channels, speed_art, backdrops, health, score_text, warning_nodes, warning_durations, fog, fog_icon, fermion, muse_dash }, b.warnings.into_iter().collect()))
    }
}
