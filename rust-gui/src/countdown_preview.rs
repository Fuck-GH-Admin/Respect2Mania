//! Cache and draw the actual game resume countdown across Gear changes.
use eframe::egui::{self, Color32, ColorImage, Context, Painter, Rect, TextureHandle, pos2, vec2};
use respect2mania_unity_probe::{AssetStore, prefab::ResumeCountdown};
use std::{
    path::{Path, PathBuf},
    sync::mpsc,
    time::Duration,
};

enum Load {
    Pending(mpsc::Receiver<Result<ResumeCountdown, String>>),
    Ready(Box<CountdownPreview>),
    Failed,
}

pub struct CountdownCache {
    aa: PathBuf,
    schema: String,
    state: Load,
}

impl CountdownCache {
    pub fn load(ctx: &Context, aa: &Path, schema: &str) -> Self {
        let (send, receive) = mpsc::channel();
        let ctx = ctx.clone();
        let path = aa.to_owned();
        let tpk = (!schema.is_empty()).then(|| PathBuf::from(schema));
        std::thread::spawn(move || {
            let countdown = AssetStore::load_resume_countdown(&path, tpk.as_deref());
            if send.send(countdown).is_ok() {
                ctx.request_repaint();
            }
        });
        Self {
            aa: aa.to_owned(),
            schema: schema.to_owned(),
            state: Load::Pending(receive),
        }
    }

    pub fn matches(&self, aa: &Path, schema: &str) -> bool {
        self.aa == aa && self.schema == schema
    }

    pub fn poll(&mut self, ctx: &Context) {
        if let Load::Pending(receive) = &self.state {
            self.state = match receive.try_recv() {
                Ok(Ok(countdown)) => Load::Ready(Box::new(CountdownPreview::new(ctx, countdown))),
                Err(mpsc::TryRecvError::Empty) => return,
                _ => Load::Failed,
            };
        }
    }

    pub fn preview(&self) -> Option<&CountdownPreview> {
        match &self.state {
            Load::Ready(preview) => Some(preview),
            _ => None,
        }
    }

    pub fn pending(&self) -> bool {
        matches!(self.state, Load::Pending(_))
    }
}

pub struct CountdownPreview {
    source: ResumeCountdown,
    digits: [TextureHandle; 3],
    background: TextureHandle,
    ring: TextureHandle,
}

impl CountdownPreview {
    fn new(ctx: &Context, source: ResumeCountdown) -> Self {
        let load = |label, (width, height), pixels: &[u8]| {
            ctx.load_texture(
                label,
                ColorImage::from_rgba_unmultiplied([width as usize, height as usize], pixels),
                egui::TextureOptions::LINEAR,
            )
        };
        let digits = std::array::from_fn(|index| {
            let art = &source.art.digits[index];
            load("Countdown numeral", art.dimensions(), art.as_raw())
        });
        let background = load(
            "Countdown backing",
            source.art.background.dimensions(),
            source.art.background.as_raw(),
        );
        let ring = load(
            "Countdown ring",
            source.art.ring.dimensions(),
            source.art.ring.as_raw(),
        );
        Self {
            source,
            digits,
            background,
            ring,
        }
    }

    pub fn duration(&self) -> Duration {
        Duration::from_secs_f64(self.source.duration())
    }

    pub fn paint(&self, painter: &Painter, field: Rect, elapsed: f64) {
        let pose = self.source.pose(elapsed);
        let scale = field.height() / 1080.0;
        let rect = |size| Rect::from_center_size(field.center(), size * scale);
        if pose.background_opacity > 0.0 {
            let colour = Color32::WHITE.gamma_multiply(pose.background_opacity as f32);
            super::export_preview::paint(
                painter,
                &self.background,
                rect(self.background.size_vec2()),
                false,
                colour,
            );
        }
        if pose.ring_fill > 0.0 {
            let radius = rect(self.ring.size_vec2()).size() / 2.0;
            let segments = (pose.ring_fill * 120.0).ceil() as u32;
            let mut mesh = egui::Mesh::with_texture(self.ring.id());
            mesh.vertices.push(egui::epaint::Vertex {
                pos: field.center(),
                uv: pos2(0.5, 0.5),
                color: Color32::WHITE,
            });
            for step in 0..=segments {
                let angle =
                    std::f32::consts::TAU * pose.ring_fill as f32 * step as f32 / segments as f32;
                let (x, y) = (angle.sin(), -angle.cos());
                mesh.vertices.push(egui::epaint::Vertex {
                    pos: field.center() + vec2(radius.x * x, radius.y * y),
                    uv: pos2(0.5 + x * 0.5, 0.5 + y * 0.5),
                    color: Color32::WHITE,
                });
                if step != 0 {
                    mesh.add_triangle(0, step, step + 1);
                }
            }
            painter.add(mesh);
        }
        if let Some((index, [width, height])) = pose.digit {
            let size = vec2(width as f32, height as f32);
            super::export_preview::paint(
                painter,
                &self.digits[index],
                rect(size),
                false,
                Color32::WHITE,
            );
        }
    }
}
