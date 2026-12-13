//! Small skin-library images decoded from the installed DJMAX assets.
use super::*;
use imageops::FilterType;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoteShape {
    Ball,
    Brick,
    Mixed,
}

pub struct Thumbnail {
    pub image: RgbaImage,
    pub shape: Option<NoteShape>,
}

const SIZE: [u32; 2] = [192, 156];

impl AssetStore {
    pub fn skin_thumbnail(
        &mut self,
        aa: &Path,
        asset: &Asset,
        mini_gear: Option<&Asset>,
    ) -> Result<Thumbnail, String> {
        if let Some(mini) = mini_gear {
            if let Ok(image) = self
                .load_prefab(aa, mini)
                .and_then(|id| self.decode_sprite(id, false, false))
            {
                return Ok(standalone(&image.image));
            }
        }
        let root = self.load_prefab(aa, asset)?;
        match asset.category {
            "note" => self.note_thumbnail(root),
            "gear" => {
                let (scene, _) = self.extract_gear_scene(root, 4, None)?;
                let image = scene.frame(480, 270, 0.4, None, &GearKeys::default(), 60)?;
                Ok(standalone(&image))
            }
            "judgement" => {
                let images = self.extract_judgements(root)?;
                let image = images
                    .get("MAX")
                    .or_else(|| images.values().next())
                    .ok_or("Missing judgement thumbnail")?;
                Ok(standalone(image))
            }
            "combo" => {
                let glyphs = self.extract_combo_digits(root)?;
                let (digits, overlap) = respect2mania::skin_effects::pack_combo_digits(&glyphs)
                    .map_err(|error| error.to_string())?;
                let images = ['1', '2', '3'].map(|digit| digits[&digit].as_ref());
                let overlap = overlap as u32;
                let width = images.iter().map(|image| image.width()).sum::<u32>() - 2 * overlap;
                let mut preview = RgbaImage::new(width, images[0].height());
                let mut x = 0;
                for image in images {
                    imageops::overlay(&mut preview, image, i64::from(x), 0);
                    x += image.width() - overlap;
                }
                Ok(standalone(&preview))
            }
            _ => Err("This skin category has no thumbnail".into()),
        }
    }

    fn note_thumbnail(&mut self, root: ObjectId) -> Result<Thumbnail, String> {
        let mut source = None;
        'find: for node in self.walk_gameobjects(root)? {
            for component in node.components {
                if self.script_name(component)?.as_deref() == Some("SteamNoteSource") {
                    source = Some(component);
                    break 'find;
                }
            }
        }
        let source = required(source, "SteamNoteSource")?;
        let data = self.read(source)?;
        let rows = array(property(&data, "m_key4NoteSources")?)?;
        let mut images = Vec::new();
        let mut sprites = HashMap::new();
        for track in 3..=6 {
            let Some(row) = rows
                .iter()
                .find(|row| get_int(row, "TrackIndex").ok() == Some(track))
            else {
                continue;
            };
            let controller = required(
                self.resolve_value(source.cab, field(row, "TrackSingleNoteSource")?)?,
                "short note controller",
            )?;
            let id = required(
                self.preferred_sprite(controller, &["SingleNoteSprite"])?,
                "short note sprite",
            )?;
            let image = self.cached_sprite(id, &mut sprites)?;
            images.push(trim(&image.image));
        }
        if images.is_empty() {
            return Err("Missing 4B note thumbnail art".into());
        }
        let balls = images
            .iter()
            .filter(|image| f64::from(image.width()) < 1.45 * f64::from(image.height()))
            .count();
        let shape = if balls == images.len() {
            NoteShape::Ball
        } else if balls == 0 {
            NoteShape::Brick
        } else {
            NoteShape::Mixed
        };
        let boxes = if shape == NoteShape::Ball {
            [[9, 34, 82, 88], [101, 34, 82, 88]]
        } else {
            [[8, 14, 176, 59], [8, 83, 176, 59]]
        };
        let mut image = RgbaImage::new(SIZE[0], SIZE[1]);
        for (art, bounds) in images.iter().zip(boxes) {
            place(&mut image, art, bounds);
        }
        Ok(Thumbnail {
            image,
            shape: Some(shape),
        })
    }
}

fn trim(image: &RgbaImage) -> RgbaImage {
    for threshold in [36, 1] {
        let (mut left, mut top, mut right, mut bottom) = (image.width(), image.height(), 0, 0);
        for (x, y, _) in image
            .enumerate_pixels()
            .filter(|(_, _, pixel)| pixel[3] >= threshold)
        {
            left = left.min(x);
            top = top.min(y);
            right = right.max(x + 1);
            bottom = bottom.max(y + 1);
        }
        if left < right && top < bottom {
            return imageops::crop_imm(image, left, top, right - left, bottom - top).to_image();
        }
    }
    image.clone()
}

fn standalone(art: &RgbaImage) -> Thumbnail {
    let mut image = RgbaImage::new(SIZE[0], SIZE[1]);
    place(&mut image, &trim(art), [8, 8, SIZE[0] - 16, SIZE[1] - 16]);
    Thumbnail { image, shape: None }
}

fn place(canvas: &mut RgbaImage, art: &RgbaImage, [x, y, width, height]: [u32; 4]) {
    let scale = (f64::from(width) / f64::from(art.width()))
        .min(f64::from(height) / f64::from(art.height()));
    let width_px = (scale * f64::from(art.width())).round().max(1.0) as u32;
    let height_px = (scale * f64::from(art.height())).round().max(1.0) as u32;
    let art = imageops::resize(art, width_px, height_px, FilterType::Lanczos3);
    imageops::overlay(
        canvas,
        &art,
        i64::from(x + (width - width_px) / 2),
        i64::from(y + (height - height_px) / 2),
    );
}
