use eframe::egui::{self, pos2, vec2, Color32, ColorImage, Context, Painter, Rect, TextureHandle};
use respect2mania::{
    catalog::Catalog,
    gear::{HealthHud, LEGACY_SCALE, STABLE_HEALTH_SCALE, STAGE_HEIGHT},
    note_design::NoteDesign,
    osk::{custom_skin, Skin},
    practice::{health_after_judgement, PracticeState, MISS},
    skin_effects::{JUDGEMENT_FRAME_MS, JUDGEMENT_VISIBLE_MS},
};
use respect2mania_unity_probe::{selection::Components, AssetStore};
use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc,
    },
    time::{Duration, Instant},
};

const STAGE_LIGHT_RELEASE_MS: f64 = 250.0;
const KEY_RELEASE_MS: f64 = 80.0;
const BAR_LINE_FADE_MS: f64 = 150.0;
pub const TEST_PRESS_MS: f64 = 65.0;
pub const TEST_HIT_MS: f64 = TEST_PRESS_MS + STAGE_LIGHT_RELEASE_MS;
const COMBO_PULSE_MS: f64 = 300.0;
const COMBO_ROLL_MS: f64 = 20.0;

fn combo_transition_ms(before_break: usize) -> f64 {
    COMBO_PULSE_MS.max(before_break as f64 * COMBO_ROLL_MS)
}

#[derive(Clone, Copy)]
pub struct TrialHit {
    pub lane: usize,
    pub result: usize,
    started: Instant,
    pub combo: usize,
    pub before_break: usize,
    pub health: f64,
}

impl TrialHit {
    pub fn record(previous: Option<Self>, lane: usize, result: usize) -> Self {
        let combo = previous.map_or(0, |last| last.combo);
        let previous_health = previous.map_or(1.0, |last| last.health);
        let (combo, before_break) = if result == MISS {
            (0, combo)
        } else {
            (combo + 1, 0)
        };
        Self {
            lane,
            result,
            started: Instant::now(),
            combo,
            before_break,
            health: health_after_judgement(previous_health, result, false),
        }
    }

    pub fn age_ms(&self) -> f64 {
        self.started.elapsed().as_secs_f64() * 1000.0
    }

    pub fn animates(&self, age: f64) -> bool {
        age < TEST_HIT_MS.max(combo_transition_ms(self.before_break))
    }
}

pub fn stage_light_strength(pressed: bool, since_release_ms: Option<f64>) -> f32 {
    if pressed {
        1.0
    } else {
        since_release_ms.map_or(0.0, |elapsed| {
            (1.0 - elapsed / STAGE_LIGHT_RELEASE_MS).clamp(0.0, 1.0) as f32
        })
    }
}

pub fn key_is_down(pressed: bool, since_release_ms: Option<f64>) -> bool {
    pressed || since_release_ms.is_some_and(|elapsed| elapsed < KEY_RELEASE_MS)
}

pub fn bar_line_opacity(age_ms: f64) -> f32 {
    (1.0 - age_ms / BAR_LINE_FADE_MS).clamp(0.0, 1.0) as f32
}

pub fn preview_screen(available: Rect) -> (Rect, f32) {
    let height = STAGE_HEIGHT as f32;
    let canvas = vec2(height * 16.0 / 9.0, height);
    let scale = (available.width() / canvas.x).min(available.height() / canvas.y);
    (
        Rect::from_center_size(available.center(), canvas * scale),
        scale,
    )
}

pub fn hold_bounds(
    lane: Rect,
    natural_head: f32,
    visible_head: f32,
    tail: f32,
    head_height: f32,
    tail_height: f32,
    upscroll: bool,
) -> (Rect, Rect) {
    let direction = if upscroll { 1.0 } else { -1.0 };
    let body_head = natural_head + direction * head_height / 2.0;
    let body_tail = tail + direction * tail_height / 2.0;
    let crop = visible_head + direction * head_height / 2.0;
    if upscroll {
        (
            Rect::from_min_max(pos2(lane.left(), body_head), pos2(lane.right(), body_tail)),
            Rect::from_min_max(pos2(lane.left(), crop.max(lane.top())), lane.right_bottom()),
        )
    } else {
        (
            Rect::from_min_max(pos2(lane.left(), body_tail), pos2(lane.right(), body_head)),
            Rect::from_min_max(lane.left_top(), pos2(lane.right(), crop.min(lane.bottom()))),
        )
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct PreviewRequest {
    pub aa: PathBuf,
    pub schema: String,
    pub components: Components,
    pub keys: usize,
    pub upscroll: bool,
}

pub struct PreviewImages {
    row: BTreeMap<String, String>,
    images: BTreeMap<String, (ColorImage, u32)>,
    lighting: [Vec<String>; 2],
    judgements: [Vec<String>; 6],
    combo_overlap: Option<i32>,
    health: Option<HealthHud>,
    stable_health: bool,
}

enum PreviewUpdate {
    Snapshot(PreviewImages),
    Ready(PreviewImages, Option<usize>),
    Frame(Option<ColorImage>),
    Failed(String),
}

enum PreviewState {
    Loading,
    Ready { worker_bytes: usize },
    Failed,
}

pub struct StagePreview {
    pub request: PreviewRequest,
    cancelled: Arc<AtomicBool>,
    updates: mpsc::Receiver<PreviewUpdate>,
    clock: mpsc::SyncSender<f64>,
    scene: Option<ExportPreview>,
    state: PreviewState,
    suspended_at: Option<Instant>,
    waiting: bool,
    started: Option<Instant>,
    next_frame: Instant,
}

impl Drop for StagePreview {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }
}

impl StagePreview {
    pub fn start(request: PreviewRequest, catalog: Catalog, ctx: Context) -> Self {
        let cancelled = Arc::new(AtomicBool::new(false));
        let (send, updates) = mpsc::channel();
        let (clock, times) = mpsc::sync_channel(1);
        let stop = cancelled.clone();
        let work = request.clone();
        std::thread::spawn(move || {
            let publish = |message| {
                let sent = send.send(message).is_ok();
                if sent {
                    ctx.request_repaint();
                }
                sent
            };
            let result = (|| -> Result<(), String> {
                let mut store = AssetStore::new();
                if !work.schema.is_empty() {
                    store.load_tpk(work.schema.as_ref())?;
                }
                let skin = custom_skin(&[work.keys], &NoteDesign::default(), work.upscroll)
                    .map_err(|error| error.to_string())?;
                let source = work
                    .components
                    .prepare_preview(&mut store, &work.aa, &catalog, skin)?;
                drop(store);
                if source.has_decoration() {
                    let (still, _) = source.render(true, &stop)?;
                    let snapshot = PreviewImages::new(still, !work.components.native_health)?;
                    if !publish(PreviewUpdate::Snapshot(snapshot)) {
                        return Ok(());
                    }
                }
                let (skin, mut foreground) = source.render(false, &stop)?;
                drop(source);
                let images = PreviewImages::new(skin, !work.components.native_health)?;
                let retained = foreground.as_ref().map(|stage| stage.retained_image_bytes());
                if publish(PreviewUpdate::Ready(images, retained)) {
                    if let Some(foreground) = &mut foreground {
                        while let Ok(time) = times.recv() {
                            let frame = foreground
                                .frame_at(time)
                                .map_err(|error| error.to_string())?
                                .map(|pixels| {
                                    ColorImage::from_rgba_unmultiplied(
                                        [pixels.width() as usize, pixels.height() as usize],
                                        pixels.as_raw(),
                                    )
                                });
                            if !publish(PreviewUpdate::Frame(frame)) {
                                break;
                            }
                        }
                    }
                }
                Ok(())
            })();
            if let Err(error) = result {
                if !stop.load(Ordering::Relaxed) {
                    publish(PreviewUpdate::Failed(error));
                }
            }
        });
        Self {
            request,
            cancelled,
            updates,
            clock,
            scene: None,
            state: PreviewState::Loading,
            suspended_at: None,
            waiting: false,
            started: None,
            next_frame: Instant::now(),
        }
    }

    pub fn scene(&self) -> Option<&ExportPreview> {
        self.scene.as_ref()
    }

    pub fn into_scene(mut self) -> Option<ExportPreview> {
        self.scene.take()
    }

    pub fn loading(&self) -> bool {
        matches!(self.state, PreviewState::Loading)
    }

    pub fn failed(&self) -> bool {
        matches!(self.state, PreviewState::Failed)
    }

    pub fn suspend(&mut self) -> bool {
        let PreviewState::Ready { worker_bytes } = self.state else {
            return false;
        };
        let retain = self.scene.as_ref().is_some_and(|scene| scene.fits_hidden_budget(worker_bytes));
        if retain {
            self.suspended_at.get_or_insert_with(Instant::now);
        }
        retain
    }

    pub fn update(&mut self, ctx: &Context, practice_ms: Option<f64>) -> Result<(), String> {
        if let (Some(hidden_at), Some(started)) = (self.suspended_at.take(), &mut self.started) {
            *started += hidden_at.elapsed();
        }
        loop {
            let update = match self.updates.try_recv() {
                Ok(update) => update,
                Err(mpsc::TryRecvError::Disconnected) if self.loading() || self.started.is_some() => {
                    self.state = PreviewState::Failed;
                    self.started = None;
                    return Err("Stage preview worker stopped".into());
                }
                Err(_) => break,
            };
            match update {
                PreviewUpdate::Snapshot(images) => self.scene = Some(images.upload(ctx)),
                PreviewUpdate::Ready(images, retained) => {
                    self.scene = Some(images.upload(ctx));
                    self.state = PreviewState::Ready { worker_bytes: retained.unwrap_or(0) };
                    self.started = retained.map(|_| Instant::now());
                }
                PreviewUpdate::Frame(frame) => {
                    self.waiting = false;
                    if let Some(frame) = frame {
                        if let Some(scene) = &mut self.scene {
                            scene.set_foreground(frame);
                        }
                    }
                }
                PreviewUpdate::Failed(error) => {
                    self.state = PreviewState::Failed;
                    self.started = None;
                    return Err(error);
                }
            }
        }
        let Some(started) = self.started else {
            return Ok(());
        };
        if self.waiting || ctx.input(|input| input.viewport().minimized == Some(true)) {
            return Ok(());
        }
        let now = Instant::now();
        if now < self.next_frame {
            ctx.request_repaint_after(self.next_frame - now);
        } else {
            let time = practice_ms.unwrap_or_else(|| started.elapsed().as_secs_f64() * 1000.0);
            if self.clock.try_send(time).is_err() {
                self.started = None;
                self.state = PreviewState::Failed;
                return Err("Stage preview worker stopped".into());
            }
            self.waiting = true;
            // Authored decoration samples are baked at up to 20 Hz. Poll a little faster
            // so the stage stays in step with the same clock as the notes during practice.
            self.next_frame = now + Duration::from_millis(33);
        }
        Ok(())
    }
}

impl PreviewImages {
    fn new(mut skin: Skin, stable_health: bool) -> Result<Self, String> {
        let row: BTreeMap<_, _> = skin.rows.remove(0).1.into_iter().collect();
        let mut images = BTreeMap::new();
        let stage_names = [
            "StageLeft",
            "StageRight",
            "StageBottom",
            "StageHint",
            "StageLight",
        ];
        let animation = |prefix: &str| {
            let frames: Vec<_> = (0..)
                .map(|index| format!("{prefix}-{index}"))
                .take_while(|name| {
                    skin.images.contains_key(&format!("{name}.png"))
                        || skin.images.contains_key(&format!("{name}@2x.png"))
                })
                .collect();
            if frames.is_empty() {
                vec![prefix.to_owned()]
            } else {
                frames
            }
        };
        let lighting = ["LightingN", "LightingL"].map(|field| {
            row.get(field)
                .map_or_else(Vec::new, |prefix| animation(prefix))
        });
        let judgements = respect2mania::practice::RESULT_ASSETS.map(|result| {
            if let Some(prefix) = row.get(&format!("Hit{result}")) {
                animation(prefix)
            } else {
                animation(&format!("mania-hit{result}"))
            }
        });
        let names = row
            .iter()
            .filter(|(field, _)| {
                field.starts_with("KeyImage") || stage_names.contains(&field.as_str())
            })
            .map(|(_, name)| name.clone())
            .chain(["scorebar-bg".to_owned(), "scorebar-colour".to_owned()])
            .chain(judgements.iter().flatten().cloned())
            .chain(lighting.iter().flatten().cloned())
            .chain(
                skin.combo_overlap
                    .into_iter()
                    .flat_map(|_| (0..=9).map(|digit| format!("combo-{digit}"))),
            );
        for name in names {
            if images.contains_key(&name) {
                continue;
            }
            let Some((pixels, density)) = skin
                .preview_image(&name)
                .map_err(|error| error.to_string())?
            else {
                continue;
            };
            let size = [pixels.width() as usize, pixels.height() as usize];
            let image = ColorImage::from_rgba_unmultiplied(size, pixels.as_raw());
            images.insert(name, (image, density));
        }
        Ok(PreviewImages {
            row,
            images,
            lighting,
            judgements,
            combo_overlap: skin.combo_overlap,
            health: skin.health_hud,
            stable_health,
        })
    }
}

pub struct ExportPreview {
    row: BTreeMap<String, String>,
    textures: BTreeMap<String, (TextureHandle, u32)>,
    lighting: [Vec<String>; 2],
    judgements: [Vec<String>; 6],
    combo_overlap: Option<i32>,
    health: Option<HealthHud>,
    stable_health: bool,
}

impl PreviewImages {
    pub fn upload(self, ctx: &Context) -> ExportPreview {
        let textures = self
            .images
            .into_iter()
            .map(|(name, (image, density))| {
                let texture = ctx.load_texture(&name, image, egui::TextureOptions::LINEAR);
                (name, (texture, density))
            })
            .collect();
        ExportPreview {
            row: self.row,
            textures,
            lighting: self.lighting,
            judgements: self.judgements,
            combo_overlap: self.combo_overlap,
            health: self.health,
            stable_health: self.stable_health,
        }
    }
}

pub fn paint(painter: &Painter, texture: &TextureHandle, rect: Rect, flip: bool, tint: Color32) {
    let uv = Rect {
        min: pos2(0.0, if flip { 1.0 } else { 0.0 }),
        max: pos2(1.0, if flip { 0.0 } else { 1.0 }),
    };
    painter.image(texture.id(), rect, uv, tint);
}

fn additive_tint(colour: Color32, opacity: f64) -> Color32 {
    let channel = |value| (f64::from(value) * opacity.clamp(0.0, 1.0)).round() as u8;
    // egui uses premultiplied alpha. Zero alpha preserves the destination
    // while the texture and vertex RGB contribute the glow.
    Color32::from_rgba_premultiplied(
        channel(colour.r()),
        channel(colour.g()),
        channel(colour.b()),
        0,
    )
}

impl ExportPreview {
    pub fn fits_hidden_budget(&self, worker_bytes: usize) -> bool {
        const MAX_HIDDEN_IMAGE_BYTES: usize = 64 * 1024 * 1024;
        self.textures.values().map(|(texture, _)| texture.byte_size())
            .fold(worker_bytes, usize::saturating_add) <= MAX_HIDDEN_IMAGE_BYTES
    }

    fn set_foreground(&mut self, image: ColorImage) {
        if let Some(name) = self.row.get("StageBottom") {
            if let Some((texture, _)) = self.textures.get_mut(name) {
                texture.set(image, egui::TextureOptions::LINEAR);
            }
        }
    }

    fn texture(&self, field: &str) -> Option<(&TextureHandle, f32)> {
        let (texture, density) = self.textures.get(self.row.get(field)?)?;
        Some((texture, *density as f32))
    }

    pub fn value(&self, field: &str, fallback: f64) -> f64 {
        self.row
            .get(field)
            .and_then(|value| value.parse().ok())
            .unwrap_or(fallback)
    }

    pub fn colour(&self, field: &str) -> Option<Color32> {
        let mut parts = self.row.get(field)?.split(',').map(str::parse::<u8>);
        let [r, g, b, a] = std::array::from_fn(|_| parts.next().and_then(Result::ok));
        Some(Color32::from_rgba_unmultiplied(
            r?,
            g?,
            b?,
            a.unwrap_or(255),
        ))
    }

    pub fn paint_sides(&self, painter: &Painter, field: Rect, scale: f32) {
        for (name, is_left) in [("StageLeft", true), ("StageRight", false)] {
            if let Some((tex, density)) = self.texture(name) {
                let width = tex.size_vec2().x * scale / (density * LEGACY_SCALE as f32);
                let x = if is_left {
                    field.left() - width
                } else {
                    field.right()
                };
                paint(
                    painter,
                    tex,
                    Rect::from_min_size(pos2(x, field.top()), vec2(width, field.height())),
                    false,
                    Color32::WHITE,
                );
            }
        }
    }

    pub fn paint_hint(&self, painter: &Painter, field: Rect, hit: f32, scale: f32, upscroll: bool) {
        if let Some((tex, density)) = self.texture("StageHint") {
            let h = tex.size_vec2().y * 0.9 * scale / density;
            let rect = Rect::from_center_size(pos2(field.center().x, hit), vec2(field.width(), h));
            paint(painter, tex, rect, upscroll, Color32::WHITE);
        }
    }

    pub fn paint_stage_light(
        &self,
        painter: &Painter,
        index: usize,
        lane: Rect,
        scale: f32,
        strength: f32,
        upscroll: bool,
    ) {
        if strength <= 0.0 {
            return;
        }
        let Some((tex, density)) = self.texture("StageLight") else {
            return;
        };
        let h = tex.size_vec2().y * scale / (density * LEGACY_SCALE as f32) * strength;
        let base = self.value("LightPosition", 413.0) as f32 * scale;
        let y = if upscroll {
            lane.bottom() - base
        } else {
            lane.top() + base - h
        };
        let tint = self
            .colour(&format!("ColourLight{}", index + 1))
            .unwrap_or(Color32::WHITE);
        paint(
            painter,
            tex,
            Rect::from_min_size(pos2(lane.left(), y), vec2(lane.width(), h)),
            upscroll,
            tint.gamma_multiply(strength),
        );
    }

    pub fn paint_key(
        &self,
        painter: &Painter,
        index: usize,
        lane: Rect,
        scale: f32,
        pressed: bool,
        upscroll: bool,
    ) -> bool {
        let key = format!("KeyImage{index}");
        let pressed_image = if pressed {
            self.texture(&format!("{key}D"))
        } else {
            None
        };
        let Some((tex, density)) = pressed_image.or_else(|| self.texture(&key)) else {
            return false;
        };
        let h = tex.size_vec2().y * scale / (density * LEGACY_SCALE as f32);
        let y = if upscroll {
            lane.top()
        } else {
            lane.bottom() - h
        };
        paint(
            painter,
            tex,
            Rect::from_min_size(pos2(lane.left(), y), vec2(lane.width(), h)),
            upscroll,
            Color32::WHITE,
        );
        true
    }

    pub fn paint_foreground(&self, painter: &Painter, field: Rect, scale: f32, upscroll: bool) {
        if let Some((tex, density)) = self.texture("StageBottom") {
            let size = tex.size_vec2() * (scale / density);
            let y = if upscroll {
                field.top()
            } else {
                field.bottom() - size.y
            };
            let rect = Rect::from_min_size(pos2(field.center().x - size.x / 2.0, y), size);
            paint(painter, tex, rect, false, Color32::WHITE);
        }
    }

    pub fn paint_judgement(
        &self,
        painter: &Painter,
        result: usize,
        center: egui::Pos2,
        scale: f32,
        age_ms: f64,
    ) {
        if !(0.0..JUDGEMENT_VISIBLE_MS).contains(&age_ms) {
            return;
        }
        let frames = &self.judgements[result];
        let frame = ((age_ms / JUDGEMENT_FRAME_MS) as usize).min(frames.len().saturating_sub(1));
        if let Some((tex, density)) = frames.get(frame).and_then(|name| self.textures.get(name)) {
            let fade_in = (1.0 - age_ms / 20.0).max(0.0);
            let fade_out = ((age_ms - 180.0) / 40.0).max(0.0);
            let alpha = (1.0 - fade_in * fade_in - fade_out * fade_out) as f32;
            let size = tex.size_vec2() * (scale / (*density as f32 * LEGACY_SCALE as f32));
            let rect = Rect::from_center_size(center, size);
            paint(
                painter,
                tex,
                rect,
                false,
                Color32::WHITE.gamma_multiply(alpha),
            );
        }
    }

    pub fn paint_practice_effects(
        &self,
        painter: &Painter,
        lanes: &[Rect],
        hit: f32,
        state: &PracticeState,
    ) {
        for (&lane, &when) in &state.explosions {
            self.paint_hit(painter, lanes[lane], hit, state.time - when);
        }
        for (&lane, &(when, released)) in &state.hold_lights {
            let age = state.time - when;
            let alpha = released.map_or((age / 80.0).min(1.0), |end| {
                ((end - when) / 80.0).min(1.0) * (1.0 - (state.time - end) / 120.0)
            });
            self.paint_explosion(painter, lanes[lane], hit, age, alpha, true);
        }
    }

    pub fn paint_hit(&self, painter: &Painter, lane: Rect, hit: f32, age: f64) {
        self.paint_explosion(
            painter,
            lane,
            hit,
            age,
            (age / 80.0).min((200.0 - age) / 120.0),
            false,
        );
    }

    fn paint_explosion(
        &self,
        painter: &Painter,
        lane: Rect,
        hit: f32,
        age: f64,
        alpha: f64,
        hold: bool,
    ) {
        let names = &self.lighting[usize::from(hold)];
        if names.is_empty() || alpha <= 0.0 {
            return;
        }
        let frame_ms = (1000.0_f64 / 60.0).max(170.0 / names.len() as f64);
        let index = (age / frame_ms) as usize;
        let index = if hold {
            index % names.len()
        } else {
            index.min(names.len() - 1)
        };
        if let Some((texture, density)) = self.textures.get(&names[index]) {
            let size = texture.size_vec2()
                * (lane.width() / (30.0 * LEGACY_SCALE as f32 * *density as f32));
            paint(
                painter,
                texture,
                Rect::from_center_size(pos2(lane.center().x, hit), size),
                false,
                additive_tint(Color32::WHITE, alpha),
            );
        }
    }

    pub fn paint_combo(
        &self,
        painter: &Painter,
        center: egui::Pos2,
        scale: f32,
        count: usize,
        before_break: usize,
        age: f64,
    ) {
        let Some(overlap) = self.combo_overlap else {
            return;
        };
        let draw = |count: usize, stretch: egui::Vec2, tint: Color32| {
            if count == 0 {
                return;
            }
            let digits: Vec<_> = count
                .to_string()
                .chars()
                .filter_map(|digit| self.textures.get(&format!("combo-{digit}")))
                .collect();
            let overlap = overlap as f32;
            let width: f32 = digits
                .iter()
                .map(|(texture, density)| texture.size_vec2().x / *density as f32)
                .sum();
            let width = width - overlap * digits.len().saturating_sub(1) as f32;
            let scale = stretch * (scale / LEGACY_SCALE as f32);
            let mut x = center.x - width * scale.x / 2.0;
            for (texture, density) in digits {
                let size = texture.size_vec2() * scale / *density as f32;
                let rect = Rect::from_min_size(pos2(x, center.y - size.y / 2.0), size);
                paint(painter, texture, rect, false, tint);
                x += size.x - overlap * scale.x;
            }
        };
        let age = age.max(0.0);
        let pulse = 1.0 - (age / COMBO_PULSE_MS).min(1.0);
        if count > 0 {
            draw(
                count,
                vec2(1.0, 1.0 + 0.4 * (pulse * pulse) as f32),
                Color32::WHITE,
            );
        } else if before_break > 0 && age < combo_transition_ms(before_break) {
            let pop = (age / 200.0).min(1.0);
            draw(
                before_break,
                egui::Vec2::splat(1.0 + 3.0 * pop as f32),
                additive_tint(Color32::RED, 0.8 * (1.0 - pop)),
            );
            draw(
                before_break.saturating_sub((age / COMBO_ROLL_MS) as usize),
                egui::Vec2::splat(1.0),
                Color32::WHITE.gamma_multiply(0.5 + 0.5 * pulse as f32),
            );
        }
    }

    pub fn paint_health(&self, painter: &Painter, field: Rect, scale: f32, health: f32) {
        let draw = |name: &str, origin: egui::Pos2, scale: f32, rotation: f32, filled: f32| {
            let Some((texture, density)) = self.textures.get(name) else {
                return;
            };
            let size = texture.size_vec2() * (scale / *density as f32);
            let (u, v) = if rotation == 0.0 {
                (vec2(size.x, 0.0), vec2(0.0, size.y))
            } else {
                (vec2(0.0, -rotation * size.x), vec2(rotation * size.y, 0.0))
            };
            let mut mesh = egui::Mesh::with_texture(texture.id());
            for [x, y] in [[0.0, 0.0], [filled, 0.0], [filled, 1.0], [0.0, 1.0]] {
                mesh.vertices.push(egui::epaint::Vertex {
                    pos: origin + u * x + v * y,
                    uv: pos2(x, y),
                    color: Color32::WHITE,
                });
            }
            mesh.indices.extend([0, 1, 2, 0, 2, 3]);
            painter.add(mesh);
        };
        if let Some(layout) = &self.health {
            let x = field.center().x + layout.x as f32 * scale;
            for &y in &layout.rows {
                draw(
                    "scorebar-colour",
                    pos2(x, field.top() + y as f32 * scale),
                    scale,
                    layout.direction as f32,
                    health,
                );
            }
        } else if self.stable_health {
            let scale = scale * (STABLE_HEALTH_SCALE / LEGACY_SCALE) as f32;
            let origin = field.right_bottom();
            draw("scorebar-bg", origin, scale, 1.0, 1.0);
            draw(
                "scorebar-colour",
                origin + vec2(16.0, -5.0) * scale,
                scale,
                1.0,
                health,
            );
        } else {
            let scale = scale / LEGACY_SCALE as f32;
            let origin = pos2(painter.clip_rect().left(), field.top());
            draw("scorebar-bg", origin, scale, 0.0, 1.0);
            draw(
                "scorebar-colour",
                origin + vec2(5.0, 16.0) * scale,
                scale,
                0.0,
                health,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn completed_preview_suspends_within_the_budget_and_keeps_a_frame_on_failure() {
        let request = PreviewRequest {
            aa: PathBuf::new(),
            schema: String::new(),
            components: Components::default(),
            keys: 4,
            upscroll: false,
        };
        let (sender, updates) = mpsc::channel();
        let (clock, times) = mpsc::sync_channel(1);
        let mut preview = StagePreview {
            request,
            cancelled: Arc::new(AtomicBool::new(false)),
            updates,
            clock,
            scene: None,
            state: PreviewState::Loading,
            suspended_at: None,
            waiting: false,
            started: None,
            next_frame: Instant::now(),
        };
        let images = || {
            let skin = custom_skin(&[4], &NoteDesign::default(), false).unwrap();
            PreviewImages::new(skin, true).unwrap()
        };
        let ctx = Context::default();

        assert!(sender.send(PreviewUpdate::Snapshot(images())).is_ok());
        preview.update(&ctx, None).unwrap();
        assert!(preview.scene.is_some());
        assert!(!preview.suspend());

        assert!(sender.send(PreviewUpdate::Ready(images(), Some(1024))).is_ok());
        preview.update(&ctx, None).unwrap();
        assert!(times.try_recv().is_ok());
        assert!(preview.suspend());
        let original_start = preview.started.unwrap();
        preview.suspended_at = Some(Instant::now() - Duration::from_secs(10));
        preview.update(&ctx, None).unwrap();
        assert!(preview.started.unwrap() >= original_start + Duration::from_secs(10));

        preview.state = PreviewState::Ready { worker_bytes: 64 * 1024 * 1024 + 1 };
        assert!(!preview.suspend());
        assert!(sender.send(PreviewUpdate::Failed("frame decode failed".into())).is_ok());
        assert_eq!(preview.update(&ctx, None).unwrap_err(), "frame decode failed");
        assert!(preview.failed());
        assert!(preview.into_scene().is_some());
    }

    #[test]
    fn manual_hits_keep_combo_until_a_miss_then_start_again() {
        let mut hit = TrialHit::record(None, 1, 0);
        for _ in 1..20 {
            hit = TrialHit::record(Some(hit), 1, 0);
        }
        assert_eq!(hit.combo, 20);
        assert!(!hit.animates(350.0));

        let miss = TrialHit::record(Some(hit), 1, MISS);
        assert_eq!((miss.combo, miss.before_break), (0, 20));
        assert!((miss.health - 0.955).abs() < 0.00001);
        assert!(miss.animates(350.0));
        assert!(!miss.animates(400.0));

        let next = TrialHit::record(Some(miss), 0, 0);
        assert_eq!((next.combo, next.before_break), (1, 0));
        assert!((next.health - 0.958).abs() < 0.00001);
    }

    #[test]
    fn preview_keeps_client_aspect_ratio_in_narrow_and_wide_windows() {
        for limits in [vec2(350.0, 800.0), vec2(1400.0, 500.0)] {
            let available = Rect::from_min_size(pos2(25.0, 10.0), limits);
            let (screen, scale) = preview_screen(available);
            assert!((screen.width() / screen.height() - 16.0 / 9.0).abs() < 0.001);
            assert_eq!(screen.center(), available.center());
            assert!(screen.width() <= limits.x + 0.001 && screen.height() <= limits.y + 0.001);
            assert!((screen.height() / scale - 480.0).abs() < 0.001);
        }
    }

    #[test]
    fn pinning_clips_the_hold_without_rescaling_its_body_in_either_direction() {
        let lane = Rect::from_min_max(pos2(100.0, 0.0), pos2(150.0, 480.0));
        let (scrolling_body, scrolling_clip) =
            hold_bounds(lane, 405.0, 405.0, 220.0, 80.0, 80.0, false);
        let (pinned_body, pinned_clip) = hold_bounds(lane, 405.0, 335.0, 220.0, 80.0, 80.0, false);
        assert_eq!(scrolling_body, pinned_body);
        assert_eq!((pinned_body.top(), pinned_body.bottom()), (180.0, 365.0));
        assert_eq!(scrolling_clip.bottom(), 365.0);
        assert_eq!(pinned_clip.bottom(), 295.0);

        let (upscroll_body, upscroll_clip) =
            hold_bounds(lane, 75.0, 145.0, 260.0, 80.0, 80.0, true);
        assert_eq!(upscroll_body.top(), 480.0 - pinned_body.bottom());
        assert_eq!(upscroll_body.bottom(), 480.0 - pinned_body.top());
        assert_eq!(upscroll_clip.top(), 480.0 - pinned_clip.bottom());
    }

    #[test]
    fn stage_light_shrinks_for_a_quarter_second_after_release() {
        assert_eq!(stage_light_strength(false, None), 0.0);
        assert_eq!(stage_light_strength(true, None), 1.0);
        assert_eq!(stage_light_strength(false, Some(0.0)), 1.0);
        assert_eq!(stage_light_strength(false, Some(125.0)), 0.5);
        assert_eq!(stage_light_strength(false, Some(250.0)), 0.0);
        assert_eq!(stage_light_strength(false, Some(350.0)), 0.0);
    }

    #[test]
    fn key_art_reverts_before_the_beam_finishes_fading() {
        assert!(!key_is_down(false, None));
        assert!(key_is_down(true, None));
        assert!(key_is_down(false, Some(0.0)));
        assert!(key_is_down(false, Some(79.9)));
        assert!(!key_is_down(false, Some(80.0)));
        assert!(stage_light_strength(false, Some(80.0)) > 0.0);
    }

    #[test]
    fn bar_line_fades_after_crossing_the_judgement_line() {
        assert_eq!(bar_line_opacity(-150.0), 1.0);
        assert_eq!(bar_line_opacity(0.0), 1.0);
        assert_eq!(bar_line_opacity(75.0), 0.5);
        assert_eq!(bar_line_opacity(150.0), 0.0);
        assert_eq!(bar_line_opacity(300.0), 0.0);
    }
}
