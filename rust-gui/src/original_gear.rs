//! Interactive source-space Gear preview. Each frame is sampled from its prefab.
use eframe::egui::{self, Color32, ColorImage, Context, Rect, TextureHandle};
use respect2mania::catalog::Catalog;
use respect2mania_unity_probe::{prefab::GearKeys, AssetStore};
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
    pub gear: String,
    pub mode: usize,
}

enum Update {
    Ready {
        animated: bool,
        release: Duration,
        frame: ColorImage,
        warnings: Vec<String>,
    },
    Frame(ColorImage),
    Failed(String),
}

pub struct OriginalGearPreview {
    pub request: Request,
    updates: mpsc::Receiver<Update>,
    frames: mpsc::SyncSender<(f64, GearKeys, u16)>,
    cancelled: Arc<AtomicBool>,
    texture: Option<TextureHandle>,
    clock: Option<Instant>,
    next_frame: Instant,
    keys: GearKeys,
    last_sample: (u16, bool, u16),
    release: Duration,
    animate_until: Instant,
    waiting: bool,
    animated: bool,
    warnings: Vec<String>,
    error: Option<String>,
}

impl Drop for OriginalGearPreview {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }
}

impl OriginalGearPreview {
    pub fn start(request: Request, catalog: &Catalog, ctx: &Context, speed: u16) -> Option<Self> {
        let asset = catalog
            .get("gear")?
            .iter()
            .find(|asset| asset.name == request.gear)?
            .clone();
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
                let (scene, warnings) = {
                    let mut store = AssetStore::new();
                    if !work.schema.is_empty() {
                        store.load_tpk(work.schema.as_ref())?;
                    }
                    let root = store.load_prefab(&work.aa, &asset)?;
                    store.extract_gear_scene(root, work.mode, Some(&stop))?
                };
                let render = |seconds, keys, speed| {
                    let [width, height] = FRAME_SIZE;
                    let image =
                        scene.frame(width as u32, height as u32, seconds, None, &keys, speed)?;
                    Ok::<_, String>(ColorImage::from_rgba_unmultiplied(
                        FRAME_SIZE,
                        image.as_raw(),
                    ))
                };
                let message = Update::Ready {
                    animated: scene.animated(),
                    release: Duration::try_from_secs_f64(scene.key_release_seconds())
                        .unwrap_or_default(),
                    frame: render(0.0, GearKeys::default(), speed)?,
                    warnings,
                };
                if update(message) {
                    while let Ok((seconds, keys, speed)) = receive.recv() {
                        if stop.load(Ordering::Relaxed)
                            || !update(Update::Frame(render(seconds, keys, speed)?))
                        {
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
            last_sample: (0, false, speed),
            release: Duration::ZERO,
            animate_until: Instant::now(),
            waiting: false,
            animated: false,
            warnings: Vec::new(),
            error: None,
        })
    }

    pub fn show(&mut self, ui: &mut egui::Ui, speed: u16) {
        let now = Instant::now();
        while let Ok(update) = self.updates.try_recv() {
            match update {
                Update::Ready {
                    animated,
                    release,
                    frame,
                    warnings,
                } => {
                    self.animated = animated;
                    self.release = release;
                    self.warnings = warnings;
                    self.clock = Some(now);
                    self.texture = Some(ui.ctx().load_texture(
                        "Original DJMAX Gear",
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
            .or_else(|| self.texture.is_none().then_some("Loading original Gear…"))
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
        let tracks: &[u8] = match self.request.mode {
            4 => &[3, 4, 5, 6],
            5 => &[3, 4, 5, 6, 7],
            6 => &[3, 4, 5, 6, 7, 8],
            8 => &[10, 3, 4, 5, 6, 7, 8, 11],
            _ => unreachable!("unsupported Gear mode"),
        };
        let down = if ui.ctx().wants_keyboard_input() {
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
        if previous & !down != 0 {
            self.animate_until = now.checked_add(self.release).unwrap_or(now);
        }
        let sample = (down, now < self.animate_until, speed);
        let playing = self.animated || sample.0 != 0 || sample.1;
        if self.waiting || ui.input(|input| input.viewport().minimized == Some(true)) {
            return;
        }
        if sample != self.last_sample || (playing && now >= self.next_frame) {
            if self.frames.try_send((elapsed, self.keys, speed)).is_err() {
                self.error = Some("Original Gear preview worker exited".into());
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
}
