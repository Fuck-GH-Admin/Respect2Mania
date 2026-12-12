use eframe::egui::{self, pos2, vec2, Color32, ColorImage, Context, Painter, Rect, TextureHandle};
use respect2mania::{
    catalog::Catalog,
    gear::{HealthHud, LEGACY_SCALE, STABLE_HEALTH_SCALE},
    note_design::NoteDesign,
    osk::custom_skin,
};
use respect2mania_unity_probe::{selection::Components, AssetStore};
use std::{collections::BTreeMap, path::PathBuf};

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
    health: Option<HealthHud>,
    stable_health: bool,
}

impl PreviewRequest {
    pub fn load(&self, catalog: &Catalog) -> Result<PreviewImages, String> {
        let mut store = AssetStore::new();
        if !self.schema.is_empty() {
            store.load_tpk(self.schema.as_ref())?;
        }
        let mut skin = custom_skin(&[self.keys], &NoteDesign::default(), self.upscroll)
            .map_err(|error| error.to_string())?;
        self.components
            .apply_for_preview(&mut store, &self.aa, catalog, &mut skin)?;
        let row: BTreeMap<_, _> = skin.rows.remove(0).1.into_iter().collect();
        let mut images = BTreeMap::new();
        let stage_names = [
            "StageLeft",
            "StageRight",
            "StageBottom",
            "StageHint",
            "StageLight",
        ];
        let names = row
            .iter()
            .filter(|(field, _)| {
                field.starts_with("KeyImage") || stage_names.contains(&field.as_str())
            })
            .map(|(_, name)| name.clone())
            .chain(["scorebar-bg".to_owned(), "scorebar-colour".to_owned()])
            .chain(
                respect2mania::practice::RESULT_ASSETS
                    .into_iter()
                    .map(|name| format!("mania-hit{name}")),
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
            health: skin.health_hud,
            stable_health: !self.components.native_health,
        })
    }
}

pub struct ExportPreview {
    row: BTreeMap<String, String>,
    textures: BTreeMap<String, (TextureHandle, u32)>,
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

impl ExportPreview {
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
        result: &str,
        center: egui::Pos2,
        scale: f32,
        alpha: f32,
    ) {
        if let Some((tex, density)) = self.textures.get(&format!("mania-hit{result}")) {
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
