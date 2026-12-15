//! Shared, explicit skin export component selection for CLI and native GUI.
use crate::{export_progress::ExportStage, prefab::{DecorationSource, GearVariant}, AssetStore};
use respect2mania::{
    catalog::Catalog, decoration::{Decorations, Slot}, gear::Gear, osk::Skin,
    skin_effects, stage_layout::{self, StageForeground, StageOptions},
};
use std::{collections::BTreeMap, path::Path, sync::{Arc, atomic::AtomicBool}};

#[derive(Clone,Debug,PartialEq,Eq,Default)]
pub enum DecorationChoice{#[default] Follow,Off,Gear(String)}
impl DecorationChoice{
    pub fn parse(name:&str)->Self{match name{"follow"=>Self::Follow,"none"=>Self::Off,_=>Self::Gear(name.to_owned())}}
    pub fn label(&self)->&str{match self{Self::Follow=>"Follow Gear",Self::Off=>"None",Self::Gear(name)=>name}}
    pub fn source<'a>(&'a self,gear:Option<&'a str>)->Option<&'a str>{match self{Self::Follow=>gear,Self::Off=>None,Self::Gear(name)=>Some(name)}}
}
pub const DECORATION_SLOTS:[Slot;3]=[Slot::Left,Slot::Right,Slot::Bottom];
#[derive(Clone,Debug,PartialEq,Eq)]
pub struct Components{
    pub gear:Option<String>,
    pub gear_variant: GearVariant,
    pub djmax_8k_lr:bool,
    pub stage_lights:bool,
    pub decorations:bool,
    pub animate_sides:bool,
    pub animate_bottom: bool,
    pub short_stage_loop: bool,
    pub decoration_choices:[DecorationChoice;3],
    pub native_health:bool,
    pub judgement:Option<String>,
    pub coolbomb:Option<String>,
    pub combo:Option<String>,
    pub hit_explosions:bool,
}
impl Default for Components{
    fn default()->Self{Self{gear:None,gear_variant:GearVariant::default(),djmax_8k_lr:false,stage_lights:true,decorations:true,animate_sides:false,animate_bottom:true,short_stage_loop:false,decoration_choices:std::array::from_fn(|_|DecorationChoice::Follow),native_health:true,judgement:None,coolbomb:None,combo:None,hit_explosions:true}}
}
struct StageSources {
    gear: Option<Gear>,
    slots: BTreeMap<Slot, (Arc<DecorationSource>, bool, String)>,
    warnings: Vec<String>,
}

impl StageSources {
    fn bake(&self, still: bool, animate_bottom: bool, cancelled: Option<&AtomicBool>) -> Result<(Option<Gear>, Decorations, Vec<String>), String> {
        let mut warnings = self.warnings.clone();
        let mut decorations = Decorations::new();
        for (&slot, (source, _, name)) in &self.slots {
            let still_slot = still || (slot == Slot::Bottom && !animate_bottom);
            if let Some(artwork) = source.bake(slot, still_slot, cancelled)? {
                decorations.insert(slot, artwork);
            } else {
                warnings.push(format!("{name}: no {} decoration artwork", slot.name()));
            }
        }
        let mut gear = self.gear.clone();
        if let Some(gear) = &mut gear {
            if gear.health_placement.as_ref().is_some_and(|placement| {
                placement.slots.iter().any(|slot| {
                    !decorations.contains_key(slot) || !self.slots.get(slot).is_some_and(|(_, matches, _)| *matches)
                })
            }) {
                gear.health_placement = None;
            }
        }
        Ok((gear, decorations, warnings))
    }
}

pub struct PreviewSource {
    base: Skin,
    stage: StageSources,
    components: Components,
}

impl PreviewSource {
    /// Produce the first image immediately, then reuse the decoded source to prepare motion.
    pub fn render(&self, still: bool, cancelled: &AtomicBool) -> Result<(Skin, Option<StageForeground>), String> {
        let mut skin = self.base.clone();
        let (gear, decorations, _) = self.stage.bake(still, self.components.animate_bottom, Some(cancelled))?;
        let (_, animation) = stage_layout::apply_preview_with_options(
            &mut skin, gear.as_ref(), &decorations, self.components.stage_options(&self.base),
        ).map_err(|error| error.to_string())?;
        Ok((skin, animation))
    }

    // Without attached artwork, the fast stage is already the full preview.
    pub fn has_decoration(&self) -> bool {
        !self.stage.slots.is_empty()
    }
}

fn upscroll(skin: &Skin) -> bool {
    skin.rows.iter().any(|(_, row)| row.iter().any(|(key, value)| key == "UpsideDown" && value == "1"))
}

impl Components{
    fn stage_options(&self, skin: &Skin) -> StageOptions {
        StageOptions {
            lr: self.djmax_8k_lr,
            stage_lights: self.stage_lights,
            animate_sides: self.animate_sides,
            upscroll: upscroll(skin),
            native_health: self.native_health,
            short_loop: self.short_stage_loop,
        }
    }

    pub fn needs_assets(&self)->bool{
        let has_decoration = self.decorations && self.decoration_choices.iter().any(|choice| choice.source(self.gear.as_deref()).is_some());
        has_decoration || self.gear.is_some() || self.judgement.is_some() || self.combo.is_some() || (self.hit_explosions && self.coolbomb.is_some())
    }

    fn load_stage(&self, store: &mut AssetStore, aa: &Path, catalog: &Catalog, skin: &Skin) -> Result<StageSources, String> {
        let gear_asset = |name: &str| catalog.get("gear").and_then(|list| list.iter().find(|asset| asset.name == name));
        let gear = if let Some(name) = self.gear.as_deref() {
            let root = store.load_prefab(aa, gear_asset(name).ok_or("Selected Gear not found")?)?;
            let modes: Vec<_> = skin.rows.iter().map(|(mode, _)| *mode).collect();
            Some(store.extract_gear(root, &modes, self.djmax_8k_lr)?)
        } else {
            None
        };
        let mut sources = BTreeMap::<String, Arc<DecorationSource>>::new();
        let mut slots = BTreeMap::new();
        let mut warnings = Vec::new();
        if self.decorations {
            for (slot, choice) in DECORATION_SLOTS.into_iter().zip(&self.decoration_choices) {
                let Some(name) = choice.source(self.gear.as_deref()) else { continue; };
                if !sources.contains_key(name) {
                    let asset = gear_asset(name).ok_or_else(|| format!("Selected decoration Gear {name} not found"))?;
                    let root = store.load_prefab(aa, asset)?;
                    let (source, issues) = store.decoration_source(root, self.gear_variant)?;
                    warnings.extend(issues.into_iter().map(|warning| format!("{name}: {warning}")));
                    sources.insert(name.to_owned(), Arc::new(source));
                }
                slots.insert(slot, (sources[name].clone(), self.gear.as_deref() == Some(name), name.to_owned()));
            }
        }
        Ok(StageSources { gear, slots, warnings })
    }

    pub fn apply(&self, store: &mut AssetStore, aa: &Path, catalog: &Catalog, skin: &mut Skin) -> Result<Vec<String>, String> {
        self.apply_with_progress(store, aa, catalog, skin, |_| {})
    }

    pub fn apply_with_progress(
        &self,
        store: &mut AssetStore,
        aa: &Path,
        catalog: &Catalog,
        skin: &mut Skin,
        mut progress: impl FnMut(ExportStage),
    ) -> Result<Vec<String>, String> {
        progress(ExportStage::Gear);
        let stage = self.load_stage(store, aa, catalog, skin)?;
        if !stage.slots.is_empty() {
            progress(ExportStage::Decorations);
        }
        let (gear, decorations, mut warnings) = stage.bake(false, self.animate_bottom, None)?;
        let options = self.stage_options(skin);
        progress(ExportStage::Layout);
        warnings.extend(stage_layout::apply_with_options(
            skin, gear.as_ref(), &decorations, options,
        ).map_err(|error| error.to_string())?);
        progress(ExportStage::Effects);
        warnings.extend(self.apply_effects(store, aa, catalog, skin)?);
        Ok(warnings)
    }

    pub fn prepare_preview(&self, store: &mut AssetStore, aa: &Path, catalog: &Catalog, mut skin: Skin) -> Result<PreviewSource, String> {
        let stage = self.load_stage(store, aa, catalog, &skin)?;
        self.apply_effects(store, aa, catalog, &mut skin)?;
        Ok(PreviewSource { base: skin, stage, components: self.clone() })
    }

    fn apply_effects(&self, store: &mut AssetStore, aa: &Path, catalog: &Catalog, skin: &mut Skin) -> Result<Vec<String>, String> {
        let mut warnings = Vec::new();
        if let Some(name)=self.judgement.as_deref(){
            let asset=catalog.get("judgement").and_then(|v|v.iter().find(|a|a.name==name)).ok_or("Selected judgement not found")?;
            let root=store.load_prefab(aa,asset)?;
            let source=store.extract_judgements(root)?;
            for missing in skin_effects::add_judgements(skin,&source).map_err(|e|e.to_string())?{
                warnings.push(format!("Judgement {missing} missing; osu! uses its default image"));
            }
            match store.extract_source_judgements(root) {
                Ok(judgements) => warnings.extend(judgements.add_osk_animations(skin)),
                Err(error) => warnings.push(format!("{name}: judgement animation unavailable ({error})")),
            }
        }
        if !self.hit_explosions{skin_effects::disable_hit_explosions(skin);}
        else if let Some(name)=self.coolbomb.as_deref(){
            let root=store.load_coolbomb_prefab(aa,catalog,name)?;
            let effect=store.extract_coolbomb(root)?;
            skin_effects::add_coolbomb(skin,&effect).map_err(|e|e.to_string())?;
        }
        if let Some(name)=self.combo.as_deref(){
            let asset=catalog.get("combo").and_then(|v|v.iter().find(|a|a.name==name)).ok_or("Selected combo font not found")?;
            let root=store.load_prefab(aa,asset)?;
            let glyphs=store.extract_combo_digits(root)?;
            skin_effects::add_combo(skin,&glyphs).map_err(|e|e.to_string())?;
        }
        Ok(warnings)
    }
}
