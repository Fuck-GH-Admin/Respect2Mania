use eframe::egui::{self, pos2, vec2, Color32, ColorImage, Context, Painter, Rect, TextureHandle};
use respect2mania::{
    catalog::Catalog,
    gear::{HealthHud, LEGACY_SCALE, STABLE_HEALTH_SCALE},
    note_design::NoteDesign,
    osk::{custom_skin, Skin},
    practice::PracticeState,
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
    Ready(PreviewImages, bool),
    Frame(Option<ColorImage>),
    Failed(String),
}

pub struct StagePreview {
    pub request: PreviewRequest,
    cancelled: Arc<AtomicBool>,
    updates: mpsc::Receiver<PreviewUpdate>,
    clock: mpsc::SyncSender<f64>,
    scene: Option<ExportPreview>,
    loading: bool,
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
                if publish(PreviewUpdate::Ready(images, foreground.is_some())) {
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
            loading: true,
            waiting: false,
            started: None,
            next_frame: Instant::now(),
        }
    }

    pub fn scene(&self) -> Option<&ExportPreview> {
        self.scene.as_ref()
    }
    pub fn loading(&self) -> bool {
        self.loading
    }

    pub fn update(&mut self, ctx: &Context, practice_ms: Option<f64>) -> Result<(), String> {
        loop {
            let update = match self.updates.try_recv() {
                Ok(update) => update,
                Err(mpsc::TryRecvError::Disconnected) if self.loading || self.started.is_some() => {
                    self.loading = false;
                    self.started = None;
                    return Err("Stage preview worker stopped".into());
                }
                Err(_) => break,
            };
            match update {
                PreviewUpdate::Snapshot(images) => self.scene = Some(images.upload(ctx)),
                PreviewUpdate::Ready(images, animated) => {
                    self.scene = Some(images.upload(ctx));
                    self.loading = false;
                    self.started = animated.then(Instant::now);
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
                    self.loading = false;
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
        let judgements = respect2mania::practice::RESULT_ASSETS
            .map(|result| animation(&format!("mania-hit{result}")));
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

    pub fn paint_column(
        &self,
        painter: &Painter,
        index: usize,
        lane: Rect,
        scale: f32,
        pressed: bool,
        upscroll: bool,
    ) -> bool {
        if pressed {
            if let Some((tex, density)) = self.texture("StageLight") {
                let h = tex.size_vec2().y * scale / (density * LEGACY_SCALE as f32);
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
                    tint,
                );
            }
        }
        let key = format!("KeyImage{index}{}", if pressed { "D" } else { "" });
        let Some((tex, density)) = self.texture(&key) else {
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
        // Legacy osu!mania uses consecutive frames, a 30-unit reference column,
        // 80 ms fade-in and 120 ms fade-out for both kinds of lighting.
        let draw = |kind: usize, lane: usize, age: f64, alpha: f64| {
            let names = &self.lighting[kind];
            if names.is_empty() || alpha <= 0.0 {
                return;
            }
            let frame_ms = (1000.0_f64 / 60.0).max(170.0 / names.len() as f64);
            let index = (age / frame_ms) as usize;
            let index = if kind == 0 {
                index.min(names.len() - 1)
            } else {
                index % names.len()
            };
            if let Some((texture, density)) = self.textures.get(&names[index]) {
                let lane_rect = lanes[lane];
                let size = texture.size_vec2()
                    * (lane_rect.width() / (30.0 * LEGACY_SCALE as f32 * *density as f32));
                let center = pos2(lane_rect.center().x, hit);
                paint(
                    painter,
                    texture,
                    Rect::from_center_size(center, size),
                    false,
                    additive_tint(Color32::WHITE, alpha),
                );
            }
        };
        for (&lane, &when) in &state.explosions {
            let age = state.time - when;
            draw(0, lane, age, (age / 80.0).min((200.0 - age) / 120.0));
        }
        for (&lane, &(when, released)) in &state.hold_lights {
            let age = state.time - when;
            let alpha = released.map_or((age / 80.0).min(1.0), |end| {
                ((end - when) / 80.0).min(1.0) * (1.0 - (state.time - end) / 120.0)
            });
            draw(1, lane, age, alpha);
        }
    }

    pub fn paint_combo(
        &self,
        painter: &Painter,
        center: egui::Pos2,
        scale: f32,
        state: &PracticeState,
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
        let age = (state.time - state.combo_at).max(0.0);
        let pulse = 1.0 - (age / 300.0).min(1.0);
        if state.combo > 0 {
            draw(
                state.combo,
                vec2(1.0, 1.0 + 0.4 * (pulse * pulse) as f32),
                Color32::WHITE,
            );
        } else if state.combo_before_break > 0 {
            let pop = (age / 200.0).min(1.0);
            draw(
                state.combo_before_break,
                egui::Vec2::splat(1.0 + 3.0 * pop as f32),
                additive_tint(Color32::RED, 0.8 * (1.0 - pop)),
            );
            draw(
                state
                    .combo_before_break
                    .saturating_sub((age / 20.0) as usize),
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
