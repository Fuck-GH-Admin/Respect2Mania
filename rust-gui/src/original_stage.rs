//! Interactive source-space preview of Gear and notes.
use eframe::egui::{self, Color32, ColorImage, Context, Rect, TextureHandle};
use respect2mania::{catalog::Catalog, original_demo::button_tracks};
use respect2mania_unity_probe::{
    prefab::{
        GearKeys, GearScene, JudgementDisplay, NoteColours, OriginalStage, PreviewEffects,
        StageFrame, TriggerColour,
    },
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

#[derive(Clone, PartialEq, Eq)]
pub struct Request {
    pub aa: PathBuf,
    pub schema: String,
    pub gear: Option<String>,
    pub note: String,
    pub judgement: Option<String>,
    pub coolbomb: Option<String>,
    pub mode: usize,
}

enum Update {
    Ready {
        animated: bool,
        release: Duration,
        visual_duration: Duration,
        demo_duration: Option<f64>,
        frame: ColorImage,
        warnings: Vec<String>,
    },
    Frame(ColorImage),
    Failed(String),
}

pub struct OriginalStagePreview {
    pub request: Request,
    updates: mpsc::Receiver<Update>,
    frames: mpsc::SyncSender<StageFrame>,
    cancelled: Arc<AtomicBool>,
    texture: Option<TextureHandle>,
    clock: Option<Instant>,
    next_frame: Instant,
    keys: GearKeys,
    last_sample: (u16, bool, u16, NoteColours, bool, PreviewEffects),
    demo_start: Option<Instant>,
    demo_duration: Option<f64>,
    release: Duration,
    visual_duration: Duration,
    animate_until: Instant,
    waiting: bool,
    animated: bool,
    warnings: Vec<String>,
    error: Option<String>,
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
        let note = catalog
            .get("note")?
            .iter()
            .find(|asset| asset.name == request.note)?
            .clone();
        let judgement = request.judgement.as_ref().and_then(|name| {
            catalog
                .get("judgement")?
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
                let (stage, warnings) = {
                    let mut store = AssetStore::new();
                    if !work.schema.is_empty() {
                        store.load_tpk(work.schema.as_ref())?;
                    }
                    let (gear, mut warnings) = if let Some(gear) = &gear {
                        let root = store.load_prefab(&work.aa, gear)?;
                        let (gear, warnings) =
                            store.extract_gear_scene(root, work.mode, Some(&stop))?;
                        (Some(gear), warnings)
                    } else {
                        (None, Vec::new())
                    };
                    let root = store.load_prefab(&work.aa, &note)?;
                    let notes = store.extract_original_note_scene(root, work.mode, Some(&stop))?;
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
                    let stage = OriginalStage::new(gear, Some(notes), work.mode)?
                        .with_effects(judgements, coolbombs);
                    (stage, warnings)
                };
                let render = |frame| {
                    let [width, height] = FRAME_SIZE;
                    let image = stage.frame(width as u32, height as u32, frame)?;
                    Ok::<_, String>(ColorImage::from_rgba_unmultiplied(
                        FRAME_SIZE,
                        image.as_raw(),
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
                    demo_duration: stage.demo_duration(),
                    visual_duration: Duration::try_from_secs_f64(stage.visual_duration())
                        .unwrap_or_default(),
                    frame: render(StageFrame {
                        elapsed: 0.0,
                        demo_time: None,
                        keys: GearKeys::default(),
                        speed_tenths: speed,
                        colours,
                        effects,
                    })?,
                    warnings,
                };
                if update(message) {
                    while let Ok(frame) = receive.recv() {
                        if stop.load(Ordering::Relaxed) || !update(Update::Frame(render(frame)?)) {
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
            last_sample: (0, false, speed, colours, false, effects),
            demo_start: None,
            demo_duration: None,
            release: Duration::ZERO,
            visual_duration: Duration::ZERO,
            animate_until: Instant::now(),
            waiting: false,
            animated: false,
            warnings: Vec::new(),
            error: None,
        })
    }

    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        speed: u16,
        colours: &mut NoteColours,
        effects: &mut PreviewEffects,
    ) {
        let now = Instant::now();
        while let Ok(update) = self.updates.try_recv() {
            match update {
                Update::Ready {
                    animated,
                    release,
                    visual_duration,
                    demo_duration,
                    frame,
                    warnings,
                } => {
                    self.animated = animated;
                    self.release = release;
                    self.visual_duration = visual_duration;
                    self.demo_duration = demo_duration;
                    self.warnings = warnings;
                    self.clock = Some(now);
                    self.texture = Some(ui.ctx().load_texture(
                        "Original DJMAX stage",
                        frame,
                        egui::TextureOptions::LINEAR,
                    ));
                }
                Update::Frame(frame) => {
                    self.waiting = false;
                    if let Some(texture) = &mut self.texture {
                        texture.set(frame, egui::TextureOptions::LINEAR);
                    }
                }
                Update::Failed(error) => {
                    self.error = Some(error);
                    self.clock = None;
                }
            }
        }

        self.controls(ui, now, colours);
        if self.request.judgement.is_some() {
            ui.horizontal(|ui| {
                let label = match effects.judgement {
                    JudgementDisplay::Front => "Front",
                    JudgementDisplay::Back => "Behind notes",
                    JudgementDisplay::Off => "Off",
                };
                egui::ComboBox::from_label("Judgement")
                    .selected_text(label)
                    .show_ui(ui, |ui| {
                        ui.selectable_value(
                            &mut effects.judgement,
                            JudgementDisplay::Front,
                            "Front",
                        );
                        ui.selectable_value(
                            &mut effects.judgement,
                            JudgementDisplay::Back,
                            "Behind notes",
                        );
                        ui.selectable_value(&mut effects.judgement, JudgementDisplay::Off, "Off");
                    });
                ui.add(
                    egui::DragValue::new(&mut effects.judgement_position)
                        .range(-2..=12)
                        .prefix("Position "),
                );
            });
        }
        let (rect, _) = ui.allocate_exact_size(ui.available_size(), egui::Sense::hover());
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0.0, Color32::from_rgb(16, 19, 28));
        if let Some(texture) = &self.texture {
            let size = texture.size_vec2();
            let scale = (rect.width() / size.x).min(rect.height() / size.y);
            let field = Rect::from_center_size(rect.center(), size * scale);
            painter.rect_filled(field, 0.0, Color32::from_rgb(12, 16, 26));
            super::export_preview::paint(&painter, texture, field, false, Color32::WHITE);
        }
        if let Some(text) = self
            .error
            .as_deref()
            .or_else(|| self.texture.is_none().then_some("Loading original stage…"))
        {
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
            ui.put(badge, egui::Label::new("Variant details"))
                .on_hover_text(self.warnings.join("\n"));
        }

        let Some(clock) = self.clock else { return };
        let keys =
            respect2mania::practice::key_labels(self.request.mode).expect("supported Gear mode");
        let tracks = button_tracks(self.request.mode).expect("supported mode");
        let demo_time = self.demo_start.map(|start| (now - start).as_secs_f64());
        let down = if demo_time.is_some() || ui.ctx().wants_keyboard_input() {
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
        let previous = self.keys.pressed();
        let elapsed = (now - clock).as_secs_f64();
        self.keys.set(down, elapsed);
        if down & !previous != 0 {
            self.animate_until = self
                .animate_until
                .max(now.checked_add(self.visual_duration).unwrap_or(now));
        }
        if previous & !down != 0 {
            self.animate_until = self
                .animate_until
                .max(now.checked_add(self.release).unwrap_or(now));
        }
        let sample = (
            down,
            now < self.animate_until,
            speed,
            *colours,
            demo_time.is_some(),
            *effects,
        );
        let playing = self.animated || sample.0 != 0 || sample.1 || sample.4;
        if self.waiting || ui.input(|input| input.viewport().minimized == Some(true)) {
            return;
        }
        if sample != self.last_sample || (playing && now >= self.next_frame) {
            let frame = StageFrame {
                elapsed,
                demo_time,
                keys: self.keys,
                speed_tenths: speed,
                colours: *colours,
                effects: *effects,
            };
            if self.frames.try_send(frame).is_err() {
                self.error = Some("Original stage preview worker exited".into());
                self.clock = None;
                return;
            }
            self.waiting = true;
            self.next_frame = now + FRAME_INTERVAL;
            self.last_sample = sample;
        }
        if playing {
            ui.ctx()
                .request_repaint_after(self.next_frame.saturating_duration_since(now));
        }
    }

    fn controls(&mut self, ui: &mut egui::Ui, now: Instant, colours: &mut NoteColours) {
        if self
            .demo_start
            .zip(self.demo_duration)
            .is_some_and(|(start, duration)| (now - start).as_secs_f64() >= duration + 0.5)
        {
            self.demo_start = None;
        }
        ui.horizontal_wrapped(|ui| {
            let playing = self.demo_start.is_some();
            let label = if playing { "Stop demo" } else { "Play demo" };
            if ui
                .add_enabled(
                    self.demo_duration.is_some() && self.error.is_none(),
                    egui::Button::new(label),
                )
                .clicked()
            {
                self.demo_start = (!playing).then_some(now);
            }
            let note = respect2mania::layout::component_name("note", &self.request.note);
            ui.small(note);
            ui.label("Side notes");
            ui.color_edit_button_srgb(&mut colours.side);
            if self.request.mode == 8 {
                use TriggerColour::*;
                let label = match colours.trigger {
                    Red => "Red",
                    Green => "Green",
                    Blue => "Blue",
                    Yellow => "Yellow",
                    Custom(_) => "Custom",
                };
                egui::ComboBox::from_label("L/R colour")
                    .selected_text(label)
                    .show_ui(ui, |ui| {
                        for (value, label) in [
                            (Red, "Red"),
                            (Green, "Green"),
                            (Blue, "Blue"),
                            (Yellow, "Yellow"),
                        ] {
                            ui.selectable_value(&mut colours.trigger, value, label);
                        }
                        if ui
                            .selectable_label(matches!(colours.trigger, Custom(_)), "Custom")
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
}
