//! Cache the original interludes across Gear changes and paint their animation curves.
use eframe::egui::{self, Color32, ColorImage, Context, Painter, Rect, TextureHandle, pos2, vec2};
use respect2mania::original_demo::DemoResult;
use respect2mania_unity_probe::{
    AssetStore,
    prefab::{ResumeCountdown, StageClear, StageInterludes},
};
use std::{
    path::{Path, PathBuf},
    sync::mpsc,
    time::Duration,
};

enum Load {
    Pending(mpsc::Receiver<Result<StageInterludes, String>>),
    Ready {
        countdown: Option<Box<CountdownPreview>>,
        clear: Option<Box<ClearPreview>>,
    },
    Failed,
}

pub struct InterludeCache {
    aa: PathBuf,
    schema: String,
    state: Load,
}

impl InterludeCache {
    pub fn load(ctx: &Context, aa: &Path, schema: &str) -> Self {
        let (send, receive) = mpsc::channel();
        let ctx = ctx.clone();
        let path = aa.to_owned();
        let tpk = (!schema.is_empty()).then(|| PathBuf::from(schema));
        std::thread::spawn(move || {
            let interludes = AssetStore::load_stage_interludes(&path, tpk.as_deref());
            if send.send(interludes).is_ok() {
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
                Ok(Ok(art)) => Load::Ready {
                    countdown: art
                        .countdown
                        .ok()
                        .map(|source| Box::new(CountdownPreview::new(ctx, source))),
                    clear: art
                        .clear
                        .ok()
                        .map(|source| Box::new(ClearPreview::new(ctx, source))),
                },
                Err(mpsc::TryRecvError::Empty) => return,
                _ => Load::Failed,
            };
        }
    }

    pub fn countdown(&self) -> Option<&CountdownPreview> {
        match &self.state {
            Load::Ready { countdown, .. } => countdown.as_deref(),
            _ => None,
        }
    }

    pub fn clear(&self) -> Option<&ClearPreview> {
        match &self.state {
            Load::Ready { clear, .. } => clear.as_deref(),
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
    fn new(ctx: &Context, mut source: ResumeCountdown) -> Self {
        let art = std::mem::take(&mut source.art);
        let digits = art.digits.map(|sprite| {
            load_texture(
                ctx,
                "Countdown numeral",
                sprite.dimensions(),
                sprite.as_raw(),
            )
        });
        let background = load_texture(
            ctx,
            "Countdown backing",
            art.background.dimensions(),
            art.background.as_raw(),
        );
        let ring = load_texture(
            ctx,
            "Countdown ring",
            art.ring.dimensions(),
            art.ring.as_raw(),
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
        paint_sector(
            painter,
            &self.ring,
            rect(self.ring.size_vec2()),
            0.0,
            pose.ring_fill as f32,
        );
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

pub const RESULT_REVEAL_SECONDS: f64 = 3.45;

pub struct ClearPreview {
    source: StageClear,
    art: [TextureHandle; 5],
}

impl ClearPreview {
    fn new(ctx: &Context, mut source: StageClear) -> Self {
        let art = std::mem::take(&mut source.art)
            .map(|sprite| load_texture(ctx, "Stage clear", sprite.dimensions(), sprite.as_raw()));
        Self { source, art }
    }

    pub fn duration(&self) -> f64 {
        self.source.duration()
    }

    pub fn paint_intro(&self, painter: &Painter, field: Rect, elapsed: f64) {
        let pose = self.source.pose(elapsed);
        let painter = painter.with_clip_rect(field);
        if pose.title > 0.0 {
            let fraction = pose.title as f32;
            let (left, right) = if pose.invert {
                (1.0 - fraction, 1.0)
            } else {
                (0.0, fraction)
            };
            let tilt = 0.078;
            let (left, right) = (left * (1.0 + tilt), right * (1.0 + tilt));
            paint_slice(
                &painter,
                field,
                &self.art[0],
                [left, right],
                [left - tilt, right - tilt],
                255,
            );
        }
        for ([left, right], opacity) in pose.covers.into_iter().zip([255, 100]).rev() {
            let (left, right) = (left as f32, right as f32);
            let tilt = 0.135;
            if right - left > tilt {
                paint_slice(
                    &painter,
                    field,
                    &self.art[1],
                    [left + tilt, right],
                    [left, right - tilt],
                    opacity,
                );
            }
        }
    }
}

pub fn paint_result(
    painter: &Painter,
    field: Rect,
    clear: Option<&ClearPreview>,
    result: DemoResult,
    elapsed: f64,
) {
    let progress = |starts: f64, duration: f64| ((elapsed - starts) / duration).clamp(0.0, 1.0);
    let rate = result.score.rate * progress(0.65, 1.98);
    let score =
        (f64::from(result.points()) * (1.0 - (1.0 - progress(2.43, 1.02)).powi(2))).round() as u32;

    let painter = painter.with_clip_rect(field);
    let scale = (field.height() / 540.0).clamp(0.45, 1.5);
    let width = (340.0 * scale).min(field.width() * 0.89);
    let mut left = field.center().x - width / 2.0;
    let right = left + width;
    let top = field.center().y - 82.0 * scale;
    let font = egui::FontId::proportional(18.0 * scale);
    let text = egui::FontId::proportional(15.0 * scale);
    painter.text(
        pos2(field.center().x, top),
        egui::Align2::CENTER_TOP,
        "Demo result",
        font.clone(),
        Color32::from_rgb(204, 184, 245),
    );

    if let Some(clear) = clear {
        let gauge_size = (110.0 * scale).min(width * 0.39);
        let gauge =
            Rect::from_min_size(pos2(left, top + 32.0 * scale), vec2(gauge_size, gauge_size));
        let total = f64::from(result.score.max + result.score.other + result.score.breaks).max(1.0);
        let wedge = 1.0 - (1.0 - progress(0.70, 1.40)).powi(2);
        let yellow = (wedge * f64::from(result.score.max) / total) as f32;
        let purple = (wedge * f64::from(result.score.other) / total) as f32;
        paint_sector(
            &painter,
            &clear.art[2],
            gauge,
            0.0,
            progress(0.10, 0.50) as f32,
        );
        paint_sector(&painter, &clear.art[3], gauge, 0.0, -yellow);
        paint_sector(&painter, &clear.art[4], gauge, -yellow, -purple);
        if elapsed >= RESULT_REVEAL_SECONDS {
            painter.text(
                gauge.center(),
                egui::Align2::CENTER_CENTER,
                result.grade(),
                egui::FontId::proportional(30.0 * scale),
                Color32::WHITE,
            );
        }
        painter.text(
            pos2(gauge.center().x, gauge.bottom() + 5.0 * scale),
            egui::Align2::CENTER_TOP,
            format!("{rate:.2}%"),
            font,
            Color32::WHITE,
        );
        left = gauge.right() + 16.0 * scale;
    }
    let mut rows = vec![("Score", format_points(score))];
    if clear.is_none() {
        rows.push(("Rate", format!("{rate:.2}%")));
        rows.push((
            "Grade",
            if elapsed >= RESULT_REVEAL_SECONDS {
                result.grade().into()
            } else {
                String::new()
            },
        ));
    }
    rows.extend([
        ("Best combo", result.best_combo.to_string()),
        ("Breaks", result.breaks.to_string()),
    ]);
    if result.continued {
        rows.push(("Continue penalty", "−10,000".into()));
    }
    for (index, (label, value)) in rows.into_iter().enumerate() {
        let y = top + (36.0 + 25.0 * index as f32) * scale;
        painter.text(
            pos2(left, y),
            egui::Align2::LEFT_CENTER,
            label,
            text.clone(),
            Color32::LIGHT_GRAY,
        );
        painter.text(
            pos2(right, y),
            egui::Align2::RIGHT_CENTER,
            value,
            text.clone(),
            Color32::WHITE,
        );
    }
}

fn format_points(points: u32) -> String {
    let digits = points.to_string();
    let mut formatted = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, digit) in digits.bytes().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            formatted.push(',');
        }
        formatted.push(char::from(digit));
    }
    formatted
}

fn load_texture(
    ctx: &Context,
    label: &str,
    (width, height): (u32, u32),
    pixels: &[u8],
) -> TextureHandle {
    ctx.load_texture(
        label,
        ColorImage::from_rgba_unmultiplied([width as usize, height as usize], pixels),
        egui::TextureOptions::LINEAR,
    )
}

fn paint_slice(
    painter: &Painter,
    field: Rect,
    art: &TextureHandle,
    top: [f32; 2],
    bottom: [f32; 2],
    opacity: u8,
) {
    let bounds =
        Rect::from_center_size(field.center(), art.size_vec2() * (field.height() / 1080.0));
    let mut mesh = egui::Mesh::with_texture(art.id());
    let color = Color32::from_white_alpha(opacity);
    for (x, y) in [
        (top[0], 0.0),
        (top[1], 0.0),
        (bottom[1], 1.0),
        (bottom[0], 1.0),
    ] {
        mesh.vertices.push(egui::epaint::Vertex {
            pos: bounds.min + vec2(x * bounds.width(), y * bounds.height()),
            uv: pos2(x, y),
            color,
        });
    }
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    painter.with_clip_rect(bounds).add(mesh);
}

fn paint_sector(painter: &Painter, texture: &TextureHandle, rect: Rect, start: f32, span: f32) {
    if span.abs() <= f32::EPSILON {
        return;
    }
    let segments = (span.abs() * 120.0).ceil() as u32;
    let radius = rect.size() / 2.0;
    let mut mesh = egui::Mesh::with_texture(texture.id());
    mesh.vertices.push(egui::epaint::Vertex {
        pos: rect.center(),
        uv: pos2(0.5, 0.5),
        color: Color32::WHITE,
    });
    for step in 0..=segments {
        let angle = std::f32::consts::TAU * (start + span * step as f32 / segments as f32);
        let (x, y) = (angle.sin(), -angle.cos());
        mesh.vertices.push(egui::epaint::Vertex {
            pos: rect.center() + vec2(radius.x * x, radius.y * y),
            uv: pos2(0.5 + x * 0.5, 0.5 + y * 0.5),
            color: Color32::WHITE,
        });
        if step != 0 {
            mesh.add_triangle(0, step, step + 1);
        }
    }
    painter.add(mesh);
}
