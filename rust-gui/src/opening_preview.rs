//! The stage's local BGA-off image and the pre-song card.
use super::interlude_preview::load_texture;
#[cfg(feature = "video")]
use eframe::egui::{self, pos2, vec2, Color32, Painter, Rect};
use eframe::egui::{Context, TextureHandle};
#[cfg(feature = "video")]
use respect2mania_unity_probe::prefab::Eyecatch;
use respect2mania_unity_probe::prefab::{SpriteOverlay, StageOpening};
use std::{collections::HashMap, sync::Arc};

pub struct OpeningPreview {
    pub background: Option<TextureHandle>,
    pub guides: HashMap<usize, Arc<SpriteOverlay>>,
    #[cfg(feature = "video")]
    pub eyecatch: Option<EyecatchPreview>,
}

impl OpeningPreview {
    pub fn new(ctx: &Context, stage: StageOpening) -> Self {
        let background = stage.background.ok().map(|sprite| {
            load_texture(
                ctx,
                "DJMAX BGA-off background",
                sprite.dimensions(),
                sprite.as_raw(),
            )
        });
        let guides = stage
            .guides
            .unwrap_or_default()
            .into_iter()
            .map(|(mode, guide)| (mode, Arc::new(guide)))
            .collect();
        Self {
            background,
            guides,
            #[cfg(feature = "video")]
            eyecatch: stage
                .eyecatch
                .ok()
                .map(|source| EyecatchPreview::new(ctx, source)),
        }
    }
}

#[cfg(feature = "video")]
pub struct EyecatchPreview {
    source: Eyecatch,
    plate: TextureHandle,
    progress: TextureHandle,
    shine: TextureHandle,
}

#[cfg(feature = "video")]
impl EyecatchPreview {
    fn new(ctx: &Context, mut source: Eyecatch) -> Self {
        let texture = |name, sprite: &mut image::RgbaImage| {
            let image = std::mem::take(sprite);
            load_texture(ctx, name, image.dimensions(), image.as_raw())
        };
        let plate = texture("DJMAX opening plate", &mut source.plate);
        let progress = texture("DJMAX opening progress", &mut source.progress);
        let shine = texture("DJMAX opening glint", &mut source.shine);
        Self {
            source,
            plate,
            progress,
            shine,
        }
    }

    pub fn duration(&self) -> f64 {
        self.source.duration()
    }

    pub fn paint(
        &self,
        painter: &Painter,
        field: Rect,
        background: &TextureHandle,
        time: f64,
        opacity: f64,
    ) {
        let painter = painter.with_clip_rect(field);
        let alpha = |weight: f64| (255.0 * (opacity * weight).clamp(0.0, 1.0)).round() as u8;
        let dark = |value: u8, weight: f64| {
            Color32::from_rgba_unmultiplied(value, value, value, alpha(weight))
        };
        let paint = |texture, bounds, tint| {
            super::export_preview::paint(&painter, texture, bounds, false, tint)
        };

        let brightness = (255.0 * self.source.reveal(time)).round() as u8;
        paint(background, field, dark(brightness, 1.0));
        let height = (field.height() * 0.16).max(32.0);
        let banner = Rect::from_min_size(
            pos2(field.left(), field.bottom() - height * 1.45),
            vec2(field.width(), height),
        );
        painter.rect_filled(
            banner,
            0.0,
            Color32::from_rgba_unmultiplied(13, 18, 27, alpha(198.0 / 255.0)),
        );
        let scale = field.height() / 1080.0;
        let plate = Rect::from_min_size(
            pos2(banner.left() - 256.0 * scale, banner.top()),
            vec2(2304.0 * scale, height),
        );
        paint(&self.plate, plate, dark(27, 1.0));
        let title_y = banner.center().y - 1.5;
        let text_colour = Color32::from_rgba_unmultiplied(238, 244, 252, alpha(1.0));
        let font = egui::FontId::proportional(14.0);
        painter.text(
            pos2(banner.left() + 14.0, title_y),
            egui::Align2::LEFT_CENTER,
            "glory day",
            font.clone(),
            text_colour,
        );
        painter.text(
            pos2(banner.right() - 14.0, title_y),
            egui::Align2::RIGHT_CENTER,
            crate::locale::tr("Local BGA sample", "本机 BGA 片段"),
            font,
            text_colour,
        );
        let progress = Rect::from_min_size(
            pos2(banner.left(), banner.bottom() - 2.0),
            vec2(
                field.width() * (time / self.duration()).clamp(0.0, 1.0) as f32,
                2.0,
            ),
        );
        if progress.width() > 0.0 {
            paint(&self.progress, progress, dark(255, 0.51));
            let width = progress.width().min(60.0 * scale);
            let shine =
                Rect::from_min_max(pos2(progress.right() - width, progress.top()), progress.max);
            paint(&self.shine, shine, dark(255, 1.0));
        }
    }
}
