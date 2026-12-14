//! Video decoding stays off the UI thread. Only one frame request can be in flight.
use crate::locale::tr;
use eframe::egui::{self, Color32, ColorImage, Context, Rect, TextureHandle};
#[cfg(feature = "audio")]
use respect2mania_audio::{FailureSound, Playback};
use respect2mania_unity_probe::stage_video::StageVideo;
use respect2mania_video::{Frame, Video};
use std::{
    path::PathBuf,
    sync::{mpsc, Arc},
    time::{Duration, Instant},
};

struct MediaInfo {
    duration: f64,
    #[cfg(feature = "audio")]
    sound: Result<Option<Arc<FailureSound>>, String>,
}

enum Update {
    Ready(MediaInfo),
    Frame(u64, Option<Arc<Frame>>),
    Error(String),
}

#[derive(Clone, Copy, PartialEq)]
struct Sample {
    position: f64,
    blur: bool,
}

#[derive(Default)]
struct BackgroundSample {
    raw: Option<Arc<Frame>>,
    blurred: bool,
}

impl BackgroundSample {
    fn update(
        &mut self,
        mut frame: Option<Arc<Frame>>,
        blur: bool,
    ) -> Result<Option<Arc<Frame>>, String> {
        if frame.is_some() {
            self.raw = frame.clone();
        } else if blur != self.blurred {
            // An unchanged PTS yields no new frame. A changed blur still needs to
            // update the texture using the same source pixels.
            frame = self.raw.clone();
        }
        self.blurred = blur;
        let Some(source) = frame.as_ref().filter(|_| blur) else {
            return Ok(frame);
        };
        let pixels = image::RgbaImage::from_raw(
            source.width as u32,
            source.height as u32,
            source.rgba.clone(),
        )
        .ok_or("Invalid result background pixels")?;
        Ok(Some(Arc::new(Frame {
            width: source.width,
            height: source.height,
            timestamp_ms: source.timestamp_ms,
            rgba: image::imageops::blur(&pixels, 9.0).into_raw(),
        })))
    }
}

pub struct MediaPreview {
    kind: StageVideo,
    updates: mpsc::Receiver<Update>,
    requests: mpsc::SyncSender<(u64, Sample)>,
    texture: Option<TextureHandle>,
    duration: f64,
    anchor: Option<Instant>,
    position: f64,
    requested: Option<Sample>,
    next_request: Instant,
    generation: u64,
    waiting: bool,
    error: Option<String>,
    scrubbing: Option<bool>,
    autoplay: bool,
    looping: bool,
    #[cfg(feature = "audio")]
    sound: Option<Arc<FailureSound>>,
    #[cfg(feature = "audio")]
    sound_enabled: bool,
    #[cfg(feature = "audio")]
    sound_error: Option<String>,
    #[cfg(feature = "audio")]
    playback: Option<Playback>,
}

impl MediaPreview {
    pub fn start(
        ctx: Context,
        aa: PathBuf,
        schema: Option<PathBuf>,
        kind: StageVideo,
        sound_enabled: bool,
    ) -> Self {
        Self::open(ctx, aa, schema, kind, sound_enabled, true)
    }

    pub(crate) fn preload(
        ctx: Context,
        aa: PathBuf,
        schema: Option<PathBuf>,
        kind: StageVideo,
        sound_enabled: bool,
    ) -> Self {
        Self::open(ctx, aa, schema, kind, sound_enabled, false)
    }

    fn open(
        ctx: Context,
        aa: PathBuf,
        schema: Option<PathBuf>,
        kind: StageVideo,
        sound_enabled: bool,
        autoplay: bool,
    ) -> Self {
        #[cfg(not(feature = "audio"))]
        let _ = sound_enabled;
        let (updates_tx, updates) = mpsc::channel();
        let (requests, requests_rx) = mpsc::sync_channel::<(u64, Sample)>(1);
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
                #[cfg(feature = "audio")]
                let sound = if kind == StageVideo::Failure {
                    use respect2mania_unity_probe::stage_video::read_failure_audio;
                    read_failure_audio(&aa, schema.as_deref()).and_then(|audio| {
                        FailureSound::decode(audio.effect.as_deref(), audio.music.as_deref())
                            .map(|sound| sound.map(Arc::new))
                    })
                } else {
                    Ok(None)
                };
                let info = MediaInfo {
                    duration: video.duration_ms(),
                    #[cfg(feature = "audio")]
                    sound,
                };
                if !send(Update::Ready(info)) {
                    return Ok(());
                }
                let mut background =
                    (kind == StageVideo::Background).then(BackgroundSample::default);
                while let Ok((generation, sample)) = requests_rx.recv() {
                    let frame = video.frame_at(sample.position)?.map(Arc::new);
                    let frame = if let Some(background) = &mut background {
                        background.update(frame, sample.blur)?
                    } else {
                        frame
                    };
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
            scrubbing: None,
            autoplay,
            looping: kind == StageVideo::Background || !autoplay,
            #[cfg(feature = "audio")]
            sound: None,
            #[cfg(feature = "audio")]
            sound_enabled,
            #[cfg(feature = "audio")]
            sound_error: None,
            #[cfg(feature = "audio")]
            playback: None,
        }
    }

    pub fn kind(&self) -> StageVideo {
        self.kind
    }

    pub(crate) fn texture(&self) -> Option<&TextureHandle> {
        self.texture.as_ref()
    }

    pub(crate) fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    pub(crate) fn follow_chart(
        &mut self,
        ctx: &Context,
        now: Instant,
        milliseconds: f64,
        blur: bool,
    ) {
        self.poll(ctx);
        if self.duration > 0.0 {
            self.request_frame(
                ctx,
                now,
                Sample {
                    position: milliseconds.rem_euclid(self.duration),
                    blur,
                },
            );
        }
    }

    pub(crate) fn activate(&mut self) {
        if self.autoplay {
            return;
        }
        self.autoplay = true;
        if self.duration > 0.0 && self.error.is_none() {
            self.play_at(0.0);
        }
    }

    pub(crate) fn advance(&mut self, ctx: &Context, now: Instant) {
        self.poll(ctx);
        let position = self.current_position(now);
        self.request_frame(
            ctx,
            now,
            Sample {
                position,
                blur: false,
            },
        );
    }

    fn poll(&mut self, ctx: &Context) {
        loop {
            match self.updates.try_recv() {
                Ok(Update::Ready(info)) => {
                    self.duration = info.duration;
                    #[cfg(feature = "audio")]
                    match info.sound {
                        Ok(sound) => self.sound = sound,
                        Err(error) => self.sound_error = Some(error),
                    }
                    if self.autoplay {
                        self.play_at(0.0);
                    }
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
                    self.pause();
                }
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.error
                        .get_or_insert_with(|| "Video preview worker exited".into());
                    self.pause();
                    break;
                }
            }
        }
    }

    fn current_position(&mut self, now: Instant) -> f64 {
        #[cfg(feature = "audio")]
        if let Some(audio) = &mut self.playback {
            match audio.time_ms() {
                Ok(position) => {
                    return if self.looping {
                        position.rem_euclid(self.duration)
                    } else {
                        position.min(self.duration)
                    };
                }
                Err(error) => {
                    self.playback = None;
                    self.sound_error = Some(error);
                }
            }
        }
        let elapsed = self
            .anchor
            .map_or(0.0, |anchor| (now - anchor).as_secs_f64() * 1000.0);
        let position = self.position + elapsed;
        if self.looping && self.anchor.is_some() && self.duration > 0.0 {
            position.rem_euclid(self.duration)
        } else {
            position.min(self.duration)
        }
    }

    pub fn pause(&mut self) {
        self.autoplay = false;
        if self.anchor.is_some() {
            let position = self.current_position(Instant::now());
            self.pause_at(position);
        }
    }

    fn pause_at(&mut self, position: f64) {
        self.position = position;
        self.anchor = None;
        #[cfg(feature = "audio")]
        {
            self.playback = None;
        }
    }

    fn play_at(&mut self, position: f64) {
        self.pause_at(position);
        #[cfg(feature = "audio")]
        if self.sound_enabled && position < self.duration {
            if let Some(sound) = &self.sound {
                let playback = if self.looping {
                    Playback::loop_failure(sound.clone())
                } else {
                    Playback::failure(sound.clone(), position, self.duration)
                };
                match playback {
                    Ok(audio) => {
                        self.sound_error = None;
                        self.playback = Some(audio);
                    }
                    Err(error) => self.sound_error = Some(error),
                }
            }
        }
        self.anchor = Some(Instant::now());
    }

    #[cfg(feature = "audio")]
    pub fn sound_playing(&self) -> bool {
        self.playback.is_some()
    }

    pub fn show(&mut self, ui: &mut egui::Ui) {
        self.poll(ui.ctx());
        let now = Instant::now();
        let mut position = self.current_position(now);
        if position >= self.duration && self.anchor.is_some() {
            self.pause_at(position);
        }
        ui.horizontal(|ui| {
            let ready = self.duration > 0.0 && self.error.is_none();
            let action = if self.anchor.is_some() {
                tr("Pause", "暂停")
            } else {
                tr("Play", "播放")
            };
            if ui.add_enabled(ready, egui::Button::new(action)).clicked() {
                if self.anchor.is_some() {
                    self.pause_at(position);
                } else {
                    if position >= self.duration {
                        position = 0.0;
                    }
                    self.play_at(position);
                }
            }
            let mut seconds = position / 1000.0;
            let slider = ui.add_enabled(
                ready,
                egui::Slider::new(&mut seconds, 0.0..=self.duration / 1000.0)
                    .suffix(tr(" s", " 秒")),
            );
            if slider.drag_started() {
                self.scrubbing = Some(self.anchor.is_some());
                self.pause_at(position);
            }
            if slider.changed() {
                position = seconds * 1000.0;
                if self.anchor.is_some() && position < self.duration {
                    self.play_at(position);
                } else {
                    self.pause_at(position);
                }
                self.requested = None;
                self.generation = self.generation.wrapping_add(1);
            }
            if slider.drag_stopped()
                && self.scrubbing.take() == Some(true)
                && position < self.duration
            {
                self.play_at(position);
            }
            #[cfg(feature = "audio")]
            if self.kind == StageVideo::Failure {
                if ui
                    .add_enabled(
                        ready && self.sound.is_some(),
                        egui::Checkbox::new(&mut self.sound_enabled, tr("Sound", "声音")),
                    )
                    .changed()
                {
                    if self.anchor.is_some() {
                        self.play_at(position);
                    }
                }
                if let Some(error) = &self.sound_error {
                    ui.label(tr("Sound unavailable", "声音不可用"))
                        .on_hover_text(error);
                }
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
        self.request_frame(
            ui.ctx(),
            now,
            Sample {
                position,
                blur: false,
            },
        );
    }

    fn request_frame(&mut self, ctx: &Context, now: Instant, sample: Sample) {
        if self.duration == 0.0
            || self.error.is_some()
            || self.waiting
            || ctx.input(|input| input.viewport().minimized == Some(true))
        {
            return;
        }
        let needs_frame = self.requested != Some(sample);
        if needs_frame && (self.requested.is_none() || now >= self.next_request) {
            if self.requests.try_send((self.generation, sample)).is_ok() {
                self.requested = Some(sample);
                self.next_request = now + Duration::from_millis(16);
                self.waiting = true;
            }
        }
        if self.anchor.is_some() || (needs_frame && !self.waiting) {
            ctx.request_repaint_after(self.next_request.saturating_duration_since(now));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changing_result_blur_reuses_the_unchanged_video_frame() {
        let frame = Arc::new(Frame {
            width: 32,
            height: 16,
            timestamp_ms: 500.0,
            rgba: (0..32 * 16)
                .flat_map(|index| [if index % 32 < 16 { 255 } else { 0 }, 0, 0, 255])
                .collect(),
        });
        let mut cache = BackgroundSample::default();
        let clean = cache.update(Some(frame.clone()), false).unwrap().unwrap();
        assert!(Arc::ptr_eq(&frame, &clean));
        let blurred = cache.update(None, true).unwrap().unwrap();
        assert_eq!(blurred.timestamp_ms, clean.timestamp_ms);
        assert_ne!(blurred.rgba, clean.rgba);
        assert!(cache.update(None, true).unwrap().is_none());
        assert!(Arc::ptr_eq(
            &frame,
            &cache.update(None, false).unwrap().unwrap()
        ));
    }
}
