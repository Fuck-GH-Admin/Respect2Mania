//! Interactive source-space preview of Gear and notes.
use super::demo_playback::{DemoPlayback, LeadIn, Phase, FAILURE_REPLAY_DELAY};
use super::interlude_preview::{
    paint_result, ClearPreview, CountdownPreview, InterludeCache, RESULT_REVEAL_SECONDS,
};
#[cfg(feature = "video")]
use super::media_preview::MediaPreview;
use crate::locale::tr;
use eframe::egui::{self, Color32, ColorImage, Context, Rect, TextureHandle};
use respect2mania::{
    catalog::Catalog,
    decoration::Slot,
    original_demo::{
        button_tracks, ClearEvent, ComboStreak, DemoProfile, DemoResult, FeverState, TRIGGER_TRACKS,
    },
};
use respect2mania_unity_probe::{
    prefab::{
        GearKeys, GearScene, GearVariant, HudDisplay, KeyLight, NoteColours, OriginalStage,
        PreviewEffects, SideAlarm, SideSettings, SourceTimingHud, SpriteOverlay, StageAwards,
        StageFrame, StageOverlays, TimingPreset, TimingSettings, TimingStyle, TriggerColour,
    },
    selection::{DecorationChoice, DECORATION_SLOTS},
    AssetStore,
};
use std::{
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc,
    },
    time::{Duration, Instant},
};

const FRAME_INTERVAL: Duration = Duration::from_millis(33);
const FRAME_SIZE: [usize; 2] = [768, 432];
const CLEAR_LEAD: f64 = 0.45;
#[cfg(feature = "video")]
const EYECATCH_SAMPLE_MS: f64 = 3400.0;

pub struct DemoOptions {
    profile: DemoProfile,
    show_key_guide: bool,
    show_fog: bool,
    #[cfg(feature = "video")]
    background_level: u8,
    #[cfg(feature = "video")]
    last_background_level: u8,
    interludes: Option<InterludeCache>,
}

impl Default for DemoOptions {
    fn default() -> Self {
        Self {
            profile: DemoProfile::default(),
            show_key_guide: true,
            show_fog: false,
            #[cfg(feature = "video")]
            background_level: 0,
            #[cfg(feature = "video")]
            last_background_level: 2,
            interludes: None,
        }
    }
}

#[cfg(feature = "video")]
impl DemoOptions {
    fn set_background_level(&mut self, level: u8) {
        self.background_level = level;
        if level > 0 {
            self.last_background_level = level;
        }
    }

    fn background_shortcut(&mut self, key: egui::Key) {
        let level = self.background_level;
        let next = match key {
            egui::Key::Delete if level == 0 => self.last_background_level,
            egui::Key::Delete => 0,
            egui::Key::PageUp if level > 0 => (level + 1).min(4),
            egui::Key::PageDown if level > 0 => (level - 1).max(1),
            _ => return,
        };
        self.set_background_level(next);
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct Request {
    pub aa: PathBuf,
    pub schema: String,
    pub gear: Option<String>,
    pub gear_variant: GearVariant,
    pub decorations: [DecorationChoice; 3],
    pub note: Option<String>,
    pub judgement: Option<String>,
    pub coolbomb: Option<String>,
    pub combo: Option<String>,
    pub mode: usize,
}

fn load_decoration_gears(
    work: &Request,
    store: &mut AssetStore,
    catalog: &Catalog,
    cancelled: &AtomicBool,
    warnings: &mut Vec<String>,
) -> (Vec<Slot>, Vec<(GearScene, Vec<Slot>)>) {
    let mut replaced = Vec::new();
    let mut donors = Vec::<(&str, Vec<Slot>)>::new();
    for (slot, choice) in DECORATION_SLOTS.into_iter().zip(&work.decorations) {
        let name = choice.source(work.gear.as_deref());
        if name == work.gear.as_deref() {
            continue;
        }
        replaced.push(slot);
        if let Some(name) = name {
            if let Some((_, slots)) = donors.iter_mut().find(|(donor, _)| *donor == name) {
                slots.push(slot);
            } else {
                donors.push((name, vec![slot]));
            }
        }
    }
    let mut sources = Vec::new();
    for (name, slots) in donors {
        if cancelled.load(Ordering::Relaxed) {
            break;
        }
        let source = catalog
            .get("gear")
            .and_then(|assets| assets.iter().find(|asset| asset.name == name))
            .ok_or_else(|| "Decoration Gear not found".to_owned())
            .and_then(|asset| store.load_prefab(&work.aa, asset))
            .and_then(|root| {
                store.extract_gear_scene_variant(
                    root,
                    work.mode,
                    work.gear_variant,
                    Some(cancelled),
                )
            });
        match source {
            Ok((gear, issues)) => {
                warnings.extend(issues.into_iter().map(|issue| format!("{name}: {issue}")));
                for &slot in &slots {
                    if !gear.has_decoration(slot) {
                        warnings.push(format!("{name}: no {} decoration artwork", slot.name()));
                    }
                }
                sources.push((gear, slots));
            }
            Err(error) => warnings.push(format!("{name}: {error}")),
        }
    }
    (replaced, sources)
}

enum Update {
    Ready {
        animated: bool,
        release: Duration,
        visual_duration: Duration,
        combo_duration: Duration,
        demo_durations: Option<[f64; 4]>,
        button_centers: [Option<f64>; 16],
        has_side_warnings: bool,
        has_fog: bool,
        record_key_intervals: bool,
        #[cfg(feature = "video")]
        background_start: f64,
        has_fever: bool,
        has_fever_flash: bool,
        fever_release: Duration,
        frame: ColorImage,
        warnings: Vec<String>,
    },
    Frame {
        generation: u64,
        image: ColorImage,
        demo_fever_at: Option<f64>,
        demo_result: Option<DemoResult>,
    },
    Failed(String),
}

struct FrameRequest {
    state: StageFrame,
    generation: u64,
    pauses: Arc<Vec<f64>>,
    clearing: bool,
    guide: Option<(Arc<SpriteOverlay>, f64)>,
    show_score: bool,
    awards: Option<Arc<StageAwards>>,
    timing: Option<Arc<SourceTimingHud>>,
    fog_time: Option<f64>,
    manual_combo: ComboStreak,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct FrameSelection {
    pressed: u16,
    effects_playing: bool,
    speed: u16,
    colours: NoteColours,
    demo_playing: bool,
    lead_in: bool,
    has_timing: bool,
    fog: bool,
    effects: PreviewEffects,
    fever_level: u8,
    demo_profile: DemoProfile,
}

pub struct OriginalStagePreview {
    pub request: Request,
    updates: mpsc::Receiver<Update>,
    frames: mpsc::SyncSender<FrameRequest>,
    cancelled: Arc<AtomicBool>,
    texture: Option<TextureHandle>,
    clock: Option<Instant>,
    next_frame: Instant,
    keys: GearKeys,
    mouse_track: Option<u8>,
    button_centers: [Option<f64>; 16],
    has_side_warnings: bool,
    has_fog: bool,
    fog_start: f64,
    last_sample: Option<FrameSelection>,
    demo: DemoPlayback,
    generation: u64,
    demo_durations: Option<[f64; 4]>,
    has_fever: bool,
    has_fever_flash: bool,
    fever_release: Duration,
    fever: FeverState,
    demo_fever_at: Option<f64>,
    fever_triggered: bool,
    clear_triggered: Option<ClearEvent>,
    demo_result: Option<DemoResult>,
    release: Duration,
    visual_duration: Duration,
    combo_duration: Duration,
    manual_combo: ComboStreak,
    animate_until: Instant,
    waiting: bool,
    animated: bool,
    warnings: Vec<String>,
    error: Option<String>,
    #[cfg(feature = "video")]
    background_start: f64,
    #[cfg(feature = "video")]
    background: Option<MediaPreview>,
    #[cfg(feature = "video")]
    failure: Option<MediaPreview>,
}

impl Drop for OriginalStagePreview {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }
}

impl OriginalStagePreview {
    pub fn start(
        request: Request,
        catalog: &Catalog,
        ctx: &Context,
        speed: u16,
        colours: NoteColours,
        effects: PreviewEffects,
    ) -> Option<Self> {
        let gear = request.gear.as_ref().and_then(|name| {
            catalog
                .get("gear")?
                .iter()
                .find(|asset| &asset.name == name)
                .cloned()
        });
        let note = request.note.as_ref().and_then(|name| {
            catalog
                .get("note")?
                .iter()
                .find(|asset| &asset.name == name)
                .cloned()
        });
        let judgement = request.judgement.as_ref().and_then(|name| {
            catalog
                .get("judgement")?
                .iter()
                .find(|asset| &asset.name == name)
                .cloned()
        });
        let combo = request.combo.as_ref().and_then(|name| {
            catalog
                .get("combo")?
                .iter()
                .find(|asset| &asset.name == name)
                .cloned()
        });
        let catalog = catalog.clone();
        let work = request.clone();
        let ctx = ctx.clone();
        let (send, updates) = mpsc::channel();
        let (frames, receive) = mpsc::sync_channel(1);
        let cancelled = Arc::new(AtomicBool::new(false));
        let stop = cancelled.clone();
        std::thread::spawn(move || {
            let update = |message| {
                let sent = send.send(message).is_ok();
                if sent {
                    ctx.request_repaint();
                }
                sent
            };
            let run = || -> Result<(), String> {
                let (stage, warnings, has_fever) = {
                    let mut store = AssetStore::new();
                    if !work.schema.is_empty() {
                        store.load_tpk(work.schema.as_ref())?;
                    }
                    let (gear, mut warnings) = if let Some(gear) = &gear {
                        let root = store.load_prefab(&work.aa, gear)?;
                        let (gear, warnings) = store.extract_gear_scene_variant(
                            root,
                            work.mode,
                            work.gear_variant,
                            Some(&stop),
                        )?;
                        (Some(gear), warnings)
                    } else {
                        (None, Vec::new())
                    };
                    let (replaced_slots, decoration_gears) =
                        load_decoration_gears(&work, &mut store, &catalog, &stop, &mut warnings);
                    if stop.load(Ordering::Relaxed) {
                        return Ok(());
                    }
                    let notes = if let Some(note) = &note {
                        let root = store.load_prefab(&work.aa, note)?;
                        Some(store.extract_original_note_scene(root, work.mode, Some(&stop))?)
                    } else {
                        None
                    };
                    let mut judgements = Default::default();
                    let mut coolbombs = Default::default();
                    if let Some(asset) = &judgement {
                        match store
                            .load_prefab(&work.aa, asset)
                            .and_then(|root| store.extract_source_judgements(root))
                        {
                            Ok(source) => judgements = source,
                            Err(error) => warnings.push(format!("{}: {error}", asset.name)),
                        }
                    }
                    if let Some(name) = &work.coolbomb {
                        match store
                            .load_coolbomb_prefab(&work.aa, &catalog, name)
                            .and_then(|root| store.extract_source_coolbombs(root, work.mode))
                        {
                            Ok(source) => coolbombs = source,
                            Err(error) => warnings.push(format!("{name}: {error}")),
                        }
                    }
                    let combo = combo.as_ref().and_then(|asset| {
                        match store
                            .load_prefab(&work.aa, asset)
                            .and_then(|root| store.extract_source_combo(root))
                        {
                            Ok(source) => Some(source),
                            Err(error) => {
                                warnings.push(format!("{}: {error}", asset.name));
                                None
                            }
                        }
                    });
                    let fever = match store.load_source_fever(&work.aa) {
                        Ok(fever) => fever,
                        Err(error) => {
                            warnings.push(format!("Fever: {error}"));
                            None
                        }
                    };
                    let has_fever = fever.is_some();
                    let stage = OriginalStage::new(gear, notes, work.mode)?
                        .with_decoration_gears(replaced_slots, decoration_gears)
                        .with_effects(judgements, coolbombs)
                        .with_combo(combo)
                        .with_fever(fever);
                    (stage, warnings, has_fever)
                };
                let render = |frame: StageFrame, pauses: &[f64], overlays: StageOverlays<'_>| {
                    let [width, height] = FRAME_SIZE;
                    let watch_fever = frame.demo_time.is_some() && frame.fever.level == 0;
                    let (image, fever) = stage.frame_with_overlays(
                        width as u32,
                        height as u32,
                        frame,
                        pauses,
                        overlays,
                    )?;
                    let demo_fever_at = fever
                        .transition_at
                        .filter(|_| watch_fever && fever.level != 0);
                    Ok::<_, String>((
                        ColorImage::from_rgba_unmultiplied(FRAME_SIZE, image.as_raw()),
                        demo_fever_at,
                    ))
                };
                let message = Update::Ready {
                    animated: stage.animated(),
                    release: Duration::try_from_secs_f64(
                        stage
                            .gear
                            .as_ref()
                            .map_or(0.0, GearScene::key_release_seconds),
                    )
                    .unwrap_or_default(),
                    demo_durations: stage.demo_durations(),
                    button_centers: stage.button_centers(),
                    has_side_warnings: stage.has_side_warnings(),
                    has_fog: stage.gear.as_ref().is_some_and(GearScene::has_fog),
                    record_key_intervals: stage.uses_key_intervals(),
                    #[cfg(feature = "video")]
                    background_start: stage.background_start(),
                    has_fever,
                    has_fever_flash: stage.has_fever_flash(),
                    fever_release: Duration::try_from_secs_f64(stage.fever_release_seconds())
                        .unwrap_or_default(),
                    visual_duration: Duration::try_from_secs_f64(stage.visual_duration())
                        .unwrap_or_default(),
                    combo_duration: Duration::try_from_secs_f64(stage.combo_duration())
                        .unwrap_or_default(),
                    frame: render(
                        StageFrame {
                            elapsed: 0.0,
                            demo_time: None,
                            demo_profile: DemoProfile::Mixed,
                            keys: GearKeys::default(),
                            speed_tenths: speed,
                            colours,
                            effects,
                            fever: FeverState::default(),
                        },
                        &[],
                        StageOverlays::default(),
                    )?
                    .0,
                    warnings,
                };
                if update(message) {
                    while let Ok(FrameRequest {
                        state,
                        generation,
                        pauses,
                        clearing,
                        guide,
                        show_score,
                        awards,
                        timing,
                        fog_time,
                        manual_combo,
                    }) = receive.recv()
                    {
                        if stop.load(Ordering::Relaxed) {
                            break;
                        }
                        let demo_result = clearing.then(|| {
                            stage.demo_result(state.demo_profile, state.fever.level, &pauses)
                        });
                        let (image, demo_fever_at) = render(
                            state,
                            &pauses,
                            StageOverlays {
                                guide: guide.as_ref().map(|(guide, age)| (guide.as_ref(), *age)),
                                hide_score: !show_score,
                                award: awards
                                    .as_deref()
                                    .zip(demo_result.and_then(DemoResult::clear_event)),
                                timing: timing.as_deref(),
                                fog_time,
                                manual_combo,
                            },
                        )?;
                        if !update(Update::Frame {
                            generation,
                            image,
                            demo_fever_at,
                            demo_result,
                        }) {
                            break;
                        }
                    }
                }
                Ok(())
            };
            if let Err(error) = run() {
                if !stop.load(Ordering::Relaxed) {
                    update(Update::Failed(error));
                }
            }
        });
        Some(Self {
            request,
            updates,
            frames,
            cancelled,
            texture: None,
            clock: None,
            next_frame: Instant::now(),
            keys: GearKeys::default(),
            mouse_track: None,
            button_centers: [None; 16],
            has_side_warnings: false,
            has_fog: false,
            fog_start: 0.0,
            last_sample: None,
            demo: DemoPlayback::default(),
            generation: 0,
            demo_durations: None,
            has_fever: false,
            has_fever_flash: false,
            fever_release: Duration::ZERO,
            fever: FeverState::default(),
            demo_fever_at: None,
            fever_triggered: false,
            clear_triggered: None,
            demo_result: None,
            release: Duration::ZERO,
            visual_duration: Duration::ZERO,
            combo_duration: Duration::ZERO,
            manual_combo: ComboStreak::default(),
            animate_until: Instant::now(),
            waiting: false,
            animated: false,
            warnings: Vec::new(),
            error: None,
            #[cfg(feature = "video")]
            background_start: 0.0,
            #[cfg(feature = "video")]
            background: None,
            #[cfg(feature = "video")]
            failure: None,
        })
    }

    pub fn take_fever_trigger(&mut self) -> bool {
        std::mem::take(&mut self.fever_triggered)
    }

    pub fn take_clear_trigger(&mut self) -> Option<ClearEvent> {
        self.clear_triggered.take()
    }

    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        speed: u16,
        colours: &mut NoteColours,
        effects: &mut PreviewEffects,
        options: &mut DemoOptions,
    ) {
        let now = Instant::now();
        while let Ok(update) = self.updates.try_recv() {
            match update {
                Update::Ready {
                    animated,
                    release,
                    visual_duration,
                    combo_duration,
                    demo_durations,
                    button_centers,
                    has_side_warnings,
                    has_fog,
                    record_key_intervals,
                    #[cfg(feature = "video")]
                    background_start,
                    has_fever,
                    has_fever_flash,
                    fever_release,
                    frame,
                    warnings,
                } => {
                    self.animated = animated;
                    self.release = release;
                    self.visual_duration = visual_duration.max(combo_duration);
                    self.combo_duration = combo_duration;
                    self.demo_durations = demo_durations;
                    self.button_centers = button_centers;
                    self.has_side_warnings = has_side_warnings;
                    self.has_fog = has_fog;
                    if record_key_intervals {
                        self.keys.record_intervals();
                    }
                    #[cfg(feature = "video")]
                    {
                        self.background_start = background_start;
                    }
                    self.has_fever = has_fever;
                    self.has_fever_flash = has_fever_flash;
                    self.fever_release = fever_release;
                    self.warnings = warnings;
                    self.clock = Some(now);
                    self.texture = Some(ui.ctx().load_texture(
                        "Original DJMAX stage",
                        frame,
                        egui::TextureOptions::LINEAR,
                    ));
                }
                Update::Frame {
                    generation,
                    image,
                    demo_fever_at,
                    demo_result,
                } => {
                    self.waiting = false;
                    if generation != self.generation {
                        continue;
                    }
                    if let Some(texture) = &mut self.texture {
                        texture.set(image, egui::TextureOptions::LINEAR);
                    }
                    if let Some(result) = demo_result {
                        if self.demo_result.is_none() {
                            self.clear_triggered = result.clear_event();
                        }
                        self.demo_result = Some(result);
                    }
                    if let Some((time, when)) = self.demo.position(now).zip(demo_fever_at) {
                        let age = time - when;
                        if self.demo_fever_at != Some(when) && (0.0..0.2).contains(&age) {
                            self.fever_triggered =
                                matches!(self.demo.phase, Some(Phase::Playing { .. }));
                        }
                        self.demo_fever_at = Some(when);
                    }
                }
                Update::Failed(error) => {
                    self.error = Some(error);
                    self.clock = None;
                }
            }
        }

        if self.clock.is_some() {
            if options
                .interludes
                .as_ref()
                .is_none_or(|cache| !cache.matches(&self.request.aa, &self.request.schema))
            {
                options.interludes = Some(InterludeCache::load(
                    ui.ctx(),
                    &self.request.aa,
                    &self.request.schema,
                ));
            }
            if let Some(cache) = &mut options.interludes {
                cache.poll(ui.ctx());
                if let Some(result) = self.demo_result {
                    cache.prepare_rank(ui.ctx(), result.grade());
                }
            }
        }
        let stage_id = ui.make_persistent_id("DJMAX demo stage");
        let was_playing = self.demo.phase.is_some();
        self.controls(ui, now, colours, options, &mut effects.key_light, stage_id);
        if !was_playing && self.demo.phase.is_some() {
            ui.memory_mut(|memory| memory.request_focus(stage_id));
        }
        if self.request.judgement.is_some() {
            hud_controls(
                ui,
                tr("Judgement", "判定"),
                &mut effects.judgement,
                &mut effects.judgement_position,
                -2..=12,
            );
        }
        if !self.combo_duration.is_zero() {
            hud_controls(
                ui,
                tr("Combo", "连击"),
                &mut effects.combo,
                &mut effects.combo_position,
                -14..=2,
            );
        }
        if self.has_fever {
            hud_controls(
                ui,
                tr("Fever HUD", "Fever 位置"),
                &mut effects.fever,
                &mut effects.fever_position,
                -5..=9,
            );
        }
        if self.has_side_warnings {
            side_warning_controls(ui, &mut effects.side_display);
        }
        if options
            .interludes
            .as_ref()
            .and_then(InterludeCache::timing)
            .is_some()
        {
            timing_controls(ui, &mut effects.timing);
        }
        #[cfg(feature = "video")]
        {
            if ui.is_enabled() && self.demo.phase.is_some() && ui.memory(|memory| memory.has_focus(stage_id)) {
                if let Some(key) = ui.input_mut(|input| {
                    [egui::Key::Delete, egui::Key::PageUp, egui::Key::PageDown]
                        .into_iter()
                        .find(|&key| input.consume_key(egui::Modifiers::NONE, key))
                }) {
                    options.background_shortcut(key);
                }
            }
            self.media_controls(ui, effects, options, now);
        }
        self.begin_demo(now, options);
        let timing = options.interludes.as_ref().and_then(InterludeCache::timing);
        let sense = if self.demo.phase.is_none() {
            egui::Sense::click_and_drag()
        } else {
            egui::Sense::hover()
        };
        let (rect, _) = ui.allocate_exact_size(ui.available_size(), sense);
        if self.demo.phase.is_some() {
            let stage = ui.interact(rect, stage_id, egui::Sense::click());
            if stage.clicked() {
                stage.request_focus();
            }
        }
        let painter = ui.painter_at(rect);
        self.paint_stage(&painter, rect, options, now);
        if let Some(text) = self.error.as_deref().or_else(|| {
            self.texture
                .is_none()
                .then_some(tr("Loading original stage…", "正在加载原版舞台…"))
        }) {
            painter.text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                text,
                egui::FontId::proportional(14.0),
                Color32::LIGHT_GRAY,
            );
        }
        if !self.warnings.is_empty() {
            let badge = Rect::from_min_size(rect.left_top(), egui::vec2(150.0, 20.0));
            ui.put(
                badge,
                egui::Label::new(tr("Variant details", "素材变体说明")),
            )
            .on_hover_text(self.warnings.join("\n"));
        }

        let Some(clock) = self.clock else { return };
        let keys =
            respect2mania::practice::key_labels(self.request.mode).expect("supported Gear mode");
        let tracks = button_tracks(self.request.mode).expect("supported mode");
        let mut demo_time = self.demo.position(now);
        let clear_lead = self.clear_lead(options);
        let clearing = matches!(self.demo.phase, Some(Phase::Clearing { .. }));
        if let Some(Phase::Clearing { position, since }) = self.demo.phase {
            let age = now.saturating_duration_since(since).as_secs_f64();
            demo_time = Some(position + age.min(clear_lead));
        }
        let lead = self.demo.lead_in(now);
        let guide = lead.as_ref().and_then(|lead| lead.guide).and_then(|age| {
            options
                .interludes
                .as_ref()?
                .opening()?
                .guides
                .get(&self.request.mode)
                .map(|guide| (Arc::clone(guide), age))
        });
        let pointer_hit = self.pointer_hit(ui, rect, tracks);
        let down =
            if !ui.is_enabled() || self.demo.phase.is_some() || ui.ctx().wants_keyboard_input() {
                0
            } else {
                ui.input(|input| {
                    if !input.focused {
                        return 0;
                    }
                    keys.iter()
                        .zip(tracks)
                        .filter_map(|(key, &track)| {
                            super::label_key(key)
                                .filter(|&key| input.key_down(key))
                                .map(|_| 1u16 << track)
                        })
                        .fold(0, |mask, track| mask | track)
                })
            };
        let down = down | self.mouse_track.map_or(0, |track| 1 << track);
        let previous = self.keys.pressed();
        let elapsed = (now - clock).as_secs_f64();
        let fog_time = if self.has_fog && options.show_fog {
            demo_time
                .or_else(|| self.demo.phase.is_none().then_some(elapsed))
                .map(|time| (time - self.fog_start).max(0.0))
        } else {
            None
        };
        self.keys.set(down, elapsed);
        let clicked_track = pointer_hit.as_ref().map_or(0, |hit| 1 << hit.track);
        let pressed_keys = (down & !previous & !clicked_track).count_ones();
        let combo_duration = self.combo_duration.as_secs_f64();
        for _ in 0..pressed_keys {
            self.manual_combo.hit(elapsed, 100, self.fever.level, combo_duration);
        }
        if let Some(hit) = pointer_hit {
            self.keys
                .report_hit(hit.track, elapsed, hit.grade, hit.offset);
            self.manual_combo.hit(elapsed, hit.grade, self.fever.level, combo_duration);
            self.refresh_frame();
        }
        if down & !previous != 0 || pointer_hit.is_some() {
            let timing_duration = timing
                .filter(|_| effects.timing.style != TimingStyle::Off)
                .map_or(Duration::ZERO, |hud| {
                    Duration::from_secs_f64(hud.duration())
                });
            self.animate_until = self.animate_until.max(
                now.checked_add(self.visual_duration.max(timing_duration))
                    .unwrap_or(now),
            );
        }
        if previous & !down != 0 {
            self.animate_until = self
                .animate_until
                .max(now.checked_add(self.release).unwrap_or(now));
        }
        let sample = FrameSelection {
            pressed: down,
            effects_playing: now < self.animate_until,
            speed,
            colours: *colours,
            demo_playing: demo_time.is_some(),
            lead_in: lead.is_some(),
            has_timing: timing.is_some(),
            fog: fog_time.is_some(),
            effects: *effects,
            fever_level: self.fever.level,
            demo_profile: options.profile,
        };
        let playing = match self.demo.phase {
            Some(Phase::Playing { .. }) => true,
            Some(Phase::LeadIn { .. }) => guide.is_some(),
            Some(Phase::Clearing { since, .. }) => {
                now.saturating_duration_since(since).as_secs_f64() < clear_lead
            }
            Some(_) => false,
            None => {
                self.animated
                    || sample.fog
                    || sample.pressed != 0
                    || sample.effects_playing
                    || sample.fever_level > 0
            }
        };
        if self.waiting || ui.input(|input| input.viewport().minimized == Some(true)) {
            return;
        }
        if Some(sample) != self.last_sample || (playing && now >= self.next_frame) {
            let frame = StageFrame {
                elapsed,
                demo_time,
                demo_profile: options.profile,
                keys: self.keys.clone(),
                speed_tenths: speed,
                colours: *colours,
                effects: *effects,
                fever: self.fever,
            };
            let awards = options
                .interludes
                .as_ref()
                .and_then(InterludeCache::awards)
                .filter(|_| clearing)
                .cloned();
            if self
                .frames
                .try_send(FrameRequest {
                    state: frame,
                    generation: self.generation,
                    pauses: self.demo.pauses.clone(),
                    clearing,
                    guide,
                    show_score: lead.is_none(),
                    awards,
                    timing: timing.cloned(),
                    fog_time,
                    manual_combo: self.manual_combo,
                })
                .is_err()
            {
                self.error = Some("Original stage preview worker exited".into());
                self.clock = None;
                return;
            }
            self.waiting = true;
            self.next_frame = now + FRAME_INTERVAL;
            self.last_sample = Some(sample);
        }
        if playing {
            ui.ctx()
                .request_repaint_after(self.next_frame.saturating_duration_since(now));
        }
    }

    fn pointer_hit(&mut self, ui: &egui::Ui, rect: Rect, tracks: &[u8]) -> Option<PointerHit> {
        use egui::PointerButton::{Primary, Secondary};
        if !ui.is_enabled() {
            self.mouse_track = None;
            return None;
        }
        let (position, held, left, right, mods) = ui.input(|input| {
            (
                input.pointer.interact_pos(),
                input.pointer.button_down(Primary),
                input.pointer.button_pressed(Primary),
                input.pointer.button_pressed(Secondary),
                input.modifiers,
            )
        });
        if self.demo.phase.is_some() || !held || right {
            self.mouse_track = None;
        }
        if self.demo.phase.is_some() || !(left || right) {
            return None;
        }

        let field = stage_field(rect);
        let position = position.filter(|&position| field.contains(position))?;
        if field.width() <= 0.0 {
            return None;
        }
        let x = f64::from((position.x - field.center().x) / field.width()) * 1920.0;
        let candidates = if self.request.mode == 8 {
            if mods.ctrl {
                &TRIGGER_TRACKS[..]
            } else {
                &tracks[1..tracks.len() - 1]
            }
        } else {
            tracks
        };
        let (track, _) = candidates
            .iter()
            .filter_map(|&track| {
                self.button_centers[usize::from(track)].map(|center| (track, (x - center).abs()))
            })
            .min_by(|(_, a), (_, b)| a.total_cmp(b))?;
        if right {
            return Some(PointerHit {
                track,
                grade: 0,
                offset: None,
            });
        }
        self.mouse_track = held.then_some(track);
        let offset = mods.shift.then_some(if x < 0.0 { -2.5 } else { 2.5 });
        Some(PointerHit {
            track,
            grade: if offset.is_some() { 80 } else { 100 },
            offset,
        })
    }

    fn controls(
        &mut self,
        ui: &mut egui::Ui,
        now: Instant,
        colours: &mut NoteColours,
        options: &mut DemoOptions,
        key_light: &mut KeyLight,
        stage_id: egui::Id,
    ) {
        let clear_lead = self.clear_lead(options);
        let profile = &mut options.profile;
        let duration = self
            .demo_durations
            .map(|durations| durations[*profile as usize]);
        if let Some(duration) = duration {
            if self
                .demo
                .advance(now, duration, *profile == DemoProfile::Failure)
            {
                self.refresh_frame();
            }
        }
        ui.horizontal_wrapped(|ui| {
            let active = self.demo.phase.is_some();
            let label = if active {
                tr("Stop demo", "停止演示")
            } else {
                tr("Play demo", "打歌演示")
            };
            if ui
                .add_enabled(
                    duration.is_some() && self.error.is_none(),
                    egui::Button::new(label),
                )
                .clicked()
            {
                if active {
                    self.stop_demo();
                } else {
                    self.start_demo();
                }
            }
            if duration.is_some() {
                let before = *profile;
                let names = [
                    tr("Mixed", "综合演示"),
                    tr("Max combo", "全连"),
                    tr("Perfect", "全准"),
                    tr("Failure", "失败"),
                ];
                egui::ComboBox::from_id_salt("DJMAX demo scenario")
                    .selected_text(names[*profile as usize])
                    .show_ui(ui, |ui| {
                        for (choice, name) in DemoProfile::ALL.into_iter().zip(names) {
                            ui.selectable_value(profile, choice, name);
                        }
                    });
                if *profile != before && self.demo.phase.is_some() {
                    self.start_demo();
                }
            }
            match self.demo.phase {
                Some(Phase::Failed { since, .. }) => {
                    self.replay_control(ui, now, since, FAILURE_REPLAY_DELAY);
                }
                Some(Phase::Clearing { since, .. }) => {
                    let intro = options.interludes.as_ref().and_then(InterludeCache::clear);
                    let reveal = intro
                        .zip(self.demo_result)
                        .map_or(RESULT_REVEAL_SECONDS, |(intro, result)| {
                            intro.rank_start(result)
                        });
                    let delay = clear_lead + intro.map_or(0.0, ClearPreview::duration) + reveal;
                    self.replay_control(ui, now, since, Duration::from_secs_f64(delay));
                }
                Some(Phase::Preparing) => {
                    ui.spinner();
                }
                Some(Phase::LeadIn { .. }) => {}
                Some(phase) => {
                    let label = match phase {
                        Phase::Playing { .. } => tr("Pause", "暂停"),
                        Phase::Paused { .. } => tr("Resume", "继续"),
                        Phase::Resuming { .. } => tr("Cancel resume", "取消继续"),
                        _ => unreachable!(),
                    };
                    let key = ui.is_enabled()
                        && (ui.memory(|memory| memory.has_focus(stage_id))
                            || !ui.ctx().wants_keyboard_input())
                        && ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
                    let waiting = matches!(phase, Phase::Paused { .. })
                        && options
                            .interludes
                            .as_ref()
                            .is_some_and(InterludeCache::pending);
                    let pressed =
                        ui.add_enabled(!waiting, egui::Button::new(label)).clicked() || key;
                    let countdown = options
                        .interludes
                        .as_ref()
                        .and_then(InterludeCache::countdown)
                        .map_or(Duration::ZERO, CountdownPreview::duration);
                    if !waiting && pressed && self.demo.toggle_pause(now, countdown) {
                        self.refresh_frame();
                    }
                    if waiting {
                        ui.spinner();
                    }
                }
                None => {}
            }
            ui.add_enabled(
                self.demo.phase.is_none(),
                egui::Checkbox::new(&mut options.show_key_guide, tr("Key guide", "开场键位提示")),
            );
            if self.demo.phase.is_none() && self.has_fever {
                let caption = match self.fever.level {
                    0 => "Fever".to_owned(),
                    6 => tr("Fever ×5 flash", "Fever ×5 闪光").to_owned(),
                    level => format!("Fever ×{level}"),
                };
                if ui
                    .button(caption)
                    .on_hover_text(tr(
                        "Click to cycle the preview multiplier",
                        "点击切换 Fever 倍率",
                    ))
                    .clicked()
                {
                    if let Some(clock) = self.clock {
                        let level = match self.fever.level {
                            0 => 2,
                            5 if !self.has_fever_flash => 0,
                            6 => 0,
                            level => level + 1,
                        };
                        self.fever.select(level, (now - clock).as_secs_f64());
                        self.fever_triggered = level != 0;
                        self.animate_until = self.animate_until.max(now + self.fever_release);
                    }
                }
            }
            if let Some(note) = &self.request.note {
                ui.small(respect2mania::layout::component_name("note", note));
            }
            ui.label(tr("Side notes", "侧轨颜色"));
            ui.color_edit_button_srgb(&mut colours.side);
            if self.request.gear.is_some() {
                key_light_controls(ui, key_light);
            }
            if self.has_fog
                && ui
                    .checkbox(&mut options.show_fog, tr("FOG", "雾效"))
                    .changed()
            {
                self.fog_start = self.demo.position(now).unwrap_or_else(|| {
                    if self.demo.phase.is_some() {
                        0.0
                    } else {
                        self.clock.map_or(0.0, |clock| {
                            now.saturating_duration_since(clock).as_secs_f64()
                        })
                    }
                });
                self.refresh_frame();
            }
            if self.request.mode == 8 {
                use TriggerColour::*;
                let label = match colours.trigger {
                    Red => tr("Red", "红色"),
                    Green => tr("Green", "绿色"),
                    Blue => tr("Blue", "蓝色"),
                    Yellow => tr("Yellow", "黄色"),
                    Custom(_) => tr("Custom", "自定义"),
                };
                egui::ComboBox::from_label(tr("L/R colour", "L／R 颜色"))
                    .selected_text(label)
                    .show_ui(ui, |ui| {
                        for (value, label) in [
                            (Red, tr("Red", "红色")),
                            (Green, tr("Green", "绿色")),
                            (Blue, tr("Blue", "蓝色")),
                            (Yellow, tr("Yellow", "黄色")),
                        ] {
                            ui.selectable_value(&mut colours.trigger, value, label);
                        }
                        if ui
                            .selectable_label(
                                matches!(colours.trigger, Custom(_)),
                                tr("Custom", "自定义"),
                            )
                            .clicked()
                            && !matches!(colours.trigger, Custom(_))
                        {
                            colours.trigger = Custom([255, 65, 144]);
                        }
                    });
                if let Custom(colour) = &mut colours.trigger {
                    ui.color_edit_button_srgb(colour);
                }
            }
        });
    }

    fn refresh_frame(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.last_sample = None;
    }

    fn replay_control(&mut self, ui: &mut egui::Ui, now: Instant, since: Instant, delay: Duration) {
        let remaining = delay.saturating_sub(now.saturating_duration_since(since));
        if !remaining.is_zero() {
            ui.ctx().request_repaint_after(remaining);
        }
        if ui
            .add_enabled(
                remaining.is_zero(),
                egui::Button::new(tr("Replay demo", "重播")),
            )
            .clicked()
        {
            self.start_demo();
        }
    }

    fn start_demo(&mut self) {
        self.stop_demo();
        self.fog_start = 0.0;
        self.demo.prepare();
    }

    fn begin_demo(&mut self, now: Instant, options: &DemoOptions) {
        if !matches!(self.demo.phase, Some(Phase::Preparing))
            || options
                .interludes
                .as_ref()
                .is_some_and(InterludeCache::pending)
        {
            return;
        }
        let opening = options
            .interludes
            .as_ref()
            .and_then(InterludeCache::opening);
        let guide = opening
            .filter(|_| options.show_key_guide)
            .and_then(|opening| opening.guides.get(&self.request.mode))
            .map_or(0.0, |guide| guide.duration());
        let timing = LeadIn {
            guide,
            ..LeadIn::default()
        };
        #[cfg(feature = "video")]
        let timing = if let Some(eyecatch) = opening
            .and_then(|opening| opening.eyecatch.as_ref())
            .filter(|_| options.background_level > 0)
        {
            match &self.background {
                Some(video) if video.texture().is_some() => LeadIn {
                    eyecatch: eyecatch.duration(),
                    ..timing
                },
                Some(video) if video.error().is_some() => timing,
                _ => return,
            }
        } else {
            timing
        };
        self.demo.start(now, timing);
        self.refresh_frame();
    }

    fn stop_demo(&mut self) {
        self.demo.stop();
        self.manual_combo = ComboStreak::default();
        self.fog_start = self
            .clock
            .map_or(0.0, |clock| clock.elapsed().as_secs_f64());
        self.refresh_frame();
        self.demo_fever_at = None;
        self.fever_triggered = false;
        self.clear_triggered = None;
        self.demo_result = None;
        #[cfg(feature = "video")]
        {
            self.background = None;
            self.failure = None;
        }
    }

    fn clear_lead(&self, options: &DemoOptions) -> f64 {
        self.demo_result
            .and_then(DemoResult::clear_event)
            .zip(options.interludes.as_ref().and_then(InterludeCache::awards))
            .and_then(|(event, awards)| awards.duration(event))
            .unwrap_or(CLEAR_LEAD)
    }

    fn paint_stage(
        &self,
        painter: &egui::Painter,
        rect: Rect,
        options: &DemoOptions,
        now: Instant,
    ) {
        painter.rect_filled(rect, 0.0, Color32::from_rgb(16, 19, 28));
        let field = stage_field(rect);
        painter.rect_filled(field, 0.0, Color32::from_rgb(12, 16, 26));
        let paint =
            |texture, color| super::export_preview::paint(painter, texture, field, false, color);
        let opening = options
            .interludes
            .as_ref()
            .and_then(InterludeCache::opening);
        let lead = self.demo.lead_in(now);
        if lead.is_some() {
            painter.rect_filled(field, 0.0, Color32::BLACK);
            painter.ctx().request_repaint_after(FRAME_INTERVAL);
        }
        #[cfg(feature = "video")]
        let card = lead
            .as_ref()
            .and_then(|lead| lead.eyecatch)
            .zip(opening.and_then(|opening| opening.eyecatch.as_ref()))
            .zip(self.background.as_ref().and_then(MediaPreview::texture));
        #[cfg(feature = "video")]
        if let Some((((time, opacity), eyecatch), video)) =
            card.filter(|(((_, opacity), _), _)| *opacity >= 1.0)
        {
            eyecatch.paint(painter, field, video, time, opacity);
            return;
        }
        if let Some(Phase::Clearing { since, .. }) = self.demo.phase {
            let age = now.saturating_duration_since(since).as_secs_f64() - self.clear_lead(options);
            if age >= 0.0 && self.demo_result.is_some() {
                #[cfg(feature = "video")]
                if let Some(texture) = self.background.as_ref().and_then(MediaPreview::texture) {
                    let brightness =
                        (f32::from(options.background_level) * 0.45 * 255.0 / 4.0) as u8;
                    paint(texture, Color32::from_gray(brightness));
                }
                let cache = options.interludes.as_ref();
                let intro = cache.and_then(InterludeCache::clear);
                let duration = intro.map_or(0.0, ClearPreview::duration);
                let mut moving = age < duration + RESULT_REVEAL_SECONDS;
                if let Some(intro) = intro.filter(|_| age < duration) {
                    intro.paint_intro(painter, field, age);
                } else if let Some(result) = self.demo_result {
                    let rank = cache.and_then(|cache| cache.rank(result.grade()));
                    let reveal =
                        intro.map_or(RESULT_REVEAL_SECONDS, |intro| intro.rank_start(result));
                    paint_result(painter, field, intro, rank, result, age - duration);
                    let accent_duration = intro.map_or(0.0, |intro| intro.accent_duration(result));
                    moving = rank.is_some() || age < duration + reveal + accent_duration;
                }
                if moving
                    && painter
                        .ctx()
                        .input(|input| input.viewport().minimized != Some(true))
                {
                    painter.ctx().request_repaint_after(FRAME_INTERVAL);
                }
                return;
            }
            painter.ctx().request_repaint_after(FRAME_INTERVAL);
        }
        #[cfg(feature = "video")]
        {
            if let Some(Phase::Failed { .. }) = self.demo.phase {
                if let Some(failure) = &self.failure {
                    if let Some(texture) = failure.texture() {
                        paint(texture, Color32::WHITE);
                    } else {
                        let label = if failure.error().is_some() {
                            tr("Failure video unavailable", "失败动画无法播放")
                        } else {
                            tr("Loading failure video…", "正在加载失败动画…")
                        };
                        painter.text(
                            field.center(),
                            egui::Align2::CENTER_CENTER,
                            label,
                            egui::FontId::proportional(14.0),
                            Color32::LIGHT_GRAY,
                        );
                    }
                    return;
                }
            }
            if options.background_level > 0 {
                if let Some(position) = self.demo.position(now) {
                    painter.rect_filled(field, 0.0, Color32::BLACK);
                    if position >= self.background_start {
                        if let Some(texture) =
                            self.background.as_ref().and_then(MediaPreview::texture)
                        {
                            let fade = match self.demo.phase {
                                Some(Phase::Clearing { since, .. }) => {
                                    1.0 - (now.saturating_duration_since(since).as_secs_f64() / 0.9)
                                        .min(1.0)
                                }
                                _ => 1.0,
                            };
                            let brightness =
                                (f64::from(options.background_level) * 255.0 * fade / 4.0) as u8;
                            paint(texture, Color32::from_gray(brightness));
                        }
                    }
                }
            }
        }
        #[cfg(feature = "video")]
        let background_off = options.background_level == 0;
        #[cfg(not(feature = "video"))]
        let background_off = true;
        if lead.is_none() && background_off && self.demo.position(now).is_some() {
            if let Some(texture) = opening.and_then(|opening| opening.background.as_ref()) {
                paint(texture, Color32::WHITE);
            }
        }
        if let Some(texture) = &self.texture {
            paint(texture, Color32::WHITE);
        }
        #[cfg(feature = "video")]
        if let Some((((time, opacity), eyecatch), video)) = card {
            eyecatch.paint(painter, field, video, time, opacity);
        }
        if let Some(Phase::Resuming { since, .. }) = self.demo.phase {
            if let Some(countdown) = options
                .interludes
                .as_ref()
                .and_then(InterludeCache::countdown)
            {
                countdown.paint(
                    painter,
                    field,
                    now.saturating_duration_since(since).as_secs_f64(),
                );
                painter.ctx().request_repaint_after(FRAME_INTERVAL);
                return;
            }
        }
        let message = match self.demo.phase {
            Some(Phase::Paused { .. } | Phase::Resuming { .. }) => Some(tr("Paused", "已暂停")),
            Some(Phase::Failed { .. }) => Some(tr("Stage failed", "演示失败")),
            _ => None,
        };
        if let Some(message) = message {
            painter.rect_filled(field, 0.0, Color32::from_rgba_unmultiplied(12, 16, 26, 150));
            painter.text(
                field.center(),
                egui::Align2::CENTER_CENTER,
                message,
                egui::FontId::proportional(14.0),
                Color32::WHITE,
            );
        }
    }

    #[cfg(feature = "video")]
    fn media_controls(
        &mut self,
        ui: &mut egui::Ui,
        effects: &mut PreviewEffects,
        options: &mut DemoOptions,
        now: Instant,
    ) {
        ui.horizontal_wrapped(|ui| {
            let labels = [tr("Off", "关闭"), "1/4", "2/4", "3/4", "4/4"];
            egui::ComboBox::from_label("BGA")
                .selected_text(labels[usize::from(options.background_level)])
                .show_ui(ui, |ui| {
                    for (level, label) in labels.into_iter().enumerate() {
                        if ui.selectable_label(options.background_level == level as u8, label).clicked() {
                            options.set_background_level(level as u8);
                        }
                    }
                })
                .response.on_hover_text(tr(
                    "During the demo, focus the stage and press Delete to toggle BGA or Page Up / Page Down to adjust brightness.",
                    "演示时将焦点放到舞台，按 Delete 开关 BGA，按 Page Up／Page Down 调整亮度。",
                ));
            ui.add(
                egui::DragValue::new(&mut effects.gear_transparency)
                    .range(0..=100)
                    .suffix(tr("% Gear transparency", "% Gear 透过率")),
            );
            let media_error = self
                .background
                .as_ref()
                .and_then(MediaPreview::error)
                .or_else(|| self.failure.as_ref().and_then(MediaPreview::error));
            if let Some(error) = media_error {
                ui.label(tr("Video unavailable", "视频无法播放"))
                    .on_hover_text(error);
            }
        });

        use respect2mania_unity_probe::stage_video::StageVideo;
        if self.demo.phase.is_none() {
            self.background = None;
            self.failure = None;
            return;
        }
        let position = self.demo.position(now).unwrap_or(0.0);
        let request = &self.request;
        let preload = |kind, audio| {
            MediaPreview::preload(
                ui.ctx().clone(),
                request.aa.clone(),
                (!request.schema.is_empty()).then(|| PathBuf::from(&request.schema)),
                kind,
                audio,
            )
        };

        if options.profile == DemoProfile::Failure {
            self.failure
                .get_or_insert_with(|| preload(StageVideo::Failure, true));
        }
        if matches!(self.demo.phase, Some(Phase::Failed { .. })) {
            self.background = None;
            if let Some(failure) = &mut self.failure {
                failure.activate();
                failure.advance(ui.ctx(), now);
            }
        } else if options.background_level > 0 {
            let blur_result = matches!(self.demo.phase, Some(Phase::Clearing { since, .. })
                if now.saturating_duration_since(since).as_secs_f64() >= self.clear_lead(options));
            let background = self
                .background
                .get_or_insert_with(|| preload(StageVideo::Background, false));
            if matches!(self.demo.phase, Some(Phase::Preparing))
                && options
                    .interludes
                    .as_ref()
                    .is_some_and(InterludeCache::pending)
            {
                return;
            }
            let preparing_card = matches!(self.demo.phase, Some(Phase::Preparing))
                && options
                    .interludes
                    .as_ref()
                    .and_then(InterludeCache::opening)
                    .and_then(|opening| opening.eyecatch.as_ref())
                    .is_some();
            let playing_card = self
                .demo
                .lead_in(now)
                .is_some_and(|lead| lead.eyecatch.is_some());
            let sample_ms = if preparing_card || playing_card {
                EYECATCH_SAMPLE_MS
            } else {
                (position - self.background_start).max(0.0) * 1000.0
            };
            background.follow_chart(ui.ctx(), now, sample_ms, blur_result);
        } else {
            self.background = None;
        }
    }
}

#[derive(Clone, Copy)]
struct PointerHit {
    track: u8,
    grade: u8,
    offset: Option<f64>,
}

fn stage_field(rect: Rect) -> Rect {
    let size = egui::vec2(FRAME_SIZE[0] as f32, FRAME_SIZE[1] as f32);
    let scale = (rect.width() / size.x).min(rect.height() / size.y);
    Rect::from_center_size(rect.center(), size * scale)
}

fn key_light_controls(ui: &mut egui::Ui, value: &mut KeyLight) {
    use KeyLight::{Full, Half, Off, Quarter};
    let labels = [
        (Full, tr("Full", "全高")),
        (Half, tr("Half", "半高")),
        (Quarter, tr("Quarter", "四分之一")),
        (Off, tr("Off", "关闭")),
    ];
    let label = labels
        .iter()
        .find(|(choice, _)| choice == value)
        .map_or(tr("Full", "全高"), |(_, label)| label);
    egui::ComboBox::from_label(tr("Key light", "键光"))
        .selected_text(label)
        .show_ui(ui, |ui| {
            for (choice, label) in labels {
                ui.selectable_value(value, choice, label);
            }
        });
}

fn side_warning_controls(ui: &mut egui::Ui, settings: &mut SideSettings) {
    let choices = [
        (SideAlarm::Full, tr("Panel and light", "面板和灯光")),
        (SideAlarm::Panel, tr("Panel only", "仅面板")),
        (SideAlarm::Light, tr("Light only", "仅灯光")),
        (SideAlarm::Off, tr("Off", "关闭")),
    ];
    ui.horizontal(|ui| {
        let caption = choices
            .iter()
            .find(|(alarm, _)| *alarm == settings.alarm)
            .map(|(_, caption)| *caption)
            .unwrap_or(tr("Off", "关闭"));
        egui::ComboBox::from_label(tr("Side warnings", "侧轨警示"))
            .selected_text(caption)
            .show_ui(ui, |ui| {
                for (alarm, label) in choices {
                    ui.selectable_value(&mut settings.alarm, alarm, label);
                }
            });
        ui.add_enabled(
            matches!(settings.alarm, SideAlarm::Full | SideAlarm::Panel),
            egui::DragValue::new(&mut settings.panel_position)
                .range(-4..=6)
                .prefix(tr("Position ", "位置 ")),
        );
    });
}

fn timing_controls(ui: &mut egui::Ui, settings: &mut TimingSettings) {
    let styles = [
        (TimingStyle::Both, tr("Indicator and text", "判定条和文字")),
        (TimingStyle::Indicator, tr("Indicator", "判定条")),
        (TimingStyle::Text, tr("Text", "文字")),
        (TimingStyle::Off, tr("Off", "关闭")),
        (
            TimingStyle::BothBack,
            tr("Indicator and text behind notes", "判定条和文字后置"),
        ),
        (
            TimingStyle::IndicatorBack,
            tr("Indicator behind notes", "判定条后置"),
        ),
        (TimingStyle::TextBack, tr("Text behind notes", "文字后置")),
    ];
    ui.horizontal_wrapped(|ui| {
        let caption = styles
            .iter()
            .find(|(style, _)| *style == settings.style)
            .map(|(_, caption)| *caption)
            .unwrap_or(tr("Off", "关闭"));
        egui::ComboBox::from_label(tr("Timing", "判定时机"))
            .selected_text(caption)
            .show_ui(ui, |ui| {
                for (style, caption) in styles {
                    ui.selectable_value(&mut settings.style, style, caption);
                }
            });
        ui.add_enabled_ui(settings.style != TimingStyle::Off, |ui| {
            let names = ["NORMAL", "HARD", "MAX"];
            egui::ComboBox::from_id_salt("DJMAX timing preset")
                .selected_text(names[settings.preset as usize])
                .show_ui(ui, |ui| {
                    for (preset, name) in
                        [TimingPreset::Normal, TimingPreset::Hard, TimingPreset::Max]
                            .into_iter()
                            .zip(names)
                    {
                        ui.selectable_value(&mut settings.preset, preset, name);
                    }
                });
            ui.add(
                egui::DragValue::new(&mut settings.position)
                    .range(-6..=8)
                    .prefix(tr("Position ", "位置 ")),
            );
        });
    });
}

fn hud_controls(
    ui: &mut egui::Ui,
    name: &str,
    display: &mut HudDisplay,
    position: &mut i8,
    range: std::ops::RangeInclusive<i8>,
) {
    ui.horizontal(|ui| {
        let label = match display {
            HudDisplay::Front => tr("Front", "前置"),
            HudDisplay::Back => tr("Behind notes", "后置"),
            HudDisplay::Off => tr("Off", "关闭"),
        };
        egui::ComboBox::from_label(name)
            .selected_text(label)
            .show_ui(ui, |ui| {
                ui.selectable_value(display, HudDisplay::Front, tr("Front", "前置"));
                ui.selectable_value(display, HudDisplay::Back, tr("Behind notes", "后置"));
                ui.selectable_value(display, HudDisplay::Off, tr("Off", "关闭"));
            });
        ui.add(
            egui::DragValue::new(position)
                .range(range)
                .prefix(tr("Position ", "位置 ")),
        );
    });
}

#[cfg(all(test, feature = "video"))]
mod tests {
    use super::*;
    use egui::Key;

    #[test]
    fn background_shortcuts_restore_brightness_and_stop_at_the_limits() {
        let mut options = DemoOptions::default();
        options.background_shortcut(Key::PageUp);
        assert_eq!(options.background_level, 0);
        options.background_shortcut(Key::Delete);
        assert_eq!(options.background_level, 2);
        options.set_background_level(4);
        options.background_shortcut(Key::PageUp);
        assert_eq!(options.background_level, 4);
        options.background_shortcut(Key::PageDown);
        options.background_shortcut(Key::Delete);
        assert_eq!(options.background_level, 0);
        options.background_shortcut(Key::Delete);
        assert_eq!(options.background_level, 3);
        for _ in 0..4 {
            options.background_shortcut(Key::PageDown);
        }
        assert_eq!(options.background_level, 1);
    }
}
