//! Video decoding stays off the UI thread. Only one frame request can be in flight.
use eframe::egui::{self, Color32, ColorImage, Context, Rect, TextureHandle};
use respect2mania_unity_probe::stage_video::StageVideo;
use respect2mania_video::{Frame, Video};
use std::{
    path::PathBuf,
    sync::mpsc,
    time::{Duration, Instant},
};

enum Update {
    Ready(f64),
    Frame(u64, Option<Frame>),
    Error(String),
}

pub struct MediaPreview {
    kind: StageVideo,
    updates: mpsc::Receiver<Update>,
    requests: mpsc::SyncSender<(u64, f64)>,
    texture: Option<TextureHandle>,
    duration: f64,
    anchor: Option<Instant>,
    position: f64,
    requested: Option<f64>,
    next_request: Instant,
    generation: u64,
    waiting: bool,
    error: Option<String>,
}

impl MediaPreview {
    pub fn start(ctx: Context, aa: PathBuf, schema: Option<PathBuf>, kind: StageVideo) -> Self {
        let (updates_tx, updates) = mpsc::channel();
        let (requests, requests_rx) = mpsc::sync_channel(1);
        std::thread::spawn(move || {
            let send = |update| {
                if updates_tx.send(update).is_err() {
                    return false;
                }
                ctx.request_repaint();
                true
            };
            let result = (|| -> Result<(), String> {
                let input = kind.read(&aa, schema.as_deref())?;
                let mut video = Video::open(input)?;
                if !send(Update::Ready(video.duration_ms())) {
                    return Ok(());
                }
                while let Ok((generation, position)) = requests_rx.recv() {
                    let frame = video.frame_at(position)?;
                    if !send(Update::Frame(generation, frame)) {
                        break;
                    }
                }
                Ok(())
            })();
            if let Err(error) = result {
                send(Update::Error(error));
            }
        });
        Self {
            kind,
            updates,
            requests,
            texture: None,
            duration: 0.0,
            anchor: None,
            position: 0.0,
            requested: None,
            next_request: Instant::now(),
            generation: 0,
            waiting: false,
            error: None,
        }
    }

    pub fn kind(&self) -> StageVideo {
        self.kind
    }

    fn poll(&mut self, ctx: &Context) {
        loop {
            match self.updates.try_recv() {
                Ok(Update::Ready(duration)) => {
                    self.duration = duration;
                    self.anchor = Some(Instant::now());
                }
                Ok(Update::Frame(generation, frame)) => {
                    self.waiting = false;
                    if generation != self.generation {
                        continue;
                    }
                    if let Some(frame) = frame {
                        let pixels = ColorImage::from_rgba_unmultiplied(
                            [frame.width, frame.height],
                            &frame.rgba,
                        );
                        if let Some(texture) = &mut self.texture {
                            texture.set(pixels, egui::TextureOptions::LINEAR);
                        } else {
                            self.texture = Some(ctx.load_texture(
                                "DJMAX stage video",
                                pixels,
                                egui::TextureOptions::LINEAR,
                            ));
                        }
                    }
                }
                Ok(Update::Error(error)) => {
                    self.error = Some(error);
                    self.anchor = None;
                }
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.error
                        .get_or_insert_with(|| "Video preview worker exited".into());
                    self.anchor = None;
                    break;
                }
            }
        }
    }

    fn current_position(&self, now: Instant) -> f64 {
        let elapsed = self
            .anchor
            .map_or(0.0, |anchor| (now - anchor).as_secs_f64() * 1000.0);
        let position = self.position + elapsed;
        if self.kind == StageVideo::Background && self.anchor.is_some() && self.duration > 0.0 {
            position.rem_euclid(self.duration)
        } else {
            position.min(self.duration)
        }
    }

    pub fn show(&mut self, ui: &mut egui::Ui) {
        self.poll(ui.ctx());
        let now = Instant::now();
        let mut position = self.current_position(now);
        if position >= self.duration && self.anchor.is_some() {
            self.position = position;
            self.anchor = None;
        }
        ui.horizontal(|ui| {
            let ready = self.duration > 0.0 && self.error.is_none();
            let action = if self.anchor.is_some() {
                "Pause"
            } else {
                "Play"
            };
            if ui.add_enabled(ready, egui::Button::new(action)).clicked() {
                if self.anchor.take().is_some() {
                    self.position = position;
                } else {
                    if position >= self.duration {
                        position = 0.0;
                    }
                    self.position = position;
                    self.anchor = Some(now);
                }
            }
            let mut seconds = position / 1000.0;
            if ui
                .add_enabled(
                    ready,
                    egui::Slider::new(&mut seconds, 0.0..=self.duration / 1000.0).suffix(" s"),
                )
                .changed()
            {
                position = seconds * 1000.0;
                self.position = position;
                self.anchor = self.anchor.map(|_| now);
                self.requested = None;
                self.generation = self.generation.wrapping_add(1);
            }
            if let Some(error) = &self.error {
                ui.colored_label(Color32::LIGHT_RED, error);
            } else if !ready {
                ui.spinner();
            }
        });
        let (rect, _) = ui.allocate_exact_size(ui.available_size(), egui::Sense::hover());
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0.0, Color32::BLACK);
        if let Some(texture) = &self.texture {
            let pixels = texture.size_vec2();
            let scale = (rect.width() / pixels.x).min(rect.height() / pixels.y);
            super::export_preview::paint(
                &painter,
                texture,
                Rect::from_center_size(rect.center(), pixels * scale),
                false,
                Color32::WHITE,
            );
        }
        if self.duration == 0.0
            || self.error.is_some()
            || self.waiting
            || ui.input(|input| input.viewport().minimized == Some(true))
        {
            return;
        }
        if self.requested != Some(position)
            && (self.requested.is_none() || now >= self.next_request)
        {
            if self.requests.try_send((self.generation, position)).is_ok() {
                self.requested = Some(position);
                self.next_request = now + Duration::from_millis(16);
                self.waiting = true;
            }
        }
        if self.anchor.is_some() {
            ui.ctx()
                .request_repaint_after(self.next_request.saturating_duration_since(now));
        }
    }
}
