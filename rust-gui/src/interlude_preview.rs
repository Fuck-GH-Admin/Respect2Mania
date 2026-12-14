//! Cache the original interludes across Gear changes and paint their animation curves.
use super::opening_preview::OpeningPreview;
use eframe::egui::{self, pos2, vec2, Color32, ColorImage, Context, Painter, Rect, TextureHandle};
use respect2mania::original_demo::{ClearEvent, DemoResult};
use respect2mania_unity_probe::{
    prefab::{
        RankFrames, ResultEmitter, ResultPose, ResultScene, ResultWidget, ResumeCountdown,
        SourceTimingHud, SpriteOverlay, StageAwards, StageClear, StageInterludes,
    },
    AssetStore,
};
use std::{
    path::{Path, PathBuf},
    sync::{mpsc, Arc},
    time::Duration,
};

enum Load {
    Pending(mpsc::Receiver<Result<StageInterludes, String>>),
    Ready {
        countdown: Option<Box<CountdownPreview>>,
        clear: Option<Box<ClearPreview>>,
        opening: Box<OpeningPreview>,
        awards: Option<Arc<StageAwards>>,
        timing: Option<Arc<SourceTimingHud>>,
    },
    Failed,
}

enum RankLoad {
    Pending(mpsc::Receiver<Result<RankFrames, String>>),
    Ready(RankPreview),
    Failed,
}

pub struct InterludeCache {
    aa: PathBuf,
    schema: String,
    state: Load,
    rank: Option<(&'static str, RankLoad)>,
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
            rank: None,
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
                        .map(|source| Box::new(ClearPreview::new(ctx, source, art.result.ok()))),
                    opening: Box::new(OpeningPreview::new(ctx, art.opening)),
                    awards: art.awards.ok().map(Arc::new),
                    timing: art.timing.ok().flatten().map(Arc::new),
                },
                Err(mpsc::TryRecvError::Empty) => return,
                _ => Load::Failed,
            };
        }
    }

    pub fn prepare_rank(&mut self, ctx: &Context, grade: &'static str) {
        if self
            .rank
            .as_ref()
            .is_none_or(|(cached, _)| *cached != grade)
        {
            let aa = self.aa.clone();
            let schema = (!self.schema.is_empty()).then(|| PathBuf::from(&self.schema));
            let ctx = ctx.clone();
            let (send, receive) = mpsc::channel();
            std::thread::spawn(move || {
                let frames = AssetStore::load_rank_frames(&aa, schema.as_deref(), grade);
                if send.send(frames).is_ok() {
                    ctx.request_repaint();
                }
            });
            self.rank = Some((grade, RankLoad::Pending(receive)));
        }
        let Some((_, state)) = &mut self.rank else {
            return;
        };
        let RankLoad::Pending(receive) = state else {
            return;
        };
        *state = match receive.try_recv() {
            Ok(Ok(rank)) => RankLoad::Ready(RankPreview::new(ctx, rank)),
            Err(mpsc::TryRecvError::Empty) => return,
            _ => RankLoad::Failed,
        };
    }

    pub fn rank(&self, grade: &str) -> Option<&RankPreview> {
        match &self.rank {
            Some((cached, RankLoad::Ready(rank))) if *cached == grade => Some(rank),
            _ => None,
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

    pub fn opening(&self) -> Option<&OpeningPreview> {
        match &self.state {
            Load::Ready { opening, .. } => Some(opening),
            _ => None,
        }
    }

    pub fn awards(&self) -> Option<&Arc<StageAwards>> {
        match &self.state {
            Load::Ready { awards, .. } => awards.as_ref(),
            _ => None,
        }
    }

    pub fn timing(&self) -> Option<&Arc<SourceTimingHud>> {
        match &self.state {
            Load::Ready { timing, .. } => timing.as_ref(),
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
    result: Option<ResultScene>,
    badge: Option<TextureHandle>,
    shine: Option<AccentPreview>,
    stars: Option<AccentPreview>,
    emitters: Vec<EmitterPreview>,
}

impl ClearPreview {
    fn new(ctx: &Context, mut source: StageClear, mut result: Option<ResultScene>) -> Self {
        let art = std::mem::take(&mut source.art)
            .map(|sprite| load_texture(ctx, "Stage clear", sprite.dimensions(), sprite.as_raw()));
        let badge = source.perfect_badge_art.take().map(|sprite| {
            load_texture(
                ctx,
                "Perfect result badge",
                sprite.dimensions(),
                sprite.as_raw(),
            )
        });
        let shine = result
            .as_mut()
            .and_then(|scene| scene.shine.take())
            .map(|effect| AccentPreview::new(ctx, effect));
        let stars = result
            .as_mut()
            .and_then(|scene| scene.stars.take())
            .map(|effect| AccentPreview::new(ctx, effect));
        let emitters = result
            .as_mut()
            .map(|scene| {
                std::mem::take(&mut scene.particles)
                    .into_iter()
                    .map(|emitter| EmitterPreview::new(ctx, emitter))
                    .collect()
            })
            .unwrap_or_default();
        Self {
            source,
            art,
            result,
            badge,
            shine,
            stars,
            emitters,
        }
    }

    pub fn rank_start(&self, result: DemoResult) -> f64 {
        self.result
            .as_ref()
            .and_then(|scene| scene.ring.as_ref())
            .map_or(RESULT_REVEAL_SECONDS, |ring| ring.rank_start(result.score))
    }

    pub fn duration(&self) -> f64 {
        self.source.duration()
    }

    pub fn accent_duration(&self, result: DemoResult) -> f64 {
        let shine = self
            .shine
            .as_ref()
            .map_or(0.0, |shine| shine.source.duration());
        let stars = self
            .stars
            .as_ref()
            .filter(|_| result.grade() == "S")
            .map_or(0.0, |stars| stars.source.duration());
        shine.max(stars)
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

struct AccentPreview {
    source: SpriteOverlay,
    textures: Vec<TextureHandle>,
}

impl AccentPreview {
    fn new(ctx: &Context, mut source: SpriteOverlay) -> Self {
        let textures = std::mem::take(&mut source.art)
            .into_iter()
            .map(|sprite| {
                load_texture(
                    ctx,
                    "Original result effect",
                    sprite.dimensions(),
                    sprite.as_raw(),
                )
            })
            .collect();
        Self { source, textures }
    }

    fn paint(&self, painter: &Painter, gauge: Rect, time: f64) {
        let scale = gauge.width() as f64 / 362.0;
        for pose in self.source.poses(time) {
            let texture = &self.textures[pose.texture];
            let colour = sprite_colour(pose.colour, pose.additive);
            let bounds = pose.bounds;
            let mut mesh = egui::Mesh::with_texture(texture.id());
            let mut add = |x: f64, y: f64| {
                let [wx, wy] = pose.matrix.point([
                    bounds.left + x * bounds.width(),
                    bounds.top - y * bounds.height(),
                ]);
                mesh.vertices.push(egui::epaint::Vertex {
                    pos: gauge.center() + vec2((wx * scale) as f32, (-wy * scale) as f32),
                    uv: pos2(x as f32, y as f32),
                    color: colour,
                });
            };
            if let Some(fill) = pose.cross {
                // The shader is the union of the two axis-aligned diamonds. One fan
                // over their combined outline keeps the shared area from blending twice.
                let inset = 0.5 - fill / (2.0 * (1.0 + fill));
                let far = 1.0 - inset;
                add(0.5, 0.5);
                for (x, y) in [
                    (0.0, 0.5),
                    (inset, inset),
                    (0.5, 0.0),
                    (far, inset),
                    (1.0, 0.5),
                    (far, far),
                    (0.5, 1.0),
                    (inset, far),
                ] {
                    add(x, y);
                }
                for index in 0..8 {
                    mesh.add_triangle(0, index + 1, (index + 1) % 8 + 1);
                }
            } else {
                for (x, y) in [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)] {
                    add(x, y);
                }
                mesh.add_triangle(0, 1, 2);
                mesh.add_triangle(0, 2, 3);
            }
            painter.add(mesh);
        }
    }
}

struct EmitterPreview {
    source: ResultEmitter,
    texture: TextureHandle,
}

impl EmitterPreview {
    fn new(ctx: &Context, mut source: ResultEmitter) -> Self {
        let image = std::mem::take(&mut source.art);
        let texture = load_texture(
            ctx,
            "Original result particle",
            image.dimensions(),
            image.as_raw(),
        );
        Self { source, texture }
    }

    fn paint(&self, painter: &Painter, gauge: Rect, time: f64) {
        let mut mesh = egui::Mesh::with_texture(self.texture.id());
        let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        let scale = gauge.width() / 362.0;
        for particle in self.source.poses(time) {
            let [x, y] = particle.position.map(|value| value as f32);
            let size = particle.size as f32 * scale;
            let bounds =
                Rect::from_center_size(gauge.center() + vec2(x, -y) * scale, vec2(size, size));
            mesh.add_rect_with_uv(
                bounds,
                uv,
                sprite_colour(particle.colour, self.source.additive),
            );
        }
        if !mesh.is_empty() {
            painter.add(mesh);
        }
    }
}

fn sprite_colour([r, g, b, a]: [u8; 4], additive: bool) -> Color32 {
    let colour = Color32::from_rgba_unmultiplied(r, g, b, a);
    if additive {
        Color32::from_rgba_premultiplied(colour.r(), colour.g(), colour.b(), 0)
    } else {
        colour
    }
}

pub struct RankPreview {
    texture: TextureHandle,
    frames: Vec<Rect>,
}

impl RankPreview {
    fn new(ctx: &Context, source: RankFrames) -> Self {
        let texture = load_texture(
            ctx,
            "Original result rank",
            source.art.dimensions(),
            source.art.as_raw(),
        );
        let (width, height) = (source.art.width() as f32, source.art.height() as f32);
        let frames = source
            .frames
            .into_iter()
            .map(|[x, y, w, h]| {
                Rect::from_min_max(
                    pos2(x as f32 / width, y as f32 / height),
                    pos2((x + w) as f32 / width, (y + h) as f32 / height),
                )
            })
            .collect();
        Self { texture, frames }
    }

    fn paint(&self, painter: &Painter, bounds: Rect, time: f64, fps: u32) {
        let index = (time * f64::from(fps)) as usize % self.frames.len();
        painter.image(
            self.texture.id(),
            bounds,
            self.frames[index],
            Color32::WHITE,
        );
    }
}

fn widget_bounds(widget: ResultWidget, gauge: Rect, zoom: f64) -> Rect {
    let [x, y] = widget.offset.map(|value| value as f32);
    let [width, height] = widget.size.map(|value| (value * zoom) as f32);
    let scale = gauge.width() / 362.0;
    Rect::from_center_size(
        gauge.center() + vec2(x, -y) * scale,
        vec2(width, height) * scale,
    )
}

pub fn paint_result(
    painter: &Painter,
    field: Rect,
    clear: Option<&ClearPreview>,
    rank: Option<&RankPreview>,
    result: DemoResult,
    elapsed: f64,
) {
    let scene = clear.and_then(|clear| clear.result.as_ref());
    let rank_start = clear.map_or(RESULT_REVEAL_SECONDS, |clear| clear.rank_start(result));
    let pose = scene.and_then(|scene| scene.ring.as_ref()).map_or_else(
        || fallback_result_pose(result, elapsed),
        |ring| ring.pose(result.score, elapsed),
    );
    let rate = result.score.rate * pose.rate;
    let score = (f64::from(result.points()) * pose.score).round() as u32;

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
        crate::locale::tr("Demo result", "演示结算"),
        font.clone(),
        Color32::from_rgb(204, 184, 245),
    );

    if let Some(clear) = clear {
        let gauge_size = (110.0 * scale).min(width * 0.39);
        let gauge =
            Rect::from_min_size(pos2(left, top + 32.0 * scale), vec2(gauge_size, gauge_size));
        let (yellow, purple) = (pose.yellow as f32, pose.purple as f32);
        paint_sector(&painter, &clear.art[2], gauge, 0.0, pose.disc as f32);
        paint_sector(&painter, &clear.art[3], gauge, 0.0, -yellow);
        paint_sector(&painter, &clear.art[4], gauge, -yellow, -purple);
        let rank_age = elapsed - rank_start;
        if rank_age >= 0.0 {
            if let Some((rank, scene)) = rank.zip(scene) {
                rank.paint(
                    &painter,
                    widget_bounds(scene.rank, gauge, 1.0),
                    rank_age,
                    scene.fps,
                );
            } else {
                painter.text(
                    gauge.center(),
                    egui::Align2::CENTER_CENTER,
                    result.grade(),
                    egui::FontId::proportional(30.0 * scale),
                    Color32::WHITE,
                );
            }
            if let Some(shine) = &clear.shine {
                shine.paint(&painter, gauge, rank_age);
            }
            if let Some(stars) = clear.stars.as_ref().filter(|_| result.grade() == "S") {
                stars.paint(&painter, gauge, rank_age);
            }
            let perfect = result.clear_event() == Some(ClearEvent::Perfect);
            if perfect {
                for emitter in &clear.emitters {
                    emitter.paint(&painter, gauge, rank_age);
                }
            }
            let badge = scene
                .filter(|_| perfect)
                .and_then(|scene| scene.badge.as_ref())
                .zip(clear.badge.as_ref())
                .and_then(|(badge, texture)| {
                    badge
                        .pose(rank_age)
                        .map(|pose| (badge.widget, texture, pose))
                });
            if let Some((widget, texture, (alpha, zoom))) = badge {
                super::export_preview::paint(
                    &painter,
                    texture,
                    widget_bounds(widget, gauge, zoom),
                    false,
                    Color32::WHITE.gamma_multiply(alpha as f32),
                );
            }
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
    use crate::locale::tr;
    let mut rows = vec![(tr("Score", "分数"), format_points(score))];
    if clear.is_none() {
        rows.push((tr("Rate", "准确率"), format!("{rate:.2}%")));
        rows.push((
            tr("Grade", "评级"),
            if elapsed >= rank_start {
                result.grade().into()
            } else {
                String::new()
            },
        ));
    }
    rows.extend([
        (tr("Best combo", "最高连击"), result.best_combo.to_string()),
        (tr("Breaks", "断连"), result.breaks.to_string()),
    ]);
    if result.continued {
        rows.push((tr("Continue penalty", "续玩扣分"), "−10,000".into()));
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

fn fallback_result_pose(result: DemoResult, elapsed: f64) -> ResultPose {
    let progress = |starts: f64, duration: f64| ((elapsed - starts) / duration).clamp(0.0, 1.0);
    let total = f64::from(result.score.max + result.score.other + result.score.breaks).max(1.0);
    let wedge = 1.0 - (1.0 - progress(0.70, 1.40)).powi(2);
    ResultPose {
        disc: progress(0.10, 0.50),
        yellow: wedge * f64::from(result.score.max) / total,
        purple: wedge * f64::from(result.score.other) / total,
        rate: progress(0.65, 1.98),
        score: 1.0 - (1.0 - progress(2.43, 1.02)).powi(2),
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

pub(super) fn load_texture(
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
