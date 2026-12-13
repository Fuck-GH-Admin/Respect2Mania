//! Original BGA-off artwork, the loading-card reveal, and the stock button guide.
use super::{
    legacy_clips::{ClipRoute, read_keys},
    sprite_scene::SpriteCache,
    *,
};
use respect2mania::unity_curves::{self, Keyframe};

pub struct StageOpening {
    pub background: Result<RgbaImage, String>,
    pub eyecatch: Result<Eyecatch, String>,
    pub guides: Result<HashMap<usize, SpriteOverlay>, String>,
}

pub struct Eyecatch {
    pub plate: RgbaImage,
    pub progress: RgbaImage,
    pub shine: RgbaImage,
    reveal: Vec<Keyframe>,
    duration: f64,
}

impl Eyecatch {
    pub fn duration(&self) -> f64 {
        self.duration
    }

    pub fn reveal(&self, time: f64) -> f64 {
        unity_curves::sample(&self.reveal, time, false)
            .unwrap_or(0.0)
            .clamp(0.0, 1.0)
    }
}

impl AssetStore {
    pub(super) fn read_stage_opening(&mut self, cab: usize) -> StageOpening {
        StageOpening {
            background: self
                .named_stage_object(cab, 213, "bga_off_bg")
                .and_then(|id| self.decode_sprite(id, false, false))
                .map(|sprite| sprite.image),
            eyecatch: self.read_eyecatch(cab),
            guides: self.read_key_guides(cab),
        }
    }

    fn read_eyecatch(&mut self, cab: usize) -> Result<Eyecatch, String> {
        let clip = self.named_stage_object(cab, 74, "eyecatch_in")?;
        let data = self.read(clip)?;
        let track = array(property(&data, "m_FloatCurves")?)?
            .iter()
            .find(|track| {
                field(track, "attribute").ok().and_then(UnityValue::as_str) == Some("fillAmount")
            })
            .ok_or("Missing DJMAX eyecatch reveal curve")?;
        let reveal = read_keys(field(track, "curve")?, None)?;
        let duration = reveal
            .last()
            .map(|key| key.time)
            .filter(|duration| *duration > 0.0)
            .ok_or("Invalid DJMAX eyecatch duration")?;
        let [plate, progress, shine] = self.read_ngui_sprites(
            cab,
            "Outgame_1",
            ["result_slide_bg", "square_2", "eyecatch_shine_new"],
        )?;
        Ok(Eyecatch {
            plate,
            progress,
            shine,
            reveal,
            duration,
        })
    }

    fn read_key_guides(&mut self, cab: usize) -> Result<HashMap<usize, SpriteOverlay>, String> {
        let root = self.named_stage_object(cab, 1, "SteamIngameKeyGuide")?;
        let nodes = self.walk_gameobjects(root)?;
        let animation = self.first_stage_component(&nodes[0], 111)?;
        let controller = self.read(animation)?;
        let mut clips = HashMap::new();
        for pointer in array(property(&controller, "m_Animations")?)? {
            if let Some(clip) = self.resolve_value(animation.cab, pointer)? {
                clips.insert(self.stage_object_name(clip)?, clip);
            }
        }
        let atlas = self.named_stage_object(cab, SPRITE_ATLAS, "KeyGuide")?;
        let data = self.read(atlas)?;
        let mut glyphs = HashMap::new();
        for pointer in array(property(&data, "m_PackedSprites")?)? {
            if let Some(sprite) = self.resolve_value(atlas.cab, pointer)? {
                glyphs.insert(self.stage_object_name(sprite)?, sprite);
            }
        }
        let branches = nodes
            .iter()
            .filter(|node| node.parent == Some(root))
            .collect::<Vec<_>>();
        let mut guides = HashMap::new();
        let mut sprites = SpriteCache::new();
        for mode in [4, 5, 6, 8] {
            let branch_name = format!("{mode}b");
            let branch = branches
                .iter()
                .find(|node| node.path.last() == Some(&branch_name))
                .ok_or_else(|| format!("Missing DJMAX key-guide branch {branch_name}"))?;
            let clip = *clips
                .get(&format!("KeyGuide{branch_name}"))
                .ok_or_else(|| format!("Missing DJMAX key-guide animation {branch_name}"))?;
            let labels = guide_labels(mode);
            let mut overrides = HashMap::new();
            for node in nodes.iter().filter(|node| node.parent == Some(branch.id)) {
                let Some(name) = node.path.last().and_then(|name| labels.get(name)) else {
                    continue;
                };
                let glyph = *glyphs
                    .get(*name)
                    .ok_or_else(|| format!("Missing DJMAX key-guide glyph {name}"))?;
                let renderer = self.first_stage_component(node, 212)?;
                overrides.insert(renderer, glyph);
            }
            if overrides.len() != labels.len() {
                return Err(format!(
                    "Incomplete DJMAX key-guide assignments for {branch_name}"
                ));
            }
            let mut hidden = branches
                .iter()
                .filter(|node| node.id != branch.id)
                .map(|node| node.id)
                .collect();
            let motion = self.decoration_motion(
                &nodes,
                &mut hidden,
                &HashMap::from([(animation, ClipRoute::KeyGuide(clip))]),
                &HashMap::new(),
                &HashSet::from([branch.id]),
                &HashMap::new(),
                true,
            )?;
            let guide = self.read_sprite_overlay(
                &nodes,
                motion,
                &hidden,
                &overrides,
                &HashMap::new(),
                &mut sprites,
            )?;
            guides.insert(mode, guide);
        }
        Ok(guides)
    }

    fn stage_object_name(&mut self, object: ObjectId) -> Result<String, String> {
        self.load(object.cab)?
            .find_object_handle(object.path_id)
            .ok_or("Missing DJMAX stage object")?
            .peek_name()
            .map_err(|error| error.to_string())?
            .ok_or_else(|| "DJMAX stage object has no name".into())
    }

    fn first_stage_component(&mut self, node: &GameNode, class: i32) -> Result<ObjectId, String> {
        for &component in &node.components {
            if self.class_id(component)? == class {
                return Ok(component);
            }
        }
        Err(format!(
            "Missing component {class} in {}",
            node.path.join("/")
        ))
    }
}

fn guide_labels(mode: usize) -> HashMap<String, &'static str> {
    let lanes: &[&str] = match mode {
        4 => &["a", "s", "semicolon", "quote"],
        5 => &["a", "s", "d", "semicolon", "quote"],
        6 | 8 => &["a", "s", "d", "l", "semicolon", "quote"],
        _ => unreachable!("supported original button layout"),
    };
    let mut labels: HashMap<_, _> = lanes
        .iter()
        .enumerate()
        .map(|(index, &key)| (format!("Track{}", index + 1), key))
        .collect();
    labels.insert("SideTrackL".into(), "leftshift_side");
    labels.insert("SideTrackR".into(), "rightshift_side");
    if mode == 5 {
        labels.insert("Track31".into(), "l");
    }
    if mode == 8 {
        labels.insert("TrackL".into(), "c");
        labels.insert("TrackR".into(), "comma");
    }
    labels
}
