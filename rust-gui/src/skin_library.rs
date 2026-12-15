use crate::locale::tr;
use eframe::egui::{self, ColorImage, Context, TextureHandle};
use respect2mania::catalog::{self, Asset};
use respect2mania_unity_probe::{
    prefab::{NoteShape, Thumbnail},
    AssetStore,
};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc,
    },
};

const MAX_PENDING: usize = 6;
const ROW_HEIGHT: f32 = 52.0;

struct Preview {
    texture: TextureHandle,
    shape: Option<NoteShape>,
}

pub(crate) struct Search {
    names: Vec<String>,
    shapes: Vec<NoteShape>,
}

impl Search {
    pub(crate) fn new(query: &str, category: &str) -> Self {
        let mut search = Self {
            names: Vec::new(),
            shapes: Vec::new(),
        };
        for word in query.split_whitespace() {
            let term = word.to_lowercase();
            match (category, term.as_str()) {
                ("note", "ball" | "球") => search.shapes.push(NoteShape::Ball),
                ("note", "brick" | "砖") => search.shapes.push(NoteShape::Brick),
                _ => search.names.push(term),
            }
        }
        search
    }

    pub(crate) fn matches_name(&self, label: &str, asset_name: &str) -> bool {
        let label = label.to_lowercase();
        let asset_name = asset_name.to_lowercase();
        self.names
            .iter()
            .all(|term| label.contains(term) || asset_name.contains(term))
    }

    fn matches_shape(&self, shape: Option<NoteShape>) -> bool {
        self.shapes
            .iter()
            .all(|&term| shape == Some(term) || shape == Some(NoteShape::Mixed))
    }
}

struct Loader {
    requests: mpsc::Sender<Asset>,
    responses: mpsc::Receiver<(String, Option<Thumbnail>)>,
    cancelled: Arc<AtomicBool>,
}

impl Loader {
    fn new(aa: PathBuf, schema: String, ctx: Context) -> Self {
        let (requests, next) = mpsc::channel::<Asset>();
        let (reply, responses) = mpsc::channel();
        let cancelled = Arc::new(AtomicBool::new(false));
        let stop = cancelled.clone();
        std::thread::spawn(move || {
            let minis = catalog::read_skin_sources(&aa)
                .unwrap_or_default()
                .into_iter()
                .filter(|asset| {
                    asset.category == "mini_gear" && asset.resource_type == "UnityEngine.Sprite"
                })
                .map(|asset| {
                    (
                        asset
                            .name
                            .to_lowercase()
                            .trim_start_matches("mini")
                            .to_owned(),
                        asset,
                    )
                })
                .collect::<HashMap<_, _>>();
            let mut store = AssetStore::new();
            let ready =
                schema.trim().is_empty() || store.load_tpk(Path::new(schema.trim())).is_ok();
            while let Ok(asset) = next.recv() {
                if stop.load(Ordering::Relaxed) {
                    break;
                }
                let preview = ready
                    .then(|| {
                        store
                            .skin_thumbnail(&aa, &asset, minis.get(&asset.name.to_lowercase()))
                            .ok()
                    })
                    .flatten();
                store.clear_cache();
                if reply.send((asset.address, preview)).is_err() {
                    break;
                }
                ctx.request_repaint();
            }
        });
        Self {
            requests,
            responses,
            cancelled,
        }
    }
}

impl Drop for Loader {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }
}

#[derive(Default)]
pub struct SkinLibrary {
    source: Option<(PathBuf, String)>,
    loader: Option<Loader>,
    thumbnails: HashMap<String, Option<Preview>>,
    pending: HashSet<String>,
}

impl SkinLibrary {
    fn refresh(&mut self, ctx: &Context, aa: &Path, schema: &str) {
        if self
            .source
            .as_ref()
            .is_none_or(|(path, old_schema)| path != aa || old_schema != schema)
        {
            let source = (aa.to_owned(), schema.to_owned());
            self.source = Some(source.clone());
            self.loader = Some(Loader::new(source.0, source.1, ctx.clone()));
            self.thumbnails.clear();
            self.pending.clear();
        }
        if let Some(loader) = &self.loader {
            for (name, thumbnail) in loader.responses.try_iter() {
                self.pending.remove(&name);
                let result = thumbnail.map(|thumbnail| {
                    let image = thumbnail.image;
                    let pixels = ColorImage::from_rgba_unmultiplied(
                        [image.width() as usize, image.height() as usize],
                        image.as_raw(),
                    );
                    let texture = ctx.load_texture(&name, pixels, egui::TextureOptions::LINEAR);
                    Preview {
                        texture,
                        shape: thumbnail.shape,
                    }
                });
                self.thumbnails.insert(name, result);
            }
        }
    }

    fn request(&mut self, entries: impl IntoIterator<Item = Asset>) {
        let Some(loader) = &self.loader else {
            return;
        };
        for asset in entries {
            if self.pending.len() >= MAX_PENDING {
                break;
            }
            if self.thumbnails.contains_key(&asset.address)
                || !self.pending.insert(asset.address.clone())
            {
                continue;
            }
            if loader.requests.send(asset).is_err() {
                self.pending.clear();
                break;
            }
        }
    }

    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        aa: &Path,
        schema: &str,
        assets: &[Asset],
        selected: Option<&str>,
        query: &str,
        category: &'static str,
    ) -> Option<String> {
        let thumbnails = matches!(category, "note" | "gear" | "judgement" | "combo");
        if thumbnails {
            self.refresh(ui.ctx(), aa, schema);
        }
        let search = Search::new(query, category);
        let mut awaiting_shapes = Vec::new();
        let filtered: Vec<_> = assets
            .iter()
            .filter_map(|asset| {
                let name = respect2mania::layout::component_name(asset.category, &asset.name);
                if !search.matches_name(name, &asset.name) {
                    return None;
                }
                if search.shapes.is_empty() {
                    return Some((asset, name));
                }
                match self.thumbnails.get(&asset.address) {
                    Some(preview) => search
                        .matches_shape(preview.as_ref().and_then(|preview| preview.shape))
                        .then_some((asset, name)),
                    None => {
                        awaiting_shapes.push(asset);
                        None
                    }
                }
            })
            .collect();
        if !awaiting_shapes.is_empty() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.small(tr("Checking note shapes…", "正在识别音符形状…"));
            });
        }
        let row_height = if thumbnails {
            ROW_HEIGHT
        } else {
            ui.spacing().interact_size.y
        };
        let mut visible = Vec::new();
        let mut clicked = None;
        egui::ScrollArea::vertical().id_salt(category).show_rows(
            ui,
            row_height,
            filtered.len(),
            |ui, rows| {
                for &(asset, text) in &filtered[rows] {
                    let selected_asset = selected == Some(asset.name.as_str());
                    let preview = self.thumbnails.get(&asset.address).and_then(Option::as_ref);
                    let button = match preview {
                        Some(preview) => {
                            let shape = preview.shape.map(|shape| match shape {
                                NoteShape::Ball => tr("Ball", "球"),
                                NoteShape::Brick => tr("Brick", "砖"),
                                NoteShape::Mixed => tr("Ball / Brick", "球／砖"),
                            });
                            let label = shape.map_or_else(
                                || text.to_owned(),
                                |shape| format!("{text} · {shape}"),
                            );
                            let image = egui::Image::from_texture(&preview.texture)
                                .fit_to_exact_size(egui::vec2(55.0, 45.0));
                            egui::Button::image_and_text(image, label)
                        }
                        None => egui::Button::new(text),
                    };
                    if ui
                        .add_sized(
                            [ui.available_width(), row_height],
                            button.selected(selected_asset),
                        )
                        .clicked()
                    {
                        clicked = Some(asset.name.clone());
                    }
                    if thumbnails && !self.thumbnails.contains_key(&asset.address) {
                        visible.push(asset.clone());
                    }
                }
            },
        );
        self.request(visible);
        self.request(awaiting_shapes.into_iter().take(MAX_PENDING).cloned());
        clicked
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn note_search_combines_names_and_shapes() {
        let search = Search::new("  球 tapSONIC  top  ", "note");
        assert!(search.matches_name("TAPSONIC TOP", "NoteTaptop"));
        assert!(!search.matches_name("TAPSONIC", "NoteTapsonic"));
        assert!(search.matches_shape(Some(NoteShape::Ball)));
        assert!(!search.matches_shape(Some(NoteShape::Brick)));
        assert!(!search.matches_shape(None));
    }

    #[test]
    fn mixed_shape_matches_both_terms_and_other_categories_search_literal_names() {
        let search = Search::new("BrIcK ball", "note");
        assert!(search.matches_shape(Some(NoteShape::Mixed)));
        assert!(!search.matches_shape(Some(NoteShape::Brick)));

        let search = Search::new("Ball blue", "gear");
        assert!(search.matches_name("Blue Ball", "GearBlueBall"));
        assert!(!search.matches_name("Blue", "GearBlue"));
        assert!(search.matches_shape(None));
    }
}
