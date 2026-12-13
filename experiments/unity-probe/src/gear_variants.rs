//! Portrait and song-specific renderer selections from authored Gear bindings.
use super::{preview_random::PreviewRandom, sprite_scene::flag, *};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GearVariant {
    pub seed: u32,
    pub song_id: Option<i64>,
}

#[derive(Default)]
pub(super) struct VariantArt {
    pub objects: HashMap<ObjectId, bool>,
    pub sprites: HashMap<ObjectId, ObjectId>,
    pub muse_seed: Option<u32>,
}

impl AssetStore {
    pub(super) fn read_gear_variants(
        &mut self,
        nodes: &[GameNode],
        options: GearVariant,
    ) -> Result<VariantArt, String> {
        let mut portraits = PreviewRandom::new(options.seed);
        let mut art = VariantArt::default();
        for node in nodes {
            for &id in &node.components {
                let Some(name) = self.script_name(id)? else {
                    continue;
                };
                if !matches!(
                    name.as_str(),
                    "ys" | "SteamGearFirsttKissExFunction"
                        | "SteamGirlsFrontierFxFunction"
                        | "SteamGearSongDetectSpriteRenderer"
                ) {
                    continue;
                }
                let data = self.read(id)?;
                if !flag(&data, "m_Enabled", true)? {
                    continue;
                }
                match name.as_str() {
                    "ys" => {
                        for key in ["m_leftObjects", "m_rightObjects"] {
                            let objects = array(property(&data, key)?)?;
                            let chosen = portraits.choose(objects.len());
                            self.select_gear_objects(id, objects, chosen, &mut art)?;
                        }
                    }
                    "SteamGearFirsttKissExFunction" => {
                        for key in ["m_leftRenderers", "m_rightRenderers"] {
                            let renderers = array(property(&data, key)?)?;
                            let chosen = portraits.choose(100).map(|draw| draw / 30);
                            self.select_gear_objects(id, renderers, chosen, &mut art)?;
                        }
                    }
                    "SteamGirlsFrontierFxFunction" => {
                        self.select_frontline(id, &data, &mut portraits, &mut art)?;
                    }
                    "SteamGearSongDetectSpriteRenderer" => {
                        self.select_song_art(id, &data, options.song_id, &mut portraits, &mut art)?;
                    }
                    _ => unreachable!(),
                }
            }
        }
        if nodes
            .first()
            .is_some_and(|node| node.path[0] == "GearMusedash")
        {
            art.muse_seed = portraits.choose(1 << 31).map(|value| value as u32);
        }
        Ok(art)
    }

    fn select_gear_objects(
        &mut self,
        owner: ObjectId,
        objects: &[UnityValue],
        chosen: Option<usize>,
        art: &mut VariantArt,
    ) -> Result<(), String> {
        for (index, pointer) in objects.iter().enumerate() {
            if let Some(id) = self.resolve_value(owner.cab, pointer)? {
                let object = if self.class_id(id)? == 1 {
                    id
                } else {
                    self.owner(id)?
                };
                art.objects.insert(object, Some(index) == chosen);
            }
        }
        Ok(())
    }

    fn select_frontline(
        &mut self,
        owner: ObjectId,
        data: &UnityObject,
        random: &mut PreviewRandom,
        art: &mut VariantArt,
    ) -> Result<(), String> {
        let left = array(property(data, "m_normalLeftObjects")?)?;
        let right = array(property(data, "m_normalRightObjects")?)?;
        let damaged_left = array(property(data, "m_damagedLeftObjects")?)?;
        let damaged_right = array(property(data, "m_damagedRightObjects")?)?;
        let badges = array(property(data, "m_badgeObjects")?)?;
        let has_damage = !damaged_left.is_empty() && !damaged_right.is_empty();
        let damaged = has_damage && random.choose(10_000).is_some_and(|draw| draw > 5000);
        let count = if has_damage {
            damaged_left.len().min(damaged_right.len())
        } else {
            left.len().min(right.len())
        };
        let chosen = random.choose(count);
        self.select_gear_objects(owner, badges, chosen, art)?;
        for objects in [left, right] {
            self.select_gear_objects(owner, objects, chosen.filter(|_| !damaged), art)?;
        }
        for objects in [damaged_left, damaged_right] {
            self.select_gear_objects(owner, objects, chosen.filter(|_| damaged), art)?;
        }
        Ok(())
    }

    fn select_song_art(
        &mut self,
        owner: ObjectId,
        data: &UnityObject,
        song_id: Option<i64>,
        random: &mut PreviewRandom,
        art: &mut VariantArt,
    ) -> Result<(), String> {
        let rows = array(property(data, "m_spriteInfos")?)?;
        let row = song_id
            .and_then(|song| {
                rows.iter()
                    .find(|row| get_int(row, "m_songID").ok() == Some(song))
            })
            .or_else(|| random.choose(rows.len()).map(|index| &rows[index]));
        let Some(row) = row else {
            return Ok(());
        };
        let targets = array(property(data, "m_targetRenderers")?)?;
        let sprites = array(field(row, "m_sprites")?)?;
        for (target, sprite) in targets.iter().zip(sprites) {
            if let Some(target) = self.resolve_value(owner.cab, target)? {
                if let Some(sprite) = self.resolve_value(owner.cab, sprite)? {
                    art.sprites.insert(target, sprite);
                }
            }
        }
        Ok(())
    }
}
